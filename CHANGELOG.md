# Changelog

All notable changes to this project are documented here.
Format: [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). Versioning:
[SemVer](https://semver.org/).

## [Unreleased]

### Added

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
- TOML configuration at `/usr/local/etc/kraken-mac.toml` (`kraken-mac print-config` shows the
  defaults).
- `kraken-mac uninstall` to stop and remove the service.
- `kraken-mac restore` to load the liquid-temperature baseline curves.
- `kraken-mac set <pump|fan> <duty>` for manual tests, clamped to safe floors (pump 30 %, fans 20 %).
- `kraken-mac status`: CPU temperature, liquid temperature, pump and fan speed/duty, firmware
  version. Works while the service is running.
- `kraken-mac smc-dump [prefix]` to find the CPU temperature key on other machines.
- Support for NZXT Kraken Z53/Z63/Z73 (`1e71:3008`) over HID, tested on a Z73 with firmware 5.11.0.
