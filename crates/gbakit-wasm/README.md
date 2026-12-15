# `gbakit-wasm`

Slim `wasm-bindgen` WebAssembly bindings powering the 100% local Offline GBA Browser Workbench (`web/`), providing ROM inspection, asset browsing, 21-engine audio playback, `.sav` editing/repair, `gba.data.schema` table editing, and IPS/BPS patching in the browser.

## Build

```sh
wasm-pack build --target web --release crates/gbakit-wasm
```

## Safety & Dependencies

- `#![forbid(unsafe_code)]`
- Built on `gbakit`, `gba-*` workspace crates, and pinned `formatkit-patch` and `formatkit-schema`.

See the [root README](../../README.md) and [Release & Verification Pipeline](../../docs/reference/release.md).
