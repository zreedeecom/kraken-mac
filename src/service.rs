//! Install / uninstall as a launchd daemon (runs as root from boot).

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};

use crate::config;

pub const LABEL: &str = "kraken-mac";
/// The daemon runs as root, so its binary and config must live in
/// root-owned directories: /usr/local/{bin,etc} are often user-writable
/// (Homebrew), which would let any user process swap in code run as root.
const BIN_PATH: &str = "/Library/PrivilegedHelperTools/kraken-mac";
/// Convenience link for the CLI; it only points at the root-owned binary.
const CLI_LINK: &str = "/usr/local/bin/kraken-mac";
/// Config location used by versions before 0.1 shipped; migrated on install.
const OLD_CONFIG: &str = "/usr/local/etc/kraken-mac.toml";
const PLIST_PATH: &str = "/Library/LaunchDaemons/kraken-mac.plist";
pub const LOG_PATH: &str = "/var/log/kraken-mac.log";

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

fn service_loaded() -> bool {
    Command::new("/bin/launchctl")
        .args(["print", &format!("system/{LABEL}")])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Stop the service and wait until launchd has fully unloaded it: the daemon
/// takes a moment to restore the LCD and curves, and bootstrapping again
/// before that fails with an I/O error.
fn stop_service() -> Result<bool> {
    if !service_loaded() {
        return Ok(false);
    }
    let _ = Command::new("/bin/launchctl")
        .args(["bootout", &format!("system/{LABEL}")])
        .stderr(Stdio::null())
        .status();
    let deadline = Instant::now() + Duration::from_secs(15);
    while service_loaded() {
        if Instant::now() > deadline {
            bail!("the running service did not stop");
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Ok(true)
}

/// Make `path` owned by root:wheel with `mode`.
pub(crate) fn own_by_root(path: &str, mode: u32) -> Result<()> {
    let c = std::ffi::CString::new(path)?;
    if unsafe { libc::chown(c.as_ptr(), 0, 0) } != 0 {
        return Err(std::io::Error::last_os_error()).with_context(|| format!("chown {path}"));
    }
    fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
    Ok(())
}

pub fn install() -> Result<()> {
    require_root()?;

    // Validate the config before touching the running service, so a bad edit
    // doesn't leave the machine without a daemon.
    let cfg_path = Path::new(config::DEFAULT_PATH);
    let migrate = !cfg_path.exists() && Path::new(OLD_CONFIG).exists();
    if cfg_path.exists() {
        config::Config::load(cfg_path)?;
    } else if migrate {
        config::Config::load(Path::new(OLD_CONFIG))?;
    }

    if stop_service()? {
        println!("stopped the running service");
    }

    // Binary: copy next to its final place, lock it down, then rename, so a
    // half-written or user-writable file is never in place.
    let exe = std::env::current_exe()?;
    if exe != Path::new(BIN_PATH) {
        let tmp = format!("{BIN_PATH}.new");
        fs::copy(&exe, &tmp).with_context(|| format!("copying binary to {BIN_PATH}"))?;
        own_by_root(&tmp, 0o755)?;
        fs::rename(&tmp, BIN_PATH)?;
    }
    own_by_root(BIN_PATH, 0o755)?;
    println!("binary  {BIN_PATH}");

    // CLI convenience link (replaces the binary older versions put there).
    if fs::create_dir_all("/usr/local/bin").is_ok() {
        let _ = fs::remove_file(CLI_LINK);
        match symlink(BIN_PATH, CLI_LINK) {
            Ok(()) => println!("command {CLI_LINK} -> {BIN_PATH}"),
            Err(e) => println!("note: could not create {CLI_LINK}: {e}"),
        }
    }

    if migrate {
        fs::copy(OLD_CONFIG, cfg_path)?;
        fs::remove_file(OLD_CONFIG)?;
        println!("config  {} (moved from {OLD_CONFIG})", cfg_path.display());
    } else if cfg_path.exists() {
        println!("config  {} (kept existing)", cfg_path.display());
    } else {
        fs::write(cfg_path, config::DEFAULT_TOML)?;
        println!("config  {}", cfg_path.display());
    }
    own_by_root(config::DEFAULT_PATH, 0o644)?;

    fs::write(PLIST_PATH, plist())?;
    own_by_root(PLIST_PATH, 0o644)?;
    println!("service {PLIST_PATH}");

    // launchd can still refuse right after an unload; retry briefly.
    let mut ok = false;
    for attempt in 0..5 {
        if attempt > 0 {
            std::thread::sleep(Duration::from_secs(1));
        }
        let status = Command::new("/bin/launchctl")
            .args(["bootstrap", "system", PLIST_PATH])
            .stderr(Stdio::null())
            .status()
            .context("running launchctl")?;
        if status.success() || service_loaded() {
            ok = true;
            break;
        }
    }
    if !ok {
        bail!(
            "launchctl bootstrap failed; try again, or run: sudo launchctl bootstrap system {PLIST_PATH}"
        );
    }
    println!("\nkraken-mac is running. Log: {LOG_PATH}");
    Ok(())
}

pub fn uninstall() -> Result<()> {
    require_root()?;
    // SIGTERM makes the daemon restore the LCD and the liquid baseline curves.
    if stop_service()? {
        println!("service stopped");
    }
    for path in [PLIST_PATH, BIN_PATH] {
        match fs::remove_file(path) {
            Ok(()) => println!("removed {path}"),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e).with_context(|| format!("removing {path}")),
        }
    }
    // Only remove the CLI link if it is ours.
    if fs::read_link(CLI_LINK).is_ok_and(|t| t == Path::new(BIN_PATH)) {
        fs::remove_file(CLI_LINK)?;
        println!("removed {CLI_LINK}");
    }
    println!("kept {} and {LOG_PATH}", config::DEFAULT_PATH);
    Ok(())
}
