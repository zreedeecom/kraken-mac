# kraken-mac

Fan, pump and LCD control for **NZXT Kraken Z** liquid coolers (Z53, Z63, Z73) on macOS.

NZXT CAM only exists for Windows. On a Mac (typically a Hackintosh) the Kraken is left on its own:
it follows a slow built-in curve based on the liquid temperature alone, so pump and fans stay low
however hot the CPU gets. `kraken-mac` is a small native service, written in Rust, that brings back
CPU-aware control, plus a menu bar app to watch and tune it.

> **Status: early.** Version 0.1, tested on one machine (Kraken Z73 on a Ryzen Hackintosh). Use at
> your own risk.

## Features

- Pump and fan duty from configurable curves, based on the CPU temperature (from the SMC) and the
  liquid temperature (from the Kraken).
- Fail safe: if the CPU sensor can't be read or a temperature crosses an emergency threshold,
  pump and fans go to 100 %. If the service itself stops, the cooler keeps following a
  liquid-temperature curve stored in its firmware, never a low fixed speed.
- Live readings on the pump's LCD: CPU temperature with a gauge ring, liquid temperature, pump and
  fan speed (configurable), or the built-in liquid screen.
- Menu bar app: live temperatures, LCD settings and a graphical curve editor.
- Small footprint: a single ~1.2 MB binary, about 6 MB of memory, no measurable CPU.

## Requirements

- macOS 13 or later (developed on macOS 15). Intel or AMD; Apple Silicon is untested.
- A Kraken Z53, Z63 or Z73 connected to an internal USB header.
- A readable CPU temperature in the SMC: on a Hackintosh, a VirtualSMC sensor plugin (see
  [CPU temperature on a Hackintosh](#cpu-temperature-on-a-hackintosh)).
- To build: Rust 1.88 or newer, and Xcode or the Command Line Tools for the menu bar app.

## Supported hardware

| Device | USB ID | Status |
| --- | --- | --- |
| NZXT Kraken Z73 | `1e71:3008` | tested (firmware 5.11.0) |
| NZXT Kraken Z53 / Z63 | `1e71:3008` | same device and protocol, untested |

Other Kraken models (X3, 2023, 2024) use a similar protocol and may be added later.

## How it works

The Kraken firmware stores one duty curve per channel (pump, fans), indexed by **liquid**
temperature. `kraken-mac` keeps a liquid baseline curve in the firmware and, once per second, reads
the **CPU** temperature from the SMC and raises the floor of that curve when the CPU needs more
cooling. The cooler always runs at whichever asks for more.

- CPU temperature is smoothed: fast to rise, slow to fall, so short bursts don't rev the fans.
- The device is only written to when the target changes by a few percent.
- If the CPU sensor can't be read, or a temperature crosses the emergency threshold, pump and fans
  go to 100 %.
- If the daemon dies, the firmware keeps following the liquid baseline on its own. On a clean stop
  the plain baseline is restored.
- The device is reinitialized after sleep and when it is reconnected.

## Install

Requires Rust (`brew install rust` or [rustup](https://rustup.rs)).

```sh
git clone https://github.com/zreedeecom/kraken-mac.git
cd kraken-mac
cargo build --release
./target/release/kraken-mac status          # check that the cooler and CPU sensor are found
sudo ./target/release/kraken-mac install    # install as a launchd service, starts at boot
```

The service runs as root, so everything it runs or reads lives in root-owned locations: on many
Macs `/usr/local/bin` and `/usr/local/etc` belong to the user (Homebrew), and a root service
started from there could be hijacked by any program running as that user.

This installs:

| Path | What |
| --- | --- |
| `/Library/PrivilegedHelperTools/kraken-mac` | the binary (root-owned) |
| `/usr/local/bin/kraken-mac` | link to it, so `kraken-mac` works in any terminal |
| `/etc/kraken-mac.toml` | configuration (root-owned, kept on reinstall) |
| `/Library/LaunchDaemons/kraken-mac.plist` | launchd service |
| `/var/log/kraken-mac.log` | log (rotated at 1 MB; the previous one is kept as `.log.1`) |
| `/var/run/kraken-mac.sock` | control socket, created while the service runs |

Then, optionally, the menu bar app: `./app/build.sh --install` (see [Menu bar app](#menu-bar-app)).

To remove everything: `sudo kraken-mac uninstall` (keeps the config and the log), and drag
`/Applications/Kraken Mac.app` to the Trash.

## Usage

```
kraken-mac --version              Print the version
kraken-mac status [--trace]       Show device and sensor status (read-only)
kraken-mac run [--config PATH]    Run the control loop in the foreground
sudo kraken-mac install           Install and start as a background service
sudo kraken-mac uninstall         Stop and remove the background service
kraken-mac set <pump|fan> <DUTY>  Set a fixed duty in % (clamped: pump 30-100, fan 20-100)
kraken-mac restore [--config PATH]
                                  Load the liquid-temperature baseline curves
kraken-mac lcd                    Show LCD brightness and orientation
kraken-mac lcd liquid             Show the built-in liquid temperature screen
kraken-mac lcd brightness <0-100> Set LCD brightness
kraken-mac lcd orientation <DEG>  Rotate the LCD: 0, 90, 180 or 270
kraken-mac lcd dashboard          Show the dashboard once with live readings
kraken-mac lcd test               Show an orientation test pattern
kraken-mac lcd preview FILE.bmp [CPU] [FIELDS]
                                  Render the dashboard to an image file (no device needed)
kraken-mac print-config           Print the default configuration
kraken-mac smc-dump [PREFIX]      List numeric SMC keys (find the CPU temperature key)

kraken-mac ctl status             Live status from the running service, as JSON
kraken-mac ctl get-config         Print the config the service is using
kraken-mac ctl set-config FILE    Validate FILE, save it as the service config and apply it
kraken-mac ctl reload             Re-read /etc/kraken-mac.toml after editing it
```

`status` works while the service is running. With the service running, `lcd brightness` and
`lcd orientation` go through it, so the dashboard is redrawn to match; `lcd liquid`, `lcd test` and
`lcd dashboard` refuse to run while the service draws the dashboard. `set` and `restore` are for
testing: while the service runs, it takes control back within a couple of seconds.

## Menu bar app

`app/` holds a small SwiftUI menu bar app (macOS 13 or later) that talks to the service:

- the CPU temperature in the menu bar, with a warning sign when the service is missing, the Kraken
  is disconnected or the fans are forced to 100 %
- readings, and the pump screen settings: mode, main reading, up to four more, brightness, rotation
- a curve editor (Curves…): drag points, click empty space to add one, Restore Defaults, Apply to
  send
- System, Light or Dark appearance
- Open at login
- the app and service versions at the bottom of the menu

Build and install it (needs Xcode or the Command Line Tools; no sudo):

```sh
./app/build.sh --install     # builds app/build/Kraken Mac.app, copies it to /Applications, opens it
```

It is signed ad-hoc, which is fine on the Mac that built it. Changes made in the app are validated
and saved by the service, so they need an administrator account. Memory: about 11 MB.

After reinstalling the app, untick and tick Open at login again if it stops opening at login.

## Cheat sheet

Everyday operations once the service is installed.

| I want to... | Command |
| --- | --- |
| See temperatures and speeds | `kraken-mac status` |
| Follow what the service is doing | `tail -f /var/log/kraken-mac.log` |
| Check the service is loaded and running | `sudo launchctl print system/kraken-mac \| grep -E "state\|pid"` |
| Change the curves | `sudo nano /etc/kraken-mac.toml`, then `kraken-mac ctl reload` |
| See what the service is using | `kraken-mac ctl status` and `kraken-mac ctl get-config` |
| Restart the service | `sudo launchctl kickstart -k system/kraken-mac` |
| Stop it until the next boot | `sudo launchctl bootout system/kraken-mac` |
| Start it again | `sudo launchctl bootstrap system /Library/LaunchDaemons/kraken-mac.plist` |
| Test a config without installing it | `kraken-mac run --config ./my.toml` (stop the service first) |
| Control fans by hand for a while | stop the service, then `kraken-mac set fan 60` |
| Update after pulling new code | `cargo build --release && sudo ./target/release/kraken-mac install` |
| Update the menu bar app | `./app/build.sh --install` |
| Go back to the default curves | `kraken-mac print-config > /tmp/k.toml && kraken-mac ctl set-config /tmp/k.toml` |
| Remove everything but the config and log | `sudo kraken-mac uninstall` |
| See the default config | `kraken-mac print-config` |
| Change what the LCD shows, or go back to the built-in screen | the menu bar app, or edit `[lcd]` in the config and `kraken-mac ctl reload` |
| Change LCD brightness / rotation | the menu bar app, or `kraken-mac lcd brightness 70`, `kraken-mac lcd orientation 90` |
| Check the installed version | `kraken-mac --version` |
| Preview an LCD layout | `kraken-mac lcd preview /tmp/lcd.bmp 65 cpu,liquid,gpu && open /tmp/lcd.bmp` |
| Debug the USB protocol | `kraken-mac status --trace` |

Reinstalling keeps your config. A config with errors is rejected by `install` before the running
service is touched, so the previous one keeps running. `install` waits for the old service to stop
(it restores the LCD and curves on the way out) before starting the new one.

## Troubleshooting

- **"could not open the Kraken Z"**: check the cooler's internal USB cable is connected to a
  motherboard header, and that `system_profiler SPUSBDataType | grep -A3 Kraken` lists it.
- **"CPU temperature not found"**: the VirtualSMC sensor plugin isn't loaded, or publishes a
  different key. Run `kraken-mac smc-dump T` and set `cpu_sensor` in the config. Until then the
  service runs pump and fans at 100 %, on purpose.
- **Fans stuck at 100 %**: look at the log. `CPU temperature unavailable` or `EMERGENCY` explain it.
- **The menu bar app says the service is not running**: install it (`sudo kraken-mac install`) or
  check it with `sudo launchctl print system/kraken-mac`. If the app reports a protocol mismatch,
  rebuild both from the same checkout.
- **"not allowed: changes need an administrator account"**: the app and `kraken-mac ctl` can only
  change settings from an administrator account.
- **Nothing in the log after a reboot**: `sudo launchctl print system/kraken-mac` shows the last
  exit code; run `sudo kraken-mac run` in a terminal to see the error.
- **`--trace` output**: the device replies include an identifier (bytes 2 to 13). Mask them before
  posting traces publicly.

## Control socket

The service listens on `/var/run/kraken-mac.sock`: one JSON request per connection, one JSON line
back. Anyone can read the status; changes need root or an administrator account (the same people
who could edit the config with `sudo`). Every response carries `ok`, `protocol` (currently 1) and
`version`; errors come as `{"ok": false, "error": "..."}`.

| Request | Answer |
| --- | --- |
| `{"cmd":"status"}` | `status`: readings, targets, control state, LCD brightness and orientation |
| `{"cmd":"get_config"}` | `config`: the config in use |
| `{"cmd":"get_defaults"}` | `config`: the built-in defaults |
| `{"cmd":"set_config","config":{...}}` | validates, saves to `/etc/kraken-mac.toml`, applies |
| `{"cmd":"reload"}` | re-reads the config file |
| `{"cmd":"lcd","brightness":50,"orientation":270}` | either field is optional |

Try it by hand: `echo '{"cmd":"status"}' | nc -U /var/run/kraken-mac.sock`.

To test a build without root and without touching the installed service, point both sides at
another socket: `KRAKEN_MAC_SOCKET=/tmp/k.sock kraken-mac run --config ./test.toml`, and the same
variable for `kraken-mac ctl ...`. Use `mode = "off"` in that config: the installed service owns
the LCD.

## Configuration

Edit `/etc/kraken-mac.toml` (`sudo nano /etc/kraken-mac.toml`), then apply it with
`kraken-mac ctl reload`: no restart needed. A config with errors is refused and the service keeps
the one it has. Saving from the menu bar app or `ctl set-config` rewrites the file without the
comments. The defaults (`kraken-mac print-config`):

```toml
interval_secs = 1.0
cpu_sensor = "auto"          # or an SMC key such as "TC0P"
cpu_emergency_c = 90.0
liquid_emergency_c = 50.0

[fan]                        # [temperature °C, duty %]
cpu = [[55, 20], [75, 60], [85, 100]]
liquid = [[30, 20], [45, 100]]

[pump]
cpu = [[55, 40], [80, 100]]
liquid = [[30, 40], [40, 100]]

[lcd]
mode = "dashboard"           # "dashboard", "liquid" (built-in screen) or "off"
fields = ["cpu", "liquid", "pump_rpm", "fan_rpm"]
```

### LCD dashboard

With `mode = "dashboard"` the service draws the screen itself: the first reading in `fields` is
shown large, with a ring that fills up and turns from green to amber to red; the second goes below
it, the next two at the top and a fifth at the bottom edge. Available readings: `cpu`, `gpu`,
`liquid`, `fan_rpm`, `pump_rpm`, `fan_duty`, `pump_duty`.

The image is uploaded only when a shown value changes, at most every 2 seconds (~90 ms per
upload). The image memory is volatile, so there is no flash wear. If the screen fails, it falls
back to the built-in liquid screen without affecting cooling; when the service stops, the
built-in screen is restored so no stale reading is left on display. Brightness and rotation are
kept by the device (`kraken-mac lcd brightness`, `kraken-mac lcd orientation`).

Try a layout before changing the config:
`kraken-mac lcd preview /tmp/lcd.bmp 65 cpu,liquid,gpu && open /tmp/lcd.bmp`.

The pump never goes below 30 % and the fans below 20 %, the Kraken's own defaults.

### CPU temperature on a Hackintosh

The CPU temperature comes from the SMC, so a VirtualSMC sensor plugin must be loaded:
`SMCProcessorAMD` (with `AMDRyzenCPUPowerManagement`) on AMD, `SMCProcessor` on Intel. `auto`
tries the usual keys (`TC0P`, `TC0D`, ...). If none works, run `kraken-mac smc-dump T` to list the
temperature keys and set `cpu_sensor` explicitly. Real Macs should also work, but are untested.

## Credits

The USB protocol was reverse engineered by the [liquidctl](https://github.com/liquidctl/liquidctl)
project and the [liquidtux](https://github.com/liquidctl/liquidtux) Linux kernel drivers. This
project is an independent Rust implementation for macOS and would not exist without their work.

The LCD font is [Inter](https://github.com/rsms/inter) by Rasmus Andersson, under the SIL Open
Font License (`assets/fonts/OFL.txt`), subset to basic Latin.

NZXT and Kraken are trademarks of NZXT, Inc. This project is not affiliated with or endorsed by NZXT.

## License

[GPL-3.0-or-later](LICENSE)
