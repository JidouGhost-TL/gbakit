# `gba-patches`

Game Boy Advance patching and cheat registry: unified IPS, UPS, and BPS creation/application, 90 live-verified debug-menu `.ips` micro-patches, 193 retail button-combo cheats, and the Classic NES / Famicom Mini Stage 2 unlocker.

## Key APIs

- `detect_format`, `PatchFormat`, `BpsPatch`, `MAX_PATCH_OUTPUT_BYTES`
- Embedded debug-menu micro-patch registry and applicator
- Retail button-combo cheat lookup and Classic NES / Famicom Mini unlocker

## Safety & Dependencies

- `#![forbid(unsafe_code)]`
- Built on pinned `formatkit-core`, `formatkit-patch`, `gba-compress`, and `gba-rom`.

See the [root README](../../README.md) and [CLI Reference](../../docs/reference/cli-reference.md).
