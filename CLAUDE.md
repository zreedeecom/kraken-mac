# kraken-mac

## Al empezar

- Run `git fetch` and tell Luis if the current branch is behind its upstream. Don't pull unless he
  asks.

## Project memory

@MEMORY.md

- `MEMORY.md` (in this repo) holds the current state, measured facts, decisions and traps. Only
  what is still true; keep it under ~50-60 lines. Write it in Spanish, like Luis's other repos.
- `CHANGELOG.md` (Keep a Changelog, English): add every user-visible change under `[Unreleased]`
  in the same commit.
- `README.md` is the user manual: any new command or operational step goes into it (cheat sheet
  included), so Luis can find it months later.

## What this is

Rust daemon + CLI that controls an NZXT Kraken Z3 (Z53/Z63/Z73, USB `1e71:3008`) on macOS:
pump/fan duty from CPU and liquid temperature, and the pump LCD. Developed on a Ryzen 7 5800X
Hackintosh (VirtualSMC + SMCProcessorAMD + AMDRyzenCPUPowerManagement). Public, open source
(GPL-3.0-or-later). The plan lives in `todo.md`.

## Tech stack

- Rust (edition 2024), single binary, no async runtime.
- `hidapi` for the HID interface (64-byte reports), a bulk USB crate (`nusb`/`rusb`) only for LCD
  image uploads, IOKit FFI for SMC reads.
- launchd for running in the background.

## Protocol reference

- liquidctl `liquidctl/driver/kraken3.py` (class `KrakenZ3`) and liquidtux `nzxt-kraken3.c`.
- Reimplement, don't copy code. Protocol constants are fine. Credit both projects in the README.

## Conventions

- Code, comments, docs, commits: English (except `MEMORY.md`). Conversation with Luis: Spanish.
- Keep it small and simple; minimal dependencies, disable default features we don't need.
- Safety first: any error path in the control loop ends at high duty, never low. The firmware curve
  must always ramp with liquid temperature in case the daemon dies.
- Never write to the device in a loop without a deadband; don't hammer it with HID reports.
- Hardware changes (writes to the device) are tested with Luis watching/listening. Ask before each
  new kind of write.
- Public repo: never commit device serial numbers, personal paths or personal data.

## Commands

```sh
cargo build --release
cargo run -- status      # read-only device + sensor status
cargo clippy --all-targets
cargo test
```
