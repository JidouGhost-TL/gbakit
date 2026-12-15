# `gbakit`

Top-level Rust facade crate for the Game Boy Advance format toolkit, unifying all `gba-*` domain crates with declarative `formatkit.asset-map.v1` cartography, `gba.data.schema` table editing, and atomic `replace-batch` builds.

## Key APIs

- Re-exports `rom`, `compress`, `gfx`, `sound`, `text`, `save`, `saves`, and `patches` domain crates
- `asset_map::{AssetMap, AssetEntry, AssetMapping, generate_asset_map, verify_asset_map, export_assets_with_map}`
- `replace_batch::{BatchSpec, CodeModSpec, BatchReplaceOptions, replace_batch_with_code_mods, tile_usage, unrender_tilemap_png}`
- `schema_data::{decode_schema_json, patch_schema_json, verify_schema_data}`

## Safety & Dependencies

- `#![forbid(unsafe_code)]`
- Built on pinned `formatkit-core`, `formatkit-layout`, `formatkit-patch`, `formatkit-pixel`, `formatkit-schema`, all `gba-*` workspace crates, `gba-ereader`, and `mobiclip`.

See the [root README](../../README.md), [Asset Maps Reference](../../docs/reference/asset-maps.md), and [CAPABILITIES.md](../../CAPABILITIES.md).
