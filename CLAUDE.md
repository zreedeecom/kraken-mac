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
pump/fan duty from CPU and liquid temperature, and the pump LCD. Plus a SwiftUI menu bar app
(`app/`) that talks to the daemon over its control socket. Developed on a Ryzen 7 5800X Hackintosh
(VirtualSMC + SMCProcessorAMD + AMDRyzenCPUPowerManagement). Public, open source
(GPL-3.0-or-later): github.com/zreedeecom/kraken-mac. The plan lives in `todo.md`.

## Tech stack

- Rust (edition 2024, MSRV 1.88), single binary, no async runtime. The control thread owns the
  device; a second thread only serves the socket and hands changes to it over a channel.
- `hidapi` for the HID interface (64-byte reports), `nusb` only for LCD image uploads (bulk),
  IOKit FFI for SMC reads, `fontdue` + embedded Inter subset for the dashboard.
- launchd LaunchDaemon (root). Control socket `/var/run/kraken-mac.sock`, JSON lines, protocol
  version in `ipc::PROTOCOL` (bump it on incompatible changes, and `supportedProtocol` in the app).
- Menu bar app: SwiftUI, SwiftPM (`app/Package.swift`, Swift 5 mode, macOS 13+), bundled and
  ad-hoc signed by `app/build.sh`.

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
./app/build.sh           # menu bar app; --install copies it to /Applications
```

Smoke-test a daemon build next to the installed service (no root, no LCD):
`KRAKEN_MAC_SOCKET=<scratch>/k.sock cargo run -- run --config <scratch>/test.toml` with
`[lcd] mode = "off"`; stop it by PID with SIGTERM.

## Releasing

1. Move `[Unreleased]` in `CHANGELOG.md` to the new version with the date; update the links.
2. Bump `version` in `Cargo.toml` (the app takes its version from it).
3. Commit, tag `vX.Y.Z`, push with tags, and create the GitHub release from the changelog section.
