mod curve;
mod kraken;
mod smc;

use anyhow::{Result, bail};

const USAGE: &str = "\
kraken-mac: NZXT Kraken Z control for macOS

Usage:
  kraken-mac status [--trace]       Show device and sensor status (read-only)
  kraken-mac set <pump|fan> <DUTY>  Set a fixed duty in % (clamped: pump 30-100, fan 20-100)
  kraken-mac restore                Load the safe liquid-temperature baseline curves
  kraken-mac smc-dump [PREFIX]      List numeric SMC keys (find the CPU temperature key)
";

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("status") => status(args.iter().any(|a| a == "--trace")),
        Some("set") => set(
            args.get(1).map(String::as_str),
            args.get(2).map(String::as_str),
        ),
        Some("restore") => restore(),
        Some("smc-dump") => smc_dump(args.get(1).map(String::as_str)),
        Some("-h" | "--help") | None => {
            print!("{USAGE}");
            Ok(())
        }
        Some(other) => bail!("unknown command: {other}\n\n{USAGE}"),
    }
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
    let mut kraken = kraken::Kraken::open(&api)?;
    kraken.trace = trace;
    let (major, minor, patch) = kraken.initialize()?;
    let s = kraken.status()?;
    println!("{:<18}{:>6.1} °C", "Liquid temperature", s.liquid_c);
    println!("{:<18}{:>6} rpm  {:>3} %", "Pump", s.pump_rpm, s.pump_duty);
    println!("{:<18}{:>6} rpm  {:>3} %", "Fans", s.fan_rpm, s.fan_duty);
    println!("{:<18}{major}.{minor}.{patch}", "Firmware");
    Ok(())
}

fn set(channel: Option<&str>, duty: Option<&str>) -> Result<()> {
    let channel = match channel {
        Some("pump") => kraken::Channel::Pump,
        Some("fan" | "fans") => kraken::Channel::Fan,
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

    let api = hidapi::HidApi::new()?;
    let mut kraken = kraken::Kraken::open(&api)?;
    kraken.initialize()?;
    kraken.set_fixed(channel, applied)?;
    println!("{channel:?} set to {applied} %. Watching speeds for 6 s:");
    for _ in 0..3 {
        std::thread::sleep(std::time::Duration::from_secs(2));
        let s = kraken.status()?;
        println!(
            "  pump {:>5} rpm {:>3} %   fans {:>5} rpm {:>3} %",
            s.pump_rpm, s.pump_duty, s.fan_rpm, s.fan_duty
        );
    }
    Ok(())
}

fn restore() -> Result<()> {
    let api = hidapi::HidApi::new()?;
    let mut kraken = kraken::Kraken::open(&api)?;
    kraken.initialize()?;
    kraken.set_curve(
        kraken::Channel::Pump,
        &curve::firmware_curve(curve::BASELINE_PUMP),
    )?;
    kraken.set_curve(
        kraken::Channel::Fan,
        &curve::firmware_curve(curve::BASELINE_FAN),
    )?;
    println!("Baseline curves loaded. Watching speeds for 6 s:");
    for _ in 0..3 {
        std::thread::sleep(std::time::Duration::from_secs(2));
        let s = kraken.status()?;
        println!(
            "  liquid {:.1} °C   pump {:>5} rpm {:>3} %   fans {:>5} rpm {:>3} %",
            s.liquid_c, s.pump_rpm, s.pump_duty, s.fan_rpm, s.fan_duty
        );
    }
    Ok(())
}
