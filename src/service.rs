//! Install / uninstall as a launchd daemon (runs as root from boot).

use std::fs;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, bail};

use crate::config;

pub const LABEL: &str = "kraken-mac";
const BIN_PATH: &str = "/usr/local/bin/kraken-mac";
const PLIST_PATH: &str = "/Library/LaunchDaemons/kraken-mac.plist";
const LOG_PATH: &str = "/var/log/kraken-mac.log";

fn plist() -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{LABEL}</string>
    <key>ProgramArguments</key>
    <array>
        <string>{BIN_PATH}</string>
        <string>run</string>
        <string>--config</string>
        <string>{config}</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <true/>
    <key>ThrottleInterval</key>
    <integer>5</integer>
    <key>StandardOutPath</key>
    <string>{LOG_PATH}</string>
    <key>StandardErrorPath</key>
    <string>{LOG_PATH}</string>
</dict>
</plist>
"#,
        config = config::DEFAULT_PATH
    )
}

fn require_root() -> Result<()> {
    if unsafe { libc::geteuid() } != 0 {
        bail!("this command needs administrator rights: run it with sudo");
    }
    Ok(())
}

fn launchctl(args: &[&str]) -> Result<bool> {
    let status = Command::new("/bin/launchctl")
        .args(args)
        .status()
        .context("running launchctl")?;
    Ok(status.success())
}

pub fn install() -> Result<()> {
    require_root()?;

    // Validate an existing config before touching the running service, so a
    // bad edit doesn't leave the machine without a daemon.
    let cfg_path = Path::new(config::DEFAULT_PATH);
    if cfg_path.exists() {
        config::Config::load(cfg_path)?;
    }

    // Stop a running instance first so the binary can be replaced. It fails
    // harmlessly (and noisily) when the service isn't loaded, so stay quiet.
    let _ = Command::new("/bin/launchctl")
        .args(["bootout", &format!("system/{LABEL}")])
        .stderr(std::process::Stdio::null())
        .status();

    let exe = std::env::current_exe()?;
    fs::create_dir_all("/usr/local/bin")?;
    if exe != Path::new(BIN_PATH) {
        // Copy to a temp name and rename, so a running binary is never half-written.
        let tmp = format!("{BIN_PATH}.new");
        fs::copy(&exe, &tmp).with_context(|| format!("copying binary to {BIN_PATH}"))?;
        fs::rename(&tmp, BIN_PATH)?;
    }
    println!("binary  {BIN_PATH}");

    if cfg_path.exists() {
        println!("config  {} (kept existing)", cfg_path.display());
    } else {
        fs::create_dir_all(cfg_path.parent().unwrap())?;
        fs::write(cfg_path, config::DEFAULT_TOML)?;
        println!("config  {}", cfg_path.display());
    }

    fs::write(PLIST_PATH, plist())?;
    println!("service {PLIST_PATH}");

    if !launchctl(&["bootstrap", "system", PLIST_PATH])? {
        bail!("launchctl bootstrap failed");
    }
    println!("\nkraken-mac is running. Log: {LOG_PATH}");
    Ok(())
}

pub fn uninstall() -> Result<()> {
    require_root()?;
    // SIGTERM makes the daemon restore the liquid baseline curves before exiting.
    if launchctl(&["bootout", &format!("system/{LABEL}")])? {
        println!("service stopped");
    }
    for path in [PLIST_PATH, BIN_PATH] {
        match fs::remove_file(path) {
            Ok(()) => println!("removed {path}"),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e).with_context(|| format!("removing {path}")),
        }
    }
    println!("kept {} and {LOG_PATH}", config::DEFAULT_PATH);
    Ok(())
}
