//! The control loop: single thread, sole owner of the device handle.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

use anyhow::Result;
use hidapi::HidApi;

use crate::config::Config;
use crate::control::{Controller, Reason, Targets};
use crate::curve::firmware_curve;
use crate::kraken::{Channel, Kraken};
use crate::render::{Field, Readings};
use crate::screen::Screen;
use crate::smc::{self, Smc};

/// If wall-clock time advances this much more than monotonic time between
/// two ticks, the machine was asleep (Instant does not count sleep on macOS).
const SLEEP_GAP: Duration = Duration::from_secs(5);

pub fn run(cfg: Config) -> Result<()> {
    let stop = Arc::new(AtomicBool::new(false));
    for sig in [
        signal_hook::consts::SIGTERM,
        signal_hook::consts::SIGINT,
        signal_hook::consts::SIGHUP,
    ] {
        signal_hook::flag::register(sig, Arc::clone(&stop))?;
    }

    let interval = Duration::from_secs_f64(cfg.interval_secs);
    let api = HidApi::new()?;
    let mut cpu = SmcSensor::new("CPU", smc::CPU_TEMP_KEYS, &cfg.cpu_sensor);
    let mut gpu = cfg
        .lcd
        .fields
        .contains(&Field::Gpu)
        .then(|| SmcSensor::new("GPU", smc::GPU_TEMP_KEYS, "auto"));
    let mut screen = Screen::new(cfg.lcd.clone());
    let mut ctl = Controller::new(cfg.clone());
    let mut dev: Option<Kraken> = None;
    let mut reported_missing = false;
    let mut last_reason = Reason::Normal;

    let mut last_mono = Instant::now();
    let mut last_wall = SystemTime::now();
    log("kraken-mac daemon started");

    while !stop.load(Ordering::Relaxed) {
        let dt = last_mono.elapsed();
        let wall_dt = last_wall.elapsed().unwrap_or_default();
        last_mono = Instant::now();
        last_wall = SystemTime::now();
        if wall_dt > dt + SLEEP_GAP {
            log("woke from sleep, reinitializing the device");
            dev = None;
            screen.disconnected();
        }

        if dev.is_none() {
            match connect(&api) {
                Ok(mut k) => {
                    reported_missing = false;
                    ctl.invalidate();
                    screen.connected(&mut k);
                    dev = Some(k);
                }
                Err(e) if !reported_missing => {
                    log(&format!("device not available: {e:#}; retrying"));
                    reported_missing = true;
                }
                Err(_) => {}
            }
        }

        if let Some(k) = dev.as_mut() {
            match tick(
                k,
                &mut ctl,
                &cfg,
                &mut cpu,
                dt.as_secs_f64(),
                &mut last_reason,
            ) {
                Ok(mut readings) => {
                    readings.gpu = gpu.as_mut().and_then(SmcSensor::read);
                    screen.update(k, &readings);
                }
                Err(e) => {
                    log(&format!("device error: {e:#}; reconnecting"));
                    dev = None;
                    screen.disconnected();
                }
            }
        }

        sleep_unless_stopped(interval, &stop);
    }

    if let Some(k) = dev.as_mut() {
        screen.stop(k);
        match write_curves(k, &cfg, Channel::Pump, 0)
            .and_then(|_| write_curves(k, &cfg, Channel::Fan, 0))
        {
            Ok(()) => log("stopping: liquid baseline curves restored"),
            Err(e) => log(&format!("stopping: could not restore baseline: {e:#}")),
        }
    }
    Ok(())
}

fn connect(api: &HidApi) -> Result<Kraken> {
    let mut k = Kraken::open(api)?;
    let (a, b, c) = k.initialize()?;
    log(&format!("connected to Kraken Z, firmware {a}.{b}.{c}"));
    Ok(k)
}

fn tick(
    k: &mut Kraken,
    ctl: &mut Controller,
    cfg: &Config,
    cpu: &mut SmcSensor,
    dt: f64,
    last_reason: &mut Reason,
) -> Result<Readings> {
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
    Ok(Readings {
        cpu: cpu_c,
        gpu: None,
        liquid,
        fan_rpm: Some(status.fan_rpm),
        pump_rpm: Some(status.pump_rpm),
        fan_duty: Some(status.fan_duty),
        pump_duty: Some(status.pump_duty),
    })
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

fn sleep_unless_stopped(total: Duration, stop: &AtomicBool) {
    let deadline = Instant::now() + total;
    while !stop.load(Ordering::Relaxed) {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        std::thread::sleep(left.min(Duration::from_millis(100)));
    }
}

/// Log a line with a local timestamp (launchd redirects stdout to a file).
pub fn log(msg: &str) {
    println!("{} {msg}", local_time());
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
