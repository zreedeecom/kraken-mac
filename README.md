# kraken-mac

Fan, pump and LCD control for **NZXT Kraken Z** liquid coolers (Z53, Z63, Z73) on macOS.

NZXT CAM only exists for Windows. On a Mac (typically a Hackintosh) the Kraken boots into its
default mode: pump and fans spin at a fixed speed no matter how hot the CPU gets. `kraken-mac` is a
small native daemon, written in Rust, that brings back temperature-based control.

> **Status: experimental.** Under active development and tested on one machine so far. Use at your
> own risk.

## Goals

- Read liquid temperature, pump and fan speed from the Kraken over USB.
- Read CPU temperature from the SMC (VirtualSMC sensor plugins on Hackintosh).
- Drive pump and fan duty from configurable curves based on CPU and liquid temperature.
- Fail safe: if a sensor or the daemon fails, the cooler falls back to a liquid-temperature curve
  stored in the device firmware, never to a low fixed speed.
- Show liquid and CPU temperature on the pump's LCD.
- Small footprint: a single binary, no runtime, a few MB of memory.

## Supported hardware

| Device | USB ID | Status |
| --- | --- | --- |
| NZXT Kraken Z53 / Z63 / Z73 | `1e71:3008` | in development (tested on Z73) |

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

Footprint: ~650 KB binary, ~3.5 MB of memory, no measurable CPU.

## Install

Requires Rust (`brew install rust` or [rustup](https://rustup.rs)).

```sh
cargo build --release
./target/release/kraken-mac status          # check that the cooler and CPU sensor are found
sudo ./target/release/kraken-mac install    # install as a launchd service, starts at boot
```

This installs:

| Path | What |
| --- | --- |
| `/usr/local/bin/kraken-mac` | the binary |
| `/usr/local/etc/kraken-mac.toml` | configuration (kept on reinstall) |
| `/Library/LaunchDaemons/kraken-mac.plist` | launchd service |
| `/var/log/kraken-mac.log` | log |

To remove it: `sudo kraken-mac uninstall`.

## Usage

```
kraken-mac status [--trace]       Show device and sensor status (read-only)
kraken-mac run [--config PATH]    Run the control loop in the foreground
sudo kraken-mac install           Install and start as a background service
sudo kraken-mac uninstall         Stop and remove the background service
kraken-mac set <pump|fan> <DUTY>  Set a fixed duty in % (clamped: pump 30-100, fan 20-100)
kraken-mac restore                Load the liquid-temperature baseline curves
kraken-mac print-config           Print the default configuration
kraken-mac smc-dump [PREFIX]      List numeric SMC keys (find the CPU temperature key)
```

`status` works while the service is running. `set` is for testing: the service overrides it on its
next change.

## Configuration

Edit `/usr/local/etc/kraken-mac.toml`, then restart the service with
`sudo launchctl kickstart -k system/kraken-mac`. The defaults (`kraken-mac print-config`):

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
```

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

NZXT and Kraken are trademarks of NZXT, Inc. This project is not affiliated with or endorsed by NZXT.

## License

[GPL-3.0-or-later](LICENSE)
