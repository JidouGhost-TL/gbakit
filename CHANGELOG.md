# Changelog

All notable changes to `gbakit` are documented in this file.

## [0.2.2] - 2026-12-03

### Added
- **Wave-4 Studio Engines & Codecs (4 formats, 3 codecs, `134.84 MiB` newly mapped, 0% FP):**
  - `studio.griptonite-gfx` — Griptonite 4-mode graphics wrapper & Mode-3 Elias-gamma LZ77+dictionary-RLE banks (23 ROMs / `102.61 MiB`).
  - `studio.chunsoft-siro-at4p` — Chunsoft `pksdir0` named ROM archives, `SIRO`/`SIR0` relocatable containers, and `AT4P` (`AT4PX`/`AT4PN`) LZ77+nibble-pattern streams (`29.87 MiB`).
  - `studio.sting-lz16` — Sting 16-bit split-stream `LZ16` compressed asset streams indexed by verified ROM pointer tables.
  - `studio.konami-kce-cardbank` — Konami KCE named virtual-filesystem (VFS) archives with fixed-stride ASCII directories.
  - Wired `rle-excl` (`RLE!`) and `sgga` (`SGGA`) into `gbakit map` asset-map discovery.
- **Non-Destructive Asset-Map Enrichment (`enrich_asset_map`):**
  - Enriches `formatkit.asset-map.v1` entries with `relations.palette` links and tile-grid `width` metadata without mutating existing extents or fields (aligned with `gametl` `69b65be`).
- **Saves Ecosystem (`484 -> 521 / 850`, `61.3%` rich semantic schemas):**
  - Added `Crc16NesGbaV1` checksum algorithm completing **34 / 34** Classic NES / Famicom Mini `EEPROM_V124` definitions (`FSOJ`/`FZLJ`).
  - Promoted 35 live-verified rich save definitions across retail GBA titles.
  - Added empirically mined `[0, 42]` `progress_highwater` boundary guardrail for `ad3e`.
- **Level 1 & Level 2 Repack/Rebuild Suite (`replace_extent_in_rom`):**
  - Added `replace_extent_in_rom` for in-place and relocated ROM extent replacement with pointer table repair.
  - Added 22-studio-family CI repack/rebuild test suite covering Wave-1..4 studio formats, verified across 23/23 retail Level 1 & Level 2 repack scenarios and 6/6 `libmgba` cold-boot proofs.

### Fixed
- Resolved `v0.2.2` audit findings across studio codecs, format parsers, and extent relocation edge cases.

## [0.2.1] - 2026-11-28

- 20 shipped GBA audio engines (`92.44%` synth-capable coverage) backed by 22 standalone clean-room crates.
- `484 / 850` (`56.9%`) rich semantic save definitions (including 32 Classic NES / Famicom Mini defs).
- FormatKit `0.1.19` and Wave-3 studio formats (`18` symmetric studio modules).
