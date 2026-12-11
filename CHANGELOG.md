# Changelog

All notable changes to this project are documented here.
Format: [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). Versioning:
[SemVer](https://semver.org/).

## [Unreleased]

### Added

- Menu bar app (`app/`, SwiftUI): live status, pump screen settings, curve editor, open at
  login. `app/build.sh --install` builds an ad-hoc signed bundle into /Applications.
- Menu bar app: Restore Defaults in the curve editor (from the service's new `get_defaults`
  request) and a System / Light / Dark appearance setting.
- Control socket at `/var/run/kraken-mac.sock` (JSON lines) for the upcoming menu bar app: live
  status, read and change the config, LCD brightness and orientation. Reads are open; changes need
  an administrator account.
- `kraken-mac ctl status|get-config|set-config FILE|reload`.
- Config changes apply without restarting the service, LCD mode switches included.
- The service rotates its own log at 1 MB, keeping the previous one as `.log.1`.

### Changed

- `lcd brightness` and `lcd orientation` go through the service when it runs, so the dashboard is
  redrawn with the new orientation.
- Stricter config validation: emergency thresholds must stay within 60-95 °C (CPU) and 35-60 °C
  (liquid), curves take 1 to 16 points within 0-110 °C, no repeated LCD readings.

### Security

- The service's binary and config now live in root-owned locations
  (`/Library/PrivilegedHelperTools/kraken-mac`, `/etc/kraken-mac.toml`). `/usr/local/bin` and
  `/usr/local/etc` are often user-writable (Homebrew), which let any user process replace code
  run as root. `install` moves an existing config and leaves a `kraken-mac` link in
  `/usr/local/bin`.

### Fixed

- `install` could fail with "Bootstrap failed: 5: Input/output error" when reinstalling: it now
  waits for the old service to stop and retries.

### Added

- LCD dashboard drawn by the service: CPU temperature with a gauge ring that changes colour, plus
  liquid temperature and pump/fan speed. Readings are configurable under `[lcd]` (`cpu`, `gpu`,
  `liquid`, `fan_rpm`, `pump_rpm`, `fan_duty`, `pump_duty`; 1 to 5). Uploaded only when a value
  changes; falls back to the built-in liquid screen on errors and when the service stops.
- `kraken-mac lcd dashboard` (one frame with live readings), `lcd test` (orientation pattern) and
  `lcd preview` (render to a BMP file without the device).
- `kraken-mac lcd`: show LCD settings, switch to the built-in liquid temperature screen
  (`lcd liquid`), set brightness (`lcd brightness 0-100`) and orientation (`lcd orientation 0|90|180|270`).
- Background service (`kraken-mac run`, installed with `sudo kraken-mac install` as a launchd
  daemon that starts at boot, before login).
  - Pump and fan duty follow the CPU temperature (SMC) on top of a liquid-temperature curve stored
    in the Kraken firmware, so the cooler keeps reacting to the liquid if the daemon stops.
  - CPU temperature smoothing (fast rise, slow fall) and a deadband, so short bursts don't rev the
    fans and the device isn't flooded with writes.
  - Fails high: 100 % when the CPU sensor can't be read or above the emergency thresholds
    (CPU 90 °C, liquid 50 °C).
  - Rewrites its curves when the device reports running below target (manual override, internal
    reset, missed wake).
  - Reinitializes the device after sleep and on reconnect; restores the liquid baseline on a clean
    stop.
  - Logs every speed change to `/var/log/kraken-mac.log`.
- TOML configuration at `/etc/kraken-mac.toml` (`kraken-mac print-config` shows the
  defaults).
- `kraken-mac uninstall` to stop and remove the service.
- `kraken-mac restore` to load the liquid-temperature baseline curves.
- `kraken-mac set <pump|fan> <duty>` for manual tests, clamped to safe floors (pump 30 %, fans 20 %).
- `kraken-mac status`: CPU temperature, liquid temperature, pump and fan speed/duty, firmware
  version. Works while the service is running.
- `kraken-mac smc-dump [prefix]` to find the CPU temperature key on other machines.
- Support for NZXT Kraken Z53/Z63/Z73 (`1e71:3008`) over HID, tested on a Z73 with firmware 5.11.0.
