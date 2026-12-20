# Contributing to `gbakit`

This guide covers development setup, FormatKit architectural boundaries, clean-room and safety invariants, workspace crate ownership, and the pull-request verification checklist.

## Development Setup

- **Rust toolchain:** `1.94.1+`, edition `2021`, resolver `2` (with `clippy` and `rustfmt`).
- **License:** Dual-licensed under `MIT OR Apache-2.0` ([LICENSE-MIT](LICENSE-MIT), [LICENSE-APACHE](LICENSE-APACHE)).
- **Standalone verification (zero emulator dependency):**

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
python3 tools/check-release.py --json
```

For release CLI smoke testing (100% synthetic clean-room fixtures):

```sh
cargo build --release --bin gbakit
python3 tools/release-smoke.py --bin target/release/gbakit --json
```

For Browser Workbench WASM + Playwright E2E testing, see [Release & Verification Pipeline](docs/reference/release.md).

## FormatKit Architectural Boundaries

`gbakit` builds on pinned `formatkit-*` crates (`=0.2.5`, resolved from `crates.io` via `Cargo.lock`; see [FORMATKIT-CHEATSHEET.md](FORMATKIT-CHEATSHEET.md)):

- **`gbakit` owns** GBA-specific format grammars, hardware rules, studio codecs/archives, save definitions, asset-map scanners, and CLI/WASM presentation.
- **`formatkit-*` owns** reusable checked binary readers (`formatkit-core`), layout/edit helpers (`formatkit-layout`), pixel/palette packing (`formatkit-pixel`), codec primitives (`formatkit-codec`), image encoders (`formatkit-image`), audio helpers (`formatkit-audio`), IPS/BPS/UPS patching (`formatkit-patch`), and declarative binary schemas (`formatkit-schema`).
- Reuse `formatkit-*` readers, checksums, and patchers rather than duplicating them. Never use `path` or `git` overrides for `formatkit-*` in committed manifests (`tools/check-release.py` enforces exact `=X.Y.Z` registry pins).

## Safety, Clean-Room, and Privacy Gates

- **Zero unsafe code:** All core crates enforce `#![forbid(unsafe_code)]` (or `#![deny(unsafe_code)]`); never introduce `unsafe` blocks.
- **Zero panics on untrusted input:** Bounds-check all ROM, save, and stream offsets before slicing or allocating. Return structured `formatkit_core::Error` values instead of panicking.
- **Clean-room only:** Implement formats strictly from hardware specifications ([docs/reference/hardware.md](docs/reference/hardware.md)) and clean-room reverse engineering. Never copy code from third-party emulators, ROM hacks, or proprietary SDKs.
- **Zero private artifacts or host paths:** Never commit `.gba`, `.sav`, `.srm`, `.agb`, or `.sgm` files, personal workstation paths, usernames, or credentials. `tools/check-release.py` scans every git-tracked file for forbidden artifacts and leaked paths.
- **Zero capabilities drift:** If you add or modify a registered format, update `capabilities.json` and `CAPABILITIES.md` together and verify the workspace capability parity tests pass.

## Workspace Crates

| Crate | Responsibility | README |
| --- | --- | --- |
| `gba-rom` | 192-byte AGB headers, `0xBD` checksum, `0x08000000` bus mapping, relocation, archives, studio format scanners | [crates/gba-rom/README.md](crates/gba-rom/README.md) |
| `gba-compress` | GBA BIOS codecs (LZ77/LZ11/RLE/Huffman/BitUnPack/Diff) and studio compression codecs | [crates/gba-compress/README.md](crates/gba-compress/README.md) |
| `gba-gfx` | BGR555 palettes, 4bpp/8bpp tiles, OAM sprites, screenblock tilemaps, PPU dumps, font glyphs | [crates/gba-gfx/README.md](crates/gba-gfx/README.md) |
| `gba-sound` | Multi-engine audio scanner, MIDI/MOD/S3M/WAV/SF2 exporter, and ROM sample write-back across 21 synth crates | [crates/gba-sound/README.md](crates/gba-sound/README.md) |
| `gba-text` | `.tbl` charmaps (8 built-ins), pointer-table text scanner/replacer, IS & Camelot Huffman, 1bpp/2bpp VWF fonts | [crates/gba-text/README.md](crates/gba-text/README.md) |
| `gbakit-save` | Declarative Schema v2 save engine, 55 checksum algorithms, reversible transforms, `formatkit-schema` bridge | [crates/gbakit-save/README.md](crates/gbakit-save/README.md) |
| `gba-saves` | Build-time DEFLATE-compressed embedded registry of 1,451 battery-save definitions | [crates/gbakit-saves/README.md](crates/gbakit-saves/README.md) |
| `gba-patches` | Embedded 90 debug-menu `.ips` patches, 193 button-combo cheats, Classic NES unlocker, IPS/UPS/BPS engine | [crates/gba-patches/README.md](crates/gba-patches/README.md) |
| `gbakit` | Top-level facade crate, `formatkit.asset-map.v1` engine, atomic `replace-batch`, and `gba.data.schema` | [crates/gbakit/README.md](crates/gbakit/README.md) |
| `gbakit-cli` | `gbakit` command-line interface with deterministic `--json` output and structured error envelopes | [crates/gbakit-cli/README.md](crates/gbakit-cli/README.md) |
| `gbakit-wasm` | Slim `wasm-bindgen` WebAssembly bindings powering the Offline GBA Browser Workbench | [crates/gbakit-wasm/README.md](crates/gbakit-wasm/README.md) |

## Pull Request Checklist

- [ ] `cargo test --workspace` passes with synthetic unit tests covering any new or changed behavior.
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` passes with zero warnings.
- [ ] `python3 tools/check-release.py --json` reports `"status": "PASS"` (pins, licenses, zero forbidden artifacts, zero leaked host paths).
- [ ] `python3 tools/release-smoke.py --bin target/release/gbakit --json` passes on a release build.
- [ ] No `unsafe` code added; all untrusted inputs are bounds-checked and return errors cleanly.
- [ ] Documentation and schemas under `docs/reference/` and `docs/schemas/` are updated if CLI flags, asset-map fields, save definitions, or batch specs changed.
