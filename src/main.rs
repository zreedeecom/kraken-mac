mod config;
mod control;
mod curve;
mod daemon;
mod ipc;
mod kraken;
mod lcd;
mod render;
mod screen;
mod service;
mod smc;

use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Result, bail};

use crate::kraken::{Channel, Kraken};

const USAGE: &str = "\
kraken-mac: NZXT Kraken Z control for macOS

Usage:
  kraken-mac --version              Print the version
  kraken-mac status [--trace]       Show device and sensor status (read-only)
  kraken-mac run [--config PATH]    Run the control loop in the foreground
  sudo kraken-mac install           Install and start as a background service
  sudo kraken-mac uninstall         Stop and remove the background service
  kraken-mac set <pump|fan> <DUTY>  Set a fixed duty in % (clamped: pump 30-100, fan 20-100)
  kraken-mac restore [--config PATH]
                                    Load the liquid-temperature baseline curves
  kraken-mac print-config           Print the default configuration
  kraken-mac lcd                    Show LCD brightness and orientation
  kraken-mac lcd liquid             Show the built-in liquid temperature screen
  kraken-mac lcd brightness <0-100> Set LCD brightness
  kraken-mac lcd orientation <DEG>  Rotate the LCD: 0, 90, 180 or 270
  kraken-mac lcd dashboard          Show the dashboard once with live readings
  kraken-mac lcd test               Show an orientation test pattern
  kraken-mac lcd preview FILE.bmp [CPU] [FIELDS]
                                    Render the dashboard to a file with sample values
  kraken-mac smc-dump [PREFIX]      List numeric SMC keys (find the CPU temperature key)

Talking to the running service (changes need an administrator account, no sudo):
  kraken-mac ctl status             Live status as JSON
  kraken-mac ctl get-config         Print the config the service is using
  kraken-mac ctl set-config FILE    Validate FILE, save it as the config and apply it
  kraken-mac ctl reload             Re-read the config file after editing it

Config: /etc/kraken-mac.toml (built-in defaults if missing)
";

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |i: usize| args.get(i).map(String::as_str);
    match arg(0) {
        Some("status") => status(args.iter().any(|a| a == "--trace")),
        Some("run") => {
            let path = config_path(&args)?;
            daemon::run(config::Config::load(&path)?, path)
        }
        Some("ctl") => ctl(arg(1), arg(2)),
        Some("install") => service::install(),
        Some("uninstall") => service::uninstall(),
        Some("set") => set(arg(1), arg(2)),
        Some("restore") => restore(&load_config(&args)?),
        Some("print-config") => {
            print!("{}", config::DEFAULT_TOML);
            Ok(())
        }
        Some("lcd") => lcd(arg(1), arg(2), args.iter().any(|a| a == "--trace")),
        Some("smc-dump") => smc_dump(arg(1)),
        Some("-V" | "--version") => {
            println!("kraken-mac {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Some("-h" | "--help") | None => {
            print!("{USAGE}");
            Ok(())
        }
        Some(other) => bail!("unknown command: {other}\n\n{USAGE}"),
    }
}

fn config_path(args: &[String]) -> Result<PathBuf> {
    Ok(match args.iter().position(|a| a == "--config") {
        Some(i) => match args.get(i + 1) {
            Some(p) => PathBuf::from(p),
            None => bail!("--config needs a path"),
        },
        None => PathBuf::from(config::DEFAULT_PATH),
    })
}

fn load_config(args: &[String]) -> Result<config::Config> {
    config::Config::load(&config_path(args)?)
}

fn ctl(action: Option<&str>, value: Option<&str>) -> Result<()> {
    use serde_json::json;
    match action {
        Some("status") => {
            let r = ipc::request(&json!({"cmd": "status"}))?;
            println!("{}", serde_json::to_string_pretty(&r["status"])?);
        }
        Some("get-config") => {
            let r = ipc::request(&json!({"cmd": "get_config"}))?;
            let cfg: config::Config = serde_json::from_value(r["config"].clone())?;
            print!("{}", cfg.to_toml()?);
        }
        Some("set-config") => {
            let Some(file) = value else {
                bail!("usage: kraken-mac ctl set-config FILE");
            };
            let cfg = config::Config::load(std::path::Path::new(file))?;
            ipc::request(&json!({"cmd": "set_config", "config": cfg}))?;
            println!("config applied and saved");
        }
        Some("reload") => {
            ipc::request(&json!({"cmd": "reload"}))?;
            println!("config reloaded");
        }
        _ => bail!("usage: kraken-mac ctl <status|get-config|set-config FILE|reload>"),
    }
    Ok(())
}

fn open_device() -> Result<Kraken> {
    let api = hidapi::HidApi::new()?;
    let mut kraken = Kraken::open(&api)?;
    kraken.initialize()?;
    Ok(kraken)
}

/// Print numeric SMC keys, optionally only those starting with `prefix`.
fn smc_dump(prefix: Option<&str>) -> Result<()> {
    let smc = smc::Smc::open()?;
    println!("SMC keys: {}", smc.key_count()?);
    for (key, ty, val) in smc.numeric_keys()? {
        if prefix.is_none_or(|p| key.starts_with(p)) {
            println!("{key}  {ty}  {val:.2}");
        }
    }
    Ok(())
}

fn status(trace: bool) -> Result<()> {
    let smc = smc::Smc::open()?;
    match smc::detect_cpu_temp_key(&smc) {
        Some(key) => {
            let t = smc.read(key)?.as_f64().unwrap_or(f64::NAN);
            println!("{:<18}{t:>6.1} °C   (SMC {key})", "CPU temperature");
        }
        None => println!("CPU temperature   not found (try `kraken-mac smc-dump T`)"),
    }

    let api = hidapi::HidApi::new()?;
    let mut kraken = Kraken::open(&api)?;
    kraken.trace = trace;
    let (major, minor, patch) = kraken.initialize()?;
    let s = kraken.status()?;
    match s.liquid_c {
        Some(t) => println!("{:<18}{t:>6.1} °C", "Liquid temperature"),
        None => println!(
            "{:<18}invalid reading (firmware fault?)",
            "Liquid temperature"
        ),
    }
    println!("{:<18}{:>6} rpm  {:>3} %", "Pump", s.pump_rpm, s.pump_duty);
    println!("{:<18}{:>6} rpm  {:>3} %", "Fans", s.fan_rpm, s.fan_duty);
    println!("{:<18}{major}.{minor}.{patch}", "Firmware");
    Ok(())
}

fn set(channel: Option<&str>, duty: Option<&str>) -> Result<()> {
    let channel = match channel {
        Some("pump") => Channel::Pump,
        Some("fan" | "fans") => Channel::Fan,
        _ => bail!("usage: kraken-mac set <pump|fan> <DUTY>"),
    };
    let Some(duty) = duty.and_then(|d| d.trim_end_matches('%').parse::<u8>().ok()) else {
        bail!("duty must be a number between 0 and 100");
    };
    let (min, max) = channel.duty_range();
    let applied = duty.clamp(min, max);
    if applied != duty {
        eprintln!("note: {duty} % is outside the safe range, using {applied} %");
    }

    let mut kraken = open_device()?;
    kraken.set_fixed(channel, applied)?;
    println!("{channel:?} set to {applied} %. Watching speeds for 6 s:");
    watch(&mut kraken)
}

fn restore(cfg: &config::Config) -> Result<()> {
    let mut kraken = open_device()?;
    kraken.set_curve(Channel::Pump, &curve::firmware_curve(&cfg.pump.liquid, 0))?;
    kraken.set_curve(Channel::Fan, &curve::firmware_curve(&cfg.fan.liquid, 0))?;
    println!("Baseline curves loaded. Watching speeds for 6 s:");
    watch(&mut kraken)
}

fn watch(kraken: &mut Kraken) -> Result<()> {
    for _ in 0..3 {
        std::thread::sleep(Duration::from_secs(2));
        let s = kraken.status()?;
        println!(
            "  liquid {:.1} °C   pump {:>5} rpm {:>3} %   fans {:>5} rpm {:>3} %",
            s.liquid_c.unwrap_or(f64::NAN),
            s.pump_rpm,
            s.pump_duty,
            s.fan_rpm,
            s.fan_duty
        );
    }
    Ok(())
}

fn lcd(action: Option<&str>, value: Option<&str>, trace: bool) -> Result<()> {
    if action == Some("preview") {
        return lcd_preview(value, std::env::args().nth(4), std::env::args().nth(5));
    }
    // With the service running, let it make the change so it redraws to match.
    // A stale socket left by a crashed service is not answered: fall through.
    if let Some(key @ ("brightness" | "orientation")) = action
        && std::os::unix::net::UnixStream::connect(ipc::socket_path()).is_ok()
    {
        let n: u16 = value
            .and_then(|v| v.trim_end_matches(['%', '°']).parse().ok())
            .ok_or_else(|| anyhow::anyhow!("missing or invalid value"))?;
        ipc::request(&serde_json::json!({"cmd": "lcd", key: n}))?;
        println!("LCD {key} set to {n} (through the service)");
        return Ok(());
    }
    // These would be overwritten by (or fight with) the service's dashboard.
    if matches!(action, Some("liquid" | "test" | "dashboard")) && service_draws_dashboard() {
        bail!(
            "the service is drawing the dashboard on the LCD; change the screen mode in the menu \
             bar app, or set [lcd] mode in /etc/kraken-mac.toml and run `kraken-mac ctl reload`"
        );
    }
    let api = hidapi::HidApi::new()?;
    let mut kraken = Kraken::open(&api)?;
    kraken.trace = trace;
    kraken.initialize()?;
    let info = kraken.lcd_info()?;
    let number = || -> Result<u16> {
        match value.and_then(|v| v.trim_end_matches(['%', '°']).parse().ok()) {
            Some(n) => Ok(n),
            None => bail!("missing or invalid value"),
        }
    };
    match action {
        None | Some("--trace") => {}
        Some("liquid") => kraken.lcd_liquid()?,
        Some("dashboard") => {
            // One frame with live readings (the service keeps it updated).
            let s = kraken.status()?;
            let smc = smc::Smc::open()?;
            let temp = |key: Option<&str>| key.and_then(|k| smc.read(k).ok()?.as_f64());
            let readings = render::Readings {
                cpu: temp(smc::detect_cpu_temp_key(&smc)),
                gpu: temp(smc::detect_temp_key(&smc, smc::GPU_TEMP_KEYS)),
                liquid: s.liquid_c,
                fan_rpm: Some(s.fan_rpm),
                pump_rpm: Some(s.pump_rpm),
                fan_duty: Some(s.fan_duty),
                pump_duty: Some(s.pump_duty),
            };
            let fields = config::Config::load(std::path::Path::new(config::DEFAULT_PATH))?
                .lcd
                .fields;
            let frame = render::Renderer::new().render(&fields, &readings);
            let mut lcd = lcd::Lcd::open()?;
            lcd.reset(&mut kraken)?;
            lcd.show(&mut kraken, &mut lcd::rotate(&frame, info.orientation))?;
            println!(
                "dashboard shown once (cpu {:.1} °C)",
                readings.cpu.unwrap_or(f64::NAN)
            );
        }
        Some("test") => {
            let mut lcd = lcd::Lcd::open()?;
            lcd.reset(&mut kraken)?;
            let mut frame = lcd::rotate(&lcd::test_pattern(), info.orientation);
            let t = std::time::Instant::now();
            lcd.show(&mut kraken, &mut frame)?;
            println!("test pattern uploaded in {} ms", t.elapsed().as_millis());
        }
        Some("brightness") => {
            let b = number()?;
            if b > 100 {
                bail!("brightness must be between 0 and 100");
            }
            kraken.set_lcd(b as u8, info.orientation)?;
        }
        Some("orientation") => kraken.set_lcd(info.brightness, number()?)?,
        Some(other) => bail!("unknown lcd action: {other}"),
    }
    let info = kraken.lcd_info()?;
    println!(
        "LCD brightness {} %, orientation {}°",
        info.brightness, info.orientation
    );
    Ok(())
}

/// Whether a running service has the LCD in dashboard mode.
fn service_draws_dashboard() -> bool {
    ipc::request(&serde_json::json!({"cmd": "get_config"}))
        .is_ok_and(|r| r["config"]["lcd"]["mode"] == "dashboard")
}

/// Render the dashboard with sample values to a BMP file (no device needed).
fn lcd_preview(path: Option<&str>, cpu: Option<String>, fields: Option<String>) -> Result<()> {
    let Some(path) = path else {
        bail!("usage: kraken-mac lcd preview FILE.bmp [CPU] [cpu,liquid,...]");
    };
    let fields: Vec<render::Field> = match fields {
        Some(list) => list
            .split(',')
            .map(|f| toml::Value::String(f.trim().to_string()).try_into())
            .collect::<Result<_, _>>()
            .map_err(|e| anyhow::anyhow!("unknown field: {e}"))?,
        None => config::Lcd::default().fields,
    };
    let readings = render::Readings {
        cpu: Some(cpu.and_then(|c| c.parse().ok()).unwrap_or(47.0)),
        gpu: Some(52.0),
        liquid: Some(29.4),
        fan_rpm: Some(520),
        pump_rpm: Some(1450),
        fan_duty: Some(20),
        pump_duty: Some(40),
    };
    let frame = render::Renderer::new().render(&fields, &readings);
    std::fs::write(path, render::to_bmp(&frame))?;
    println!("wrote {path}");
    Ok(())
}
