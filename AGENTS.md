# `gbakit` Agent Instructions

Read [CONTRIBUTING.md](CONTRIBUTING.md) before editing. Follow these hard invariants on every change:

## Hard Invariants

1. **Zero unsafe code:** Never introduce `unsafe` blocks or weaken `#![forbid(unsafe_code)]` / `#![deny(unsafe_code)]`.
2. **Clean-room only:** Never copy third-party emulator, SDK, or ROM-hack code. Ground hardware behavior in [docs/reference/hardware.md](docs/reference/hardware.md) and synthetic tests.
3. **FormatKit reuse & exact pins:** Reuse pinned `formatkit-*` (`=0.2.3`) readers, checksums, codecs, patchers, and `formatkit-schema` instead of creating parallel implementations. Never add `path` or `git` overrides for `formatkit-*` in `Cargo.toml`.
4. **Zero capabilities drift:** Keep `capabilities.json`, `CAPABILITIES.md`, and the Rust format registry in exact sync. Never edit `CAPABILITIES.md` manually without regenerating/verifying the `capabilities_schema_and_zero_drift` test.
5. **Zero private data in git:** Never commit ROMs (`.gba`, `.agb`), saves (`.sav`, `.srm`, `.sgm`), private host paths, workstation usernames, or credentials.
6. **Panic-free parsing:** Bounds-check all untrusted slices and integer arithmetic before indexing or allocating; malformed inputs must return `Err(...)`.
7. **No unsolicited remote actions:** Never `git push`, create tags, or publish crates unless explicitly requested.

## Required Verification Gates

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
python3 tools/check-release.py --json
```

When modifying CLI commands or release artifacts, also build and run:

```sh
cargo build --release --bin gbakit
python3 tools/release-smoke.py --bin target/release/gbakit --json
```
