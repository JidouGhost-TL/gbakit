# `gbakit-cli`

Command-line interface (`gbakit`) exposing ROM inspection, declarative asset maps, battery-save editing/repair, graphics/audio/text ripping and write-back, atomic batch builds, e-Reader DotCode, Mobiclip video, and IPS/UPS/BPS patching.

## Usage

```sh
cargo build --release -p gbakit-cli
./target/release/gbakit --version --json
./target/release/gbakit capabilities --json
```

All commands support deterministic `--json` output on `stdout` and structured JSON error envelopes on `stderr`.

## Safety & Dependencies

- `#![forbid(unsafe_code)]`
- Built on `gbakit`, pinned `formatkit-core`, `formatkit-audio`, `formatkit-patch`, `formatkit-schema`, and `gba-ereader`.

See the [root README](../../README.md) and [CLI Reference](../../docs/reference/cli-reference.md).
