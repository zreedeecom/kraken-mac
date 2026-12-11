//! The control loop: single thread, sole owner of the device handle.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Context, Result};
use hidapi::HidApi;

use crate::config::Config;
use crate::control::{Controller, Reason, Targets};
use crate::curve::firmware_curve;
use crate::ipc::{self, Command, Reply, Shared, Snapshot};
use crate::kraken::{Channel, Kraken, LcdInfo};
use crate::render::{Field, Readings};
use crate::screen::Screen;
use crate::service;
use crate::smc::{self, Smc};

/// If wall-clock time advances this much more than monotonic time between
/// two ticks, the machine was asleep (Instant does not count sleep on macOS).
const SLEEP_GAP: Duration = Duration::from_secs(5);

pub fn run(cfg: Config, path: PathBuf) -> Result<()> {
    let stop = Arc::new(AtomicBool::new(false));
    for sig in [
        signal_hook::consts::SIGTERM,
        signal_hook::consts::SIGINT,
        signal_hook::consts::SIGHUP,
    ] {
        signal_hook::flag::register(sig, Arc::clone(&stop))?;
    }

    let shared = Arc::new(Shared {
        snapshot: Mutex::new(Snapshot::default()),
        config: Mutex::new(cfg.clone()),
    });
    let (tx, rx) = mpsc::channel();
    let socket = Path::new(ipc::SOCKET_PATH);
    // The socket is a convenience: cooling runs without it.
    let commands = match ipc::serve(socket, Arc::clone(&shared), tx) {
        Ok(()) => Some(rx),
        Err(e) => {
            log(&format!("control socket unavailable: {e:#}"));
            None
        }
    };

    let mut d = Daemon::new(cfg, path, shared)?;
    log("kraken-mac daemon started");
    while !stop.load(Ordering::Relaxed) {
        d.step();
        d.wait(&stop, commands.as_ref());
    }
    d.shutdown();
    if commands.is_some() {
        let _ = std::fs::remove_file(socket);
    }
    Ok(())
}

/// Everything the control loop owns. Only this thread touches the device.
struct Daemon {
    cfg: Config,
    path: PathBuf,
    shared: Arc<Shared>,
    api: HidApi,
    cpu: SmcSensor,
    gpu: Option<SmcSensor>,
    screen: Screen,
    ctl: Controller,
    dev: Option<Kraken>,
    firmware: Option<String>,
    lcd_info: Option<LcdInfo>,
    reported_missing: bool,
    last_reason: Reason,
    last_mono: Instant,
    last_wall: SystemTime,
}

impl Daemon {
    fn new(cfg: Config, path: PathBuf, shared: Arc<Shared>) -> Result<Self> {
        Ok(Self {
            api: HidApi::new()?,
            cpu: SmcSensor::new("CPU", smc::CPU_TEMP_KEYS, &cfg.cpu_sensor),
            gpu: gpu_sensor(&cfg),
            screen: Screen::new(cfg.lcd.clone()),
            ctl: Controller::new(cfg.clone()),
            cfg,
            path,
            shared,
            dev: None,
            firmware: None,
            lcd_info: None,
            reported_missing: false,
            last_reason: Reason::Normal,
            last_mono: Instant::now(),
            last_wall: SystemTime::now(),
        })
    }

    /// One control tick.
    fn step(&mut self) {
        let dt = self.last_mono.elapsed();
        let wall_dt = self.last_wall.elapsed().unwrap_or_default();
        self.last_mono = Instant::now();
        self.last_wall = SystemTime::now();
        if wall_dt > dt + SLEEP_GAP {
            log("woke from sleep, reinitializing the device");
            self.dev = None;
            self.screen.disconnected();
        }

        if self.dev.is_none() {
            match connect(&self.api) {
                Ok((mut k, firmware)) => {
                    self.reported_missing = false;
                    self.ctl.invalidate();
                    self.screen.connected(&mut k);
                    self.lcd_info = k.lcd_info().ok();
                    self.firmware = Some(firmware);
                    self.dev = Some(k);
                }
                Err(e) if !self.reported_missing => {
                    log(&format!("device not available: {e:#}; retrying"));
                    self.reported_missing = true;
                }
                Err(_) => {}
            }
        }

        let mut snapshot = Snapshot::default();
        if let Some(k) = self.dev.as_mut() {
            match tick(
                k,
                &mut self.ctl,
                &self.cfg,
                &mut self.cpu,
                dt.as_secs_f64(),
                &mut self.last_reason,
            ) {
                Ok((mut readings, targets)) => {
                    readings.gpu = self.gpu.as_mut().and_then(SmcSensor::read);
                    self.screen.update(k, &readings);
                    snapshot.connected = true;
                    snapshot.readings = readings;
                    snapshot.target_pump = Some(targets.pump);
                    snapshot.target_fan = Some(targets.fan);
                }
                Err(e) => {
                    log(&format!("device error: {e:#}; reconnecting"));
                    self.dev = None;
                    self.screen.disconnected();
                }
            }
        }
        if !snapshot.connected {
            snapshot.readings.cpu = self.cpu.read();
        }
        snapshot.firmware = self.firmware.clone();
        snapshot.cpu_sensor = self.cpu.key.clone();
        snapshot.control = match self.last_reason {
            Reason::Normal => "normal",
            Reason::NoCpuSensor => "no_cpu_sensor",
            Reason::Emergency => "emergency",
        }
        .into();
        snapshot.lcd_brightness = self.lcd_info.map(|i| i.brightness);
        snapshot.lcd_orientation = self.lcd_info.map(|i| i.orientation);
        snapshot.updated = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        *self.shared.snapshot.lock().unwrap() = snapshot;
    }

    /// Wait for the next tick, applying requested changes as they arrive.
    fn wait(&mut self, stop: &AtomicBool, commands: Option<&Receiver<(Command, Reply)>>) {
        let deadline = Instant::now() + Duration::from_secs_f64(self.cfg.interval_secs);
        while !stop.load(Ordering::Relaxed) {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            let slice = left.min(Duration::from_millis(100));
            match commands.map(|rx| rx.recv_timeout(slice)) {
                Some(Ok((command, reply))) => {
                    let result = self.apply(command).map_err(|e| format!("{e:#}"));
                    let _ = reply.send(result);
                }
                Some(Err(RecvTimeoutError::Timeout)) => {}
                _ => std::thread::sleep(slice),
            }
        }
    }

    fn apply(&mut self, command: Command) -> Result<()> {
        match command {
            Command::SetConfig(cfg) => {
                cfg.save(&self.path)?;
                log(&format!("config saved to {}", self.path.display()));
                self.reconfigure(cfg);
            }
            Command::Reload => {
                let cfg = Config::load(&self.path)?;
                log(&format!("config reloaded from {}", self.path.display()));
                self.reconfigure(cfg);
            }
            Command::Lcd {
                brightness,
                orientation,
            } => {
                let k = self.dev.as_mut().context("the Kraken is not connected")?;
                let current = k.lcd_info()?;
                let brightness = brightness.unwrap_or(current.brightness);
                let orientation = orientation.unwrap_or(current.orientation);
                k.set_lcd(brightness, orientation)?;
                self.lcd_info = Some(k.lcd_info()?);
                self.screen.set_orientation(orientation);
                log(&format!(
                    "LCD: brightness {brightness} %, orientation {orientation}°"
                ));
            }
        }
        Ok(())
    }

    /// Switch to a new (already validated) config without restarting.
    fn reconfigure(&mut self, cfg: Config) {
        if cfg.cpu_sensor != self.cfg.cpu_sensor {
            self.cpu = SmcSensor::new("CPU", smc::CPU_TEMP_KEYS, &cfg.cpu_sensor);
        }
        if cfg.lcd.fields.contains(&Field::Gpu) != self.gpu.is_some() {
            self.gpu = gpu_sensor(&cfg);
        }
        if cfg.lcd != self.cfg.lcd {
            self.screen.reconfigure(cfg.lcd.clone(), self.dev.as_mut());
        }
        // Rewrites the curves on the next tick (the liquid part may differ).
        self.ctl.set_config(cfg.clone());
        *self.shared.config.lock().unwrap() = cfg.clone();
        self.cfg = cfg;
    }

    fn shutdown(&mut self) {
        if let Some(k) = self.dev.as_mut() {
            self.screen.stop(k);
            match write_curves(k, &self.cfg, Channel::Pump, 0)
                .and_then(|_| write_curves(k, &self.cfg, Channel::Fan, 0))
            {
                Ok(()) => log("stopping: liquid baseline curves restored"),
                Err(e) => log(&format!("stopping: could not restore baseline: {e:#}")),
            }
        }
    }
}

fn gpu_sensor(cfg: &Config) -> Option<SmcSensor> {
    cfg.lcd
        .fields
        .contains(&Field::Gpu)
        .then(|| SmcSensor::new("GPU", smc::GPU_TEMP_KEYS, "auto"))
}

fn connect(api: &HidApi) -> Result<(Kraken, String)> {
    let mut k = Kraken::open(api)?;
    let (a, b, c) = k.initialize()?;
    let firmware = format!("{a}.{b}.{c}");
    log(&format!("connected to Kraken Z, firmware {firmware}"));
    Ok((k, firmware))
}

fn tick(
    k: &mut Kraken,
    ctl: &mut Controller,
    cfg: &Config,
    cpu: &mut SmcSensor,
    dt: f64,
    last_reason: &mut Reason,
) -> Result<(Readings, Targets)> {
    let status = k.status()?;
    let cpu_c = cpu.read();
    let liquid = status.liquid_c;
    let reported = Targets {
        fan: status.fan_duty,
        pump: status.pump_duty,
    };
    if ctl.check_reported(reported) {
        log(&format!(
            "device running below target (pump {} %, fans {} %): rewriting curves",
            status.pump_duty, status.fan_duty
        ));
    }
    let (targets, reason) = ctl.update(cpu_c, liquid, dt);

    if reason != *last_reason {
        match reason {
            Reason::NoCpuSensor => log("CPU temperature unavailable: running at 100 %"),
            Reason::Emergency => log(&format!(
                "EMERGENCY: cpu {:.1} °C, liquid {:.1} °C: running at 100 %",
                cpu_c.unwrap_or(f64::NAN),
                liquid.unwrap_or(f64::NAN)
            )),
            Reason::Normal => log("back to normal control"),
        }
        *last_reason = reason;
    }

    let mut changed = false;
    for ch in [Channel::Pump, Channel::Fan] {
        let duty = targets.get(ch);
        if ctl.should_write(ch, duty) {
            write_curves(k, cfg, ch, duty)?;
            ctl.mark_written(ch, duty);
            changed = true;
        }
    }
    if changed {
        log(&format!(
            "cpu {:.1} °C (smoothed {:.1})  liquid {:.1} °C  ->  pump {} %  fans {} %",
            cpu_c.unwrap_or(f64::NAN),
            ctl.cpu_smooth().unwrap_or(f64::NAN),
            liquid.unwrap_or(f64::NAN),
            targets.pump,
            targets.fan
        ));
    }
    let readings = Readings {
        cpu: cpu_c,
        gpu: None,
        liquid,
        fan_rpm: Some(status.fan_rpm),
        pump_rpm: Some(status.pump_rpm),
        fan_duty: Some(status.fan_duty),
        pump_duty: Some(status.pump_duty),
    };
    Ok((readings, targets))
}

/// Upload max(`cpu_duty`, liquid curve) for one channel.
fn write_curves(k: &mut Kraken, cfg: &Config, ch: Channel, cpu_duty: u8) -> Result<()> {
    let liquid = match ch {
        Channel::Pump => &cfg.pump.liquid,
        Channel::Fan => &cfg.fan.liquid,
    };
    k.set_curve(ch, &firmware_curve(liquid, cpu_duty))
}

/// A temperature from the SMC, reopening and re-detecting on failure.
struct SmcSensor {
    name: &'static str,
    candidates: &'static [&'static str],
    configured: String,
    smc: Option<Smc>,
    key: Option<String>,
    reported: bool,
}

impl SmcSensor {
    fn new(name: &'static str, candidates: &'static [&'static str], configured: &str) -> Self {
        Self {
            name,
            candidates,
            configured: configured.to_string(),
            smc: None,
            key: None,
            reported: false,
        }
    }

    fn read(&mut self) -> Option<f64> {
        let value = self.try_read();
        if value.is_none() {
            // Start over next time.
            self.smc = None;
            self.key = None;
        }
        value
    }

    fn try_read(&mut self) -> Option<f64> {
        if self.smc.is_none() {
            self.smc = Smc::open().ok();
        }
        let smc = self.smc.as_ref()?;
        if self.key.is_none() {
            self.key = if self.configured == "auto" {
                smc::detect_temp_key(smc, self.candidates).map(str::to_string)
            } else {
                Some(self.configured.clone())
            };
            if let Some(key) = &self.key
                && !self.reported
            {
                log(&format!("{} temperature from SMC key {key}", self.name));
                self.reported = true;
            }
        }
        let t = smc.read(self.key.as_deref()?).ok()?.as_f64()?;
        (5.0..=125.0).contains(&t).then_some(t)
    }
}

/// Log a line with a local timestamp (launchd redirects stdout to a file).
pub fn log(msg: &str) {
    rotate_log();
    println!("{} {msg}", local_time());
}

const LOG_MAX: u64 = 1024 * 1024;

/// launchd opens the log once and never reopens it, so rotate it ourselves:
/// past 1 MB it becomes `.1` (replacing the previous one) and we start fresh.
/// Only when stdout really is that file (not a terminal).
fn rotate_log() {
    use std::os::unix::fs::MetadataExt;
    use std::os::unix::io::IntoRawFd;

    let path = service::LOG_PATH;
    let Ok(meta) = std::fs::metadata(path) else {
        return;
    };
    if meta.len() < LOG_MAX {
        return;
    }
    // SAFETY: fstat on our own stdout.
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe { libc::fstat(1, &mut st) } != 0
        || st.st_ino != meta.ino()
        || st.st_dev as u64 != meta.dev()
    {
        return;
    }
    if std::fs::rename(path, format!("{path}.1")).is_err() {
        return;
    }
    let Ok(file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    else {
        return;
    };
    let fd = file.into_raw_fd();
    // SAFETY: point stdout/stderr at the new file, then drop the extra fd.
    unsafe {
        libc::dup2(fd, 1);
        libc::dup2(fd, 2);
        libc::close(fd);
    }
}

fn local_time() -> String {
    let mut buf = [0u8; 32];
    // SAFETY: plain libc calls on stack buffers.
    let len = unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&now, &mut tm);
        libc::strftime(
            buf.as_mut_ptr().cast(),
            buf.len(),
            c"%Y-%m-%d %H:%M:%S".as_ptr(),
            &tm,
        )
    };
    String::from_utf8_lossy(&buf[..len]).into_owned()
}
