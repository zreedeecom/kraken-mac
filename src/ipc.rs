//! Local control socket, used by the menu bar app and `kraken-mac ctl`.
//!
//! One JSON request per connection, one JSON response (a line each). Anyone
//! can read the status; changes require root or a member of the admin group,
//! the same people who could edit the config with sudo before.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::io::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::mpsc::{self, Sender, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::config::Config;
use crate::render::Readings;

pub const SOCKET_PATH: &str = "/var/run/kraken-mac.sock";

/// The socket path; `KRAKEN_MAC_SOCKET` overrides it for testing without root
/// (launchd never sets it).
pub fn socket_path() -> std::path::PathBuf {
    std::env::var_os("KRAKEN_MAC_SOCKET").map_or_else(|| SOCKET_PATH.into(), Into::into)
}
/// Bumped on incompatible changes; clients should check it.
pub const PROTOCOL: u32 = 1;

const MAX_REQUEST: u64 = 64 * 1024;
const IO_TIMEOUT: Duration = Duration::from_secs(2);
const APPLY_TIMEOUT: Duration = Duration::from_secs(10);
const ADMIN_GID: libc::gid_t = 80;

#[derive(Debug, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Request {
    Status,
    GetConfig,
    /// The built-in default config, for "restore defaults".
    GetDefaults,
    SetConfig {
        config: Config,
    },
    /// Re-read the config file (after a hand edit).
    Reload,
    Lcd {
        brightness: Option<u8>,
        orientation: Option<u16>,
    },
}

/// A change for the main loop, which owns the device.
#[derive(Debug)]
pub enum Command {
    SetConfig(Config),
    Reload,
    Lcd {
        brightness: Option<u8>,
        orientation: Option<u16>,
    },
}

pub type Reply = SyncSender<Result<(), String>>;
pub type CommandTx = Sender<(Command, Reply)>;

/// What the daemon publishes once per tick.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Snapshot {
    pub connected: bool,
    pub firmware: Option<String>,
    pub readings: Readings,
    pub cpu_sensor: Option<String>,
    /// CPU-driven targets last computed (the firmware may run higher).
    pub target_pump: Option<u8>,
    pub target_fan: Option<u8>,
    /// "normal", "no_cpu_sensor" or "emergency".
    pub control: String,
    pub lcd_brightness: Option<u8>,
    pub lcd_orientation: Option<u16>,
    /// Unix time of the last update.
    pub updated: u64,
}

pub struct Shared {
    pub snapshot: Mutex<Snapshot>,
    pub config: Mutex<Config>,
}

/// Handle one request. `apply` runs a change on the main loop.
pub fn handle(
    line: &str,
    can_write: bool,
    shared: &Shared,
    apply: impl FnOnce(Command) -> Result<(), String>,
) -> Value {
    let request: Request = match serde_json::from_str(line) {
        Ok(r) => r,
        Err(e) => return error(format!("bad request: {e}")),
    };
    let command = match request {
        Request::Status => {
            let snapshot = shared.snapshot.lock().unwrap().clone();
            return ok(json!({ "status": snapshot }));
        }
        Request::GetConfig => {
            let config = shared.config.lock().unwrap().clone();
            return ok(json!({ "config": config }));
        }
        Request::GetDefaults => return ok(json!({ "config": Config::default() })),
        Request::SetConfig { config } => match config.validate() {
            Ok(()) => Command::SetConfig(config),
            Err(e) => return error(format!("invalid config: {e:#}")),
        },
        Request::Reload => Command::Reload,
        Request::Lcd {
            brightness,
            orientation,
        } => {
            if brightness.is_some_and(|b| b > 100) {
                return error("brightness must be between 0 and 100".into());
            }
            if orientation.is_some_and(|o| !matches!(o, 0 | 90 | 180 | 270)) {
                return error("orientation must be 0, 90, 180 or 270".into());
            }
            Command::Lcd {
                brightness,
                orientation,
            }
        }
    };
    if !can_write {
        return error("not allowed: changes need an administrator account".into());
    }
    match apply(command) {
        Ok(()) => ok(json!({})),
        Err(e) => error(e),
    }
}

fn ok(mut body: Value) -> Value {
    body["ok"] = json!(true);
    stamp(body)
}

fn error(message: String) -> Value {
    stamp(json!({ "ok": false, "error": message }))
}

fn stamp(mut body: Value) -> Value {
    body["protocol"] = json!(PROTOCOL);
    body["version"] = json!(env!("CARGO_PKG_VERSION"));
    body
}

/// Start the socket server on its own thread.
pub fn serve(path: &Path, shared: Arc<Shared>, tx: CommandTx) -> Result<()> {
    if UnixStream::connect(path).is_ok() {
        bail!("another kraken-mac is already serving {}", path.display());
    }
    let _ = std::fs::remove_file(path);
    let listener =
        UnixListener::bind(path).with_context(|| format!("binding {}", path.display()))?;
    // Reads are open to everyone; writes are checked per connection.
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o666))?;
    std::thread::Builder::new()
        .name("ipc".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                // A misbehaving client only affects its own connection.
                let _ = serve_one(stream, &shared, &tx);
            }
        })?;
    Ok(())
}

fn serve_one(stream: UnixStream, shared: &Shared, tx: &CommandTx) -> Result<()> {
    stream.set_read_timeout(Some(IO_TIMEOUT))?;
    stream.set_write_timeout(Some(IO_TIMEOUT))?;
    let can_write = peer_is_admin(&stream);
    let mut line = String::new();
    BufReader::new((&stream).take(MAX_REQUEST)).read_line(&mut line)?;
    let response = handle(line.trim(), can_write, shared, |command| {
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        tx.send((command, reply_tx))
            .map_err(|_| "daemon is shutting down".to_string())?;
        reply_rx
            .recv_timeout(APPLY_TIMEOUT)
            .map_err(|_| "timed out applying the change".to_string())?
    });
    let mut out = serde_json::to_vec(&response)?;
    out.push(b'\n');
    (&stream).write_all(&out)?;
    Ok(())
}

/// Root, or a member of the admin group.
fn peer_is_admin(stream: &UnixStream) -> bool {
    let (mut uid, mut gid) = (0, 0);
    if unsafe { libc::getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) } != 0 {
        return false;
    }
    uid == 0 || user_in_group(uid, ADMIN_GID)
}

fn user_in_group(uid: libc::uid_t, group: libc::gid_t) -> bool {
    // SAFETY: getpwuid_r/getgrouplist with buffers we own.
    unsafe {
        let mut pwd: libc::passwd = std::mem::zeroed();
        let mut buf = vec![0 as libc::c_char; 4096];
        let mut result = std::ptr::null_mut();
        if libc::getpwuid_r(uid, &mut pwd, buf.as_mut_ptr(), buf.len(), &mut result) != 0
            || result.is_null()
        {
            return false;
        }
        let mut groups = vec![0 as libc::c_int; 256];
        let mut count = groups.len() as libc::c_int;
        if libc::getgrouplist(
            pwd.pw_name,
            pwd.pw_gid as libc::c_int,
            groups.as_mut_ptr(),
            &mut count,
        ) < 0
        {
            return false;
        }
        groups[..count.max(0) as usize].contains(&(group as libc::c_int))
    }
}

/// Client side: send one request and return the response body.
pub fn request(body: &Value) -> Result<Value> {
    let path = socket_path();
    let mut stream = UnixStream::connect(&path).with_context(|| {
        format!(
            "cannot reach the service at {}; is it installed and running?",
            path.display()
        )
    })?;
    stream.set_read_timeout(Some(APPLY_TIMEOUT + IO_TIMEOUT))?;
    let mut line = serde_json::to_vec(body)?;
    line.push(b'\n');
    stream.write_all(&line)?;
    let mut response = String::new();
    BufReader::new(stream).read_line(&mut response)?;
    let value: Value = serde_json::from_str(&response).context("bad response from the service")?;
    if value["ok"] != json!(true) {
        bail!("{}", value["error"].as_str().unwrap_or("request failed"));
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shared() -> Shared {
        Shared {
            snapshot: Mutex::new(Snapshot::default()),
            config: Mutex::new(Config::default()),
        }
    }

    #[test]
    fn status_is_open_to_everyone() {
        let r = handle(r#"{"cmd":"status"}"#, false, &shared(), |_| unreachable!());
        assert_eq!(r["ok"], true);
        assert_eq!(r["protocol"], PROTOCOL);
        assert!(r["status"].is_object());
    }

    #[test]
    fn changes_need_admin() {
        let r = handle(r#"{"cmd":"reload"}"#, false, &shared(), |_| unreachable!());
        assert_eq!(r["ok"], false);
        let r = handle(r#"{"cmd":"reload"}"#, true, &shared(), |c| {
            assert!(matches!(c, Command::Reload));
            Ok(())
        });
        assert_eq!(r["ok"], true);
    }

    #[test]
    fn set_config_is_validated_before_applying() {
        let s = shared();
        let mut cfg = serde_json::to_value(Config::default()).unwrap();
        cfg["cpu_emergency_c"] = json!(200.0);
        let line = json!({"cmd": "set_config", "config": cfg}).to_string();
        let r = handle(&line, true, &s, |_| unreachable!());
        assert_eq!(r["ok"], false);
        assert!(r["error"].as_str().unwrap().contains("cpu_emergency_c"));
    }

    #[test]
    fn get_config_round_trips_into_set_config() {
        let s = shared();
        let got = handle(r#"{"cmd":"get_config"}"#, false, &s, |_| unreachable!());
        let line = json!({"cmd": "set_config", "config": got["config"]}).to_string();
        let r = handle(&line, true, &s, |c| match c {
            Command::SetConfig(cfg) if cfg == Config::default() => Ok(()),
            other => Err(format!("unexpected {other:?}")),
        });
        assert_eq!(r["ok"], true, "{r}");
    }

    #[test]
    fn defaults_are_open_to_everyone() {
        let r = handle(
            r#"{"cmd":"get_defaults"}"#,
            false,
            &shared(),
            |_| unreachable!(),
        );
        let cfg: Config = serde_json::from_value(r["config"].clone()).unwrap();
        assert_eq!(cfg, Config::default());
    }

    #[test]
    fn lcd_values_are_checked() {
        let r = handle(
            r#"{"cmd":"lcd","orientation":45}"#,
            true,
            &shared(),
            |_| unreachable!(),
        );
        assert_eq!(r["ok"], false);
    }

    #[test]
    fn current_user_admin_check_runs() {
        // Just exercises the libc calls; the result depends on the machine.
        let _ = user_in_group(unsafe { libc::getuid() }, ADMIN_GID);
        assert!(!user_in_group(u32::MAX - 1, ADMIN_GID));
    }

    #[test]
    fn server_answers_on_a_socket() {
        let path =
            std::env::temp_dir().join(format!("kraken-mac-test-{}.sock", std::process::id()));
        let (tx, _rx) = mpsc::channel();
        serve(&path, Arc::new(shared()), tx).unwrap();
        let mut stream = UnixStream::connect(&path).unwrap();
        stream.write_all(b"{\"cmd\":\"status\"}\n").unwrap();
        let mut response = String::new();
        BufReader::new(stream).read_line(&mut response).unwrap();
        let v: Value = serde_json::from_str(&response).unwrap();
        assert_eq!(v["ok"], true);
        let _ = std::fs::remove_file(&path);
    }
}
