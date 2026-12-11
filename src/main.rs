mod config;
mod control;
mod curve;
mod daemon;
mod kraken;
mod lcd;
mod service;
mod smc;

use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Result, bail};

use crate::kraken::{Channel, Kraken};

const USAGE: &str = "\
kraken-mac: NZXT Kraken Z control for macOS

Usage:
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
  kraken-mac lcd test               Show an orientation test pattern
  kraken-mac smc-dump [PREFIX]      List numeric SMC keys (find the CPU temperature key)

Config: /usr/local/etc/kraken-mac.toml (built-in defaults if missing)
";

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |i: usize| args.get(i).map(String::as_str);
    match arg(0) {
        Some("status") => status(args.iter().any(|a| a == "--trace")),
        Some("run") => daemon::run(load_config(&args)?),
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
        Some("-h" | "--help") | None => {
            print!("{USAGE}");
            Ok(())
        }
        Some(other) => bail!("unknown command: {other}\n\n{USAGE}"),
    }
}

fn load_config(args: &[String]) -> Result<config::Config> {
    let path = match args.iter().position(|a| a == "--config") {
        Some(i) => match args.get(i + 1) {
            Some(p) => PathBuf::from(p),
            None => bail!("--config needs a path"),
        },
        None => PathBuf::from(config::DEFAULT_PATH),
    };
    config::Config::load(&path)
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
        Some("test") => {
            let mut lcd = lcd::Lcd::open()?;
            lcd.reset(&mut kraken)?;
            let frame = lcd::rotate(&lcd::test_pattern(), info.orientation);
            let t = std::time::Instant::now();
            lcd.show(&mut kraken, &frame)?;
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
