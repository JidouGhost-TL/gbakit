# `gba-saves`

Embedded registry of 1,451 declarative Game Boy Advance battery-save definitions (raw-DEFLATE compressed at build time for slim native and WebAssembly binaries).

## Key APIs

- Lookup and iteration over embedded `gbakit_save::SaveDefinition` records by game code or definition ID
- Loose `.sav` probing across all 1,451 definitions via `gbakit-save`
- Full `formatkit-schema` parity and idempotency verified across the entire embedded catalog

## Safety & Dependencies

- `#![forbid(unsafe_code)]`
- Built on pinned `formatkit-core`, `formatkit-codec`, `formatkit-schema`, and `gbakit-save`.

See the [root README](../../README.md) and [Save Definitions Reference](../../docs/reference/save-definitions.md).
