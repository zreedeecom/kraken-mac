mod kraken;
mod smc;

use anyhow::{Result, bail};

const USAGE: &str = "\
kraken-mac: NZXT Kraken Z control for macOS

Usage:
  kraken-mac status [--trace]     Show device and sensor status (read-only)
  kraken-mac smc-dump [PREFIX]    List numeric SMC keys (find the CPU temperature key)
";

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("status") => status(args.iter().any(|a| a == "--trace")),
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
