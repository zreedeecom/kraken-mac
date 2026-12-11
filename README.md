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

## Building

```sh
cargo build --release
./target/release/kraken-mac --help
```

Usage, configuration and installation as a background service will be documented as the features
land.

## Credits

The USB protocol was reverse engineered by the [liquidctl](https://github.com/liquidctl/liquidctl)
project and the [liquidtux](https://github.com/liquidctl/liquidtux) Linux kernel drivers. This
project is an independent Rust implementation for macOS and would not exist without their work.

NZXT and Kraken are trademarks of NZXT, Inc. This project is not affiliated with or endorsed by NZXT.

## License

[GPL-3.0-or-later](LICENSE)
