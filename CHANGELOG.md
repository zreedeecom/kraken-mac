# Changelog

All notable changes to this project are documented here.
Format: [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). Versioning:
[SemVer](https://semver.org/).

## [Unreleased]

## [0.1.0] - 2026-12-11

First release. Tested on a Kraken Z73 (firmware 5.11.0) on a Ryzen 7 5800X Hackintosh with
macOS 15.

### Added

- Support for NZXT Kraken Z53/Z63/Z73 (`1e71:3008`) over USB HID.
- Background service (`sudo kraken-mac install`), a launchd daemon that starts at boot, before
  login:
  - Pump and fan duty follow the CPU temperature (SMC) on top of a liquid-temperature curve stored
    in the Kraken firmware, so the cooler keeps reacting to the liquid if the service stops.
  - CPU temperature smoothing (fast rise, slow fall) and a deadband, so short bursts don't rev the
    fans and the device isn't flooded with writes.
  - Fails high: 100 % when the CPU sensor can't be read or above the emergency thresholds
    (CPU 90 °C, liquid 50 °C by default).
  - Rewrites its curves when the device reports running below target (manual override, internal
    reset, missed wake).
  - Reinitializes the device after sleep and on reconnect; restores the liquid baseline on a clean
    stop.
  - Logs speed changes to `/var/log/kraken-mac.log` and rotates it at 1 MB.
- LCD dashboard drawn by the service: CPU temperature with a gauge ring that changes colour, plus
  liquid temperature and pump/fan speed. 1 to 5 readings, chosen from `cpu`, `gpu`, `liquid`,
  `fan_rpm`, `pump_rpm`, `fan_duty`, `pump_duty`. Uploaded only when a value changes; falls back to
  the built-in liquid screen on errors and when the service stops.
- TOML configuration at `/etc/kraken-mac.toml`, validated before use (curves, emergency
  thresholds, LCD readings). `kraken-mac print-config` shows the documented defaults.
- Control socket at `/var/run/kraken-mac.sock` (JSON lines, protocol 1): live status, read, change
  and reload the config, defaults, LCD brightness and orientation. Changes apply without a restart.
  Anyone can read; changes need root or an administrator account.
- Menu bar app (`app/`, SwiftUI, macOS 13+): CPU temperature in the menu bar with warnings, live
  readings, LCD mode/readings/brightness/rotation, a graphical curve editor with Restore Defaults,
  System/Light/Dark appearance and open at login. `app/build.sh --install` builds an ad-hoc signed
  bundle into /Applications.
- Commands: `status`, `run`, `install`, `uninstall`, `set`, `restore`, `print-config`,
  `lcd` (`liquid`, `brightness`, `orientation`, `dashboard`, `test`, `preview`), `smc-dump`,
  `ctl` (`status`, `get-config`, `set-config`, `reload`) and `--version`.

### Security

- Everything the root service runs or reads lives in root-owned locations
  (`/Library/PrivilegedHelperTools/kraken-mac`, `/etc/kraken-mac.toml`); `/usr/local/bin` only
  gets a link for convenience.

[Unreleased]: https://github.com/zreedeecom/kraken-mac/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/zreedeecom/kraken-mac/releases/tag/v0.1.0
