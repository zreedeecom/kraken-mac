# kraken-mac: plan

Fan, pump and LCD control for NZXT Kraken Z (Z53/Z63/Z73) on macOS.

Legend: 👀 = hardware checkpoint, needs Luis to look at the device or listen to the fans.

## Phase 0: read-only probe

- [x] HID access with `hidapi`: open `1e71:3008`, send init (`0x70 0x02 ...`, `0x70 0x01`)
- [x] Read firmware version (`0x10 0x01` -> reply `0x11 0x01`)
- [x] Status (`0x74 0x01` -> reply `0x75 0x01`): liquid temp, pump rpm/duty, fan rpm/duty
- [x] Match replies by header and drain unsolicited reports; log raw headers on first run
- [x] Find CPU temperature: SMCProcessorAMD publishes `TC0P` (sp78); `TG0*` is the GPU
- [x] SMC reader via IOKit FFI; configurable key with auto-detect (AMD and Intel Hackintosh)
- [x] `kraken-mac status` prints everything
- [x] 👀 Luis confirms the numbers look sane (compare liquid temp with the LCD)

## Phase 1: manual control

Firmware 5.11.0. Without a host the firmware follows its own liquid-temperature curve: pump 25-30 %
(~920-1180 rpm) and fans 20 % (~500 rpm) at 29 °C liquid. Measured range: pump up to ~2575 rpm,
fans up to ~1750 rpm at 100 %.

- [x] Write a flat 40-point curve (`0x72 <channel> 0x00 0x00` + duty for 20..59 °C)
- [x] `set <pump|fan> <duty>` with safety floors at the firmware defaults (pump 30 %, fans 20 %)
- [x] 👀 Fans 20 % -> 100 %: ~500 -> ~1750 rpm
- [x] 👀 Pump 100 %: ~2575 rpm, silent according to Luis
- [x] `restore`: baseline liquid curves (pump 40 % -> 100 % at 30-40 °C, fans 20 % -> 100 % at 30-45 °C)

## Phase 2: daemon

- [x] TOML config: curves for pump/fan (CPU and liquid), polling interval, limits
- [x] Control loop: single thread, sole owner of the HID handle
- [x] Firmware curve = max(CPU-derived duty, liquid baseline curve), so the device keeps ramping if
      the daemon dies
- [x] Smoothing + hysteresis + deadband; only write when the target really changes
- [x] Sensor failure -> high duty; emergency thresholds -> 100 %
- [x] Rewrite curves when the device reports less than we wrote (manual override, silent reset)
- [x] Restore baseline curve on SIGTERM / SIGINT
- [x] Re-init after wake from sleep and on USB reconnect
- [x] launchd: LaunchDaemon (runs before login) with KeepAlive; `install` / `uninstall` commands
- [x] 👀 Stress test: 16 threads (openssl) -> CPU 79 °C, fans 75 % / pump 97 % in ~20 s; back to
      20 % / 40 % ~40 s after the load stops
- [x] Footprint: 650 KB binary, 3.5 MB RSS, ~0 % CPU
- [x] 👀 Installed with sudo; load test with the service: fans 20 -> 62 %, noise "very tolerable"
- [x] 👀 Reboot: daemon up 12 s after kernel boot and 15 s before login (Dock); clean stop on
      shutdown restored the baseline
- [ ] Sleep/wake: untested (this Ryzentosh has no stable sleep); the wake re-init and the duty
      mismatch check stay as defensive code
- [x] Log rotation: the daemon renames the log at 1 MB and reopens stdout/stderr (`.log.1` kept)

## Phase 3: LCD

- [x] Built-in liquid temperature mode (`0x38 0x01 0x02 0x00` -> reply `0x39 0x01`, byte 14 = 1)
- [x] Brightness and orientation (`0x30 0x01` -> `0x31 0x01`: brightness byte 0x18, orientation
      byte 0x1a in 90° steps; set with `0x30 0x02`). Kept by the device: 50 % and 270° from Windows
- [x] 👀 Check the LCD: "NZXT 30° Liquid", upright, brightness fine
- [x] Research: image memory is volatile (lost on full power loss), not flash; NZXT CAM itself
      uploads one image per frame; Linux projects refresh every 0.5-5 s without wear reports
- [x] Bulk endpoint on macOS while hidapi holds the HID interface: vendor interface 0 is unclaimed,
      `nusb` claims it; 320x320 upload in ~90 ms; orientation test pattern correct at 270°
- [x] Render a 320x320 dashboard: gauge ring + Inter (OFL, subset to ~10 KB per weight) via `fontdue`;
      fields configurable under `[lcd]`, default cpu, liquid, pump_rpm, fan_rpm
- [x] 👀 Check the dashboard on the LCD (one-shot): Luis likes it
- [x] 👀 Reinstalled; load test: CPU 78 °C, fans 68 %, pump 93 %, no LCD errors in the log
- [x] Memory: RSS 4 MB -> 15-19 MB with the LCD, stable over time (no leak). Frame buffers now
      reused and the frame sent in one bulk transfer instead of 800 x 512 B
- [x] Reinstalled: single-transfer upload works (no LCD errors), RSS ~6 MB (was 15-19 MB)
- [x] Install fixes: root-owned paths (security), wait for the old service before bootstrapping

## Phase 4: menu bar app and release

- [x] Daemon side: control socket `/var/run/kraken-mac.sock` (JSON lines, protocol 1), reads
      open, writes for admin group; validates, saves atomically, hot-reloads (LCD mode included);
      `kraken-mac ctl`; stricter validation (emergency bounds, no duplicate fields)
- [x] 👀 Reinstalled: socket root-owned 0666, `ctl status` as user, orientation 0/270 through the
      service redraws the dashboard, dashboard -> liquid -> dashboard via `ctl set-config` (Luis
      saw each), no LCD errors, RSS 6.3 MB
- [x] Menu bar app (SwiftUI, SwiftPM, `app/`, macOS 13+, ad-hoc signed via `app/build.sh`): live
      status, LCD settings, curve editor, open at login. 👀 Luis tried it all: screen and curves
      apply live. Footprint 11 MB. Installed in /Applications
- [ ] 👀 Open at login survives a reboot (ad-hoc signed `SMAppService.mainApp`)
- [x] Restore Defaults in the curve editor (daemon `get_defaults`); System/Light/Dark appearance
- [x] 👀 Daemon reinstalled; Restore Defaults and appearance checked by Luis (UI stays English)
- [x] Ad-hoc signing for personal use (daemon binary built locally, app via `app/build.sh`)
- [x] Public repo: github.com/zreedeecom/kraken-mac (history checked for personal data first)
- [x] Docs: install, requirements, config, troubleshooting, control socket (README)
- [x] v0.1.0: changelog, `--version`, MSRV 1.88, tag and GitHub release (source only)

## Later

- [ ] Developer ID signing + notarization (if Luis joins the Apple Developer Program): needed so
      prebuilt downloads open without Gatekeeper warnings; sign daemon and app, `notarytool`, staple
- [ ] Homebrew: own tap (`zreedeecom/homebrew-tap`) with a formula that builds the daemon (and a
      cask for the app once it is notarized); `install` still needs sudo, document it as a caveat
- [ ] GitHub releases with prebuilt binaries (best after notarization)
- [ ] Docs: how to add other Kraken models (X3, 2023, 2024)
- [ ] Apple Silicon: untested (SMC keys differ; `Tp01` is in the candidate list)
