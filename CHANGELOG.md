# Changelog

All notable changes to `gbakit` are documented in this file.

## [0.2.6] - 2026-12-09

### Added
- **WebAssembly Bindings (`crates/gbakit-wasm`) & 6-Tab Offline GBA Browser Workbench (`web/`):**
  - Added `crates/gbakit-wasm` exposing **24** WebAssembly bindings (`1.73 MiB` gzipped) for ROM inspection, expansion, Classic NES unlocking, semantic asset-map scanning/enrichment, `gba.data.schema` editing, save verification/decoding/patching, IPS/BPS diffing, and audio rendering.
  - Added the 6-tab offline GBA Browser Workbench (`web/`): ROM Inspector / Expander / Classic NES Unlock, Semantic Asset Browser with Composite Tilemap + Hex/ASCII + `gba.data.schema` editor + 1-click IPS/BPS diff, **1,451**-definition Save Editor, Data Tables CSV editor, IndexedDB Mod Studio, and lazy Audio/BGM Player with mute/solo controls.
- **Multi-Persona Adversarial Playwright E2E Suite & CI Job:**
  - Added `web/e2e/run-all.mjs` covering 4 adversarial persona suites (plus optional retail fixture support) with `0/0/0/0` console/page/network/assertion errors, wired into the `workbench-e2e` GitHub Actions CI job.
- **First-Class `gba.data.schema` End-to-End Support (`79` Registered Formats):**
  - Wired `gba.data.schema` across `asset_map.rs`, `gbakit map verify` (4-step verification gate including bit-exact no-op patch verification), `gbakit assets extract|replace`, and `gbakit-wasm`, bringing registered format coverage to **79** formats.
- **Release Integrity & Smoke Gates:**
  - Added `tools/release-smoke.py` (**14/14** end-to-end CLI smoke checks), `tools/check-release.py` (version/pin, license, privacy, and artifact verification), and dual `LICENSE-MIT` / `LICENSE-APACHE` license files.

### Changed
- **FormatKit `=0.2.2` Exact Pinning:**
  - Pinned all `formatkit-*` workspace dependencies to exact `=0.2.2` releases from crates.io.

### Fixed
- **Save Safety & Adversarial Hardening:**
  - Added adversarial save safety test suites (`repair_safety`, `recognition_precedence`, `review_engine`), blank `0x00`/`0xFF` anti-fabrication guards, and transactional `fix_checksums_safe` repair paths.
  - Added CLI directory-output refusal guards preventing accidental overwrites when an output path points to an existing directory.

## [0.2.5] - 2026-12-07

### Added
- **100% Battery-Backed Save Corpus Coverage (`850 -> 1,451` embedded definitions, `+601` new):**
  - Expanded `gba-saves` by `+601` new battery-backed save definitions, reaching **1,451** embedded definitions (**100.0%** of the active battery-backed canonical GBA library).
  - Promoted **141** Tier-2 checksum upgrades and applied **75** live `libmgba` fuzz-verified save-definition fixes across the corpus.
- **FormatKit `0.2.1` & `formatkit-schema` (`formatkit.schema/1`) Bridge:**
  - Upgraded all workspace crates to `formatkit-* 0.2.1` and wired `formatkit-schema` into `gba-save` (`GbaDigestProvider`, `GbaSchemaHooks`, `SaveDefinition::to_schema_doc`, `verify_save_via_schema`, `decode_save_via_schema`, `patch_save_via_schema`) with **1,451 / 1,451** bit-for-bit corpus parity verified in CI (including `CopyGroup` mirror-slot synchronization).
  - Added CLI subcommands `gbakit save export-schema <game_code> [-o <out.schema.json>]` and `gbakit schema decode|verify|patch` (with RFC-4180 CSV round-trip export/patching and schema-aware value coercion).
- **Phase 3 ROM Table Scanners & Exporters (`pointer_table`, `data_table`, `gbakit table`):**
  - Added `gba_rom::pointer_table` (Wait State 0 `0x08xxxxxx` pointer-table scanner with `formatkit.schema/1` `LookupTable` exporter) and `gba_rom::data_table` (entropy-drop fixed-stride record-table scanner with automatic `u8`/`u16`/`u32`/`rom_pointer` column inference and `RecordTable` schema exporter).
  - Added `gbakit table scan` and `gbakit table export-schema` CLI subcommands.

### Changed
- **API Rename in `gba-rom`:** Renamed the low-level pointer-table scanner struct `gba_rom::PointerTable` to `gba_rom::RawPointerTable` so `gba_rom::pointer_table::PointerTable` owns the high-level schema-exporting pointer-table descriptor cleanly.

### Fixed
- **Save Transform & Schema Hardening:**
  - Fixed `XorKeyMask` non-invertibility validation in both `gba-save` and `GbaSchemaHooks` to reject left-side partial overlaps (`key_offset < range_end && key_end > range_start` when `skip_key = false`).
  - Skipped emitting edits for empty CSV cells targeting conditional or non-string `SparseFields` entries in `gbakit schema patch --csv` so inactive `Value::Null` conditional fields round-trip cleanly.
  - Guarded `gbakit save export-schema <code> -o` against missing output path arguments.
- **Record Table Scanner:**
  - Capped per-window minimum length checks in `scan_record_tables` / `detect_window_stride` at `opts.min_bytes.min(SCAN_WINDOW_BYTES)` while preserving full `opts.min_bytes` enforcement on merged regions so multi-KiB tables are found when `min_bytes > 512`.
- **Save Corpus Metadata & Live-Fuzz Verification:**
  - Verified and documented live-fuzz edge cases for `B8ME` (full 1,800-frame boot confirms both `0x0000`/`0x1000` `0xCB0`-byte mirrors pass `sum16_le` + `sum16_le_inv`), `BPJE` (upstream boot bug writes stale `0x0202` CRC of erased `0xFF` bytes before initializing defaults), and `AN7J` (confirmed genuine `eeprom8k` via `IdentifyEeprom(0x40)`).
  - Stripped trailing whitespace from `bitj.json` (`"ONMYOU ZERO"`) and `bkrj.json` (`"CHAILIEN NO"`).

## [0.2.4] - 2026-12-05

### Added
- **Classic NES / Famicom Mini (`F***`) Unlock & IPS Patch Generator (`gbakit patch classic-nes-unlock`):**
  - Added clean-room raw Yaz0-style LZSS codec (`gba_compress::yaz0`) and generic Stage 2 anti-piracy unlocker (`gbakit::patches::classic_nes`) unlocking all 4 checks (ROM-mirror joypad strobe, writable SRAM probe, EEPROM write-verify, ARM7TDMI SMC prefetch) with `--mirror-only` and `--ips` auto-detection, in-place recompression, and `0x080000F4` / `entry + 0x28` boot-trampoline fallback preserving `[0x0800011C]`.
- **FormatKit `0.1.20` Adoption:**
  - Upgraded all workspace crates to `formatkit-* 0.1.20` and adopted shared checksum, bit-reader, free-space, and ACT palette primitives.
- **Wave-5 & Wave-6 Dark-Matter Blitz (`33.24% -> 50.3%+` honest corpus coverage, `+2.3+ GiB` newly mapped, 66 registered formats):**
  - **Studio Archives, Graphics & Level Containers:** `studio.a2m-archive`, `studio.nfp-vfs`, `studio.flight-plan-archive`, `studio.konami-card-art6`, `studio.vv-tiles`, `studio.climax-agb`, `studio.rocket-2n`, `studio.orbital-tile-cache`, `studio.sabarasa-vfs`, `studio.bandai-mmm`, and `studio.vv-iso-level` (all with symmetric parsing, scanning, and byte-identical repacking).
  - **Video, Image & Audio Stream Formats:** `video.fvgb`, `video.svq1-gba`, `gfx.embedded-gif`, and `audio.stream53`.
  - **New Codecs & Linear BIOS Scanners:** `A2M-LZSS`, `Natsume Le`, `EZ00` (Huffman+LZ77), and `NSP8` (modes `0`/`1`/`4`), plus linear ROM scanners for BIOS LZ77 (`0x10`), BIOS Huffman (`0x24`/`0x28`), and BIOS RLE (`0x30`), Sting `LZ16` 2-byte harvest, and `rom.multicart` base-offset dispatch.
  - **Noisy Padding Classifiers:** Deterministic LCG PRNG (`0x41C64E6D`/`0x6073`) and alternating 4 KiB noisy trailing-padding classifiers in `asset_map`.

### Fixed
- **Audio Offset Fixes & False-Positive Hardening:** Corrected M4A `WaveData` sizing, GAX 3.x guard gaps, and Konami/Krawall/MusyX audio sample offsets; added chain/bank scanners and tightened false-positive checks across `gba-sound` and `asset_map`.
- **Pre-Release Audit & Security Hardening:**
  - Fixed `ez00` `hash2` to compute 32-bit Knuth hash shifts (`u32`) for full 12-bit bucket spread on 64-bit targets.
  - Added pre-allocation `frame_count <= (audio_off - HEADER_LEN) / 4` validation and `.min(1024)` initial capacity cap in `parse_fvgb`.
  - Bounded failed backward probe scans (`MAX_FAILED_BACKWARD_PROBES = 64`) in `scan_a2m_archive` and `scan_rocket_2n` to prevent quadratic worst-case scans on adversarial inputs.
  - Flagged RLE-compressed 8-byte KCEJ sample entries (`is_rle: true`, empty `pcm_data` with preserved ROM span) so WAV/SF2 export skips raw compressed bytes while asset maps retain exact byte accounting.
  - Replaced unchecked `u32 as usize` additions with `checked_add`, clamped `decode_a2m_lzss` and `nsp8` output budgets, validated `ClimaxBillboard::decode_pixels` dimensions and column table length, validated `gba-text` glyph pixel counts before allocation, and pruned zero-sized trailing padding regions from `free_space`.

## [0.2.3] - 2026-12-05

### Added
- **21st Shipped GBA Audio Engine (`torus-gba-audio v0.1.0`):**
  - Integrated Torus Games Stereo DirectSound audio engine (`20` retail ROMs, `+21.05 MiB` mapped, `0%` FP), bringing total synth-capable corpus coverage to **`93.54%`** across **21** shipped GBA audio engines.
  - Added cumulative PCM/SF2 allocation hardening caps across audio export and SoundFont compilation paths.
- **Saves Ecosystem Waves 2–6 (`521 -> 839 / 850` rich semantic save definitions):**
  - Expanded rich semantic save coverage to **`839 / 850`** (`98.7%` of catalog / **`99.2%`** of battery-backed retail saves).
  - Added reversible raw <-> logical save transforms (`SaveTransform::XorKeyMask` and `SaveTransform::DynamicRotate`) for encrypted SRAM layouts, with validation rejecting non-invertible key/shift overlaps.
  - Extended `ChecksumSpec` with `exclude_ranges`, `extra_ranges`, and `xor_key` support, plus **28** clean-room `ChecksumAlgorithm` variants added across Waves 3–6.
- **Corpus-Wide `asset-maps-v5`:**
  - Verified **`1,706 / 1,706`** `gbakit map verify` PASS (`+155.57 MiB` mapped), reaching **`63.46%`** tile `relations.palette` coverage and **`100%`** tile `width` coverage.

### Fixed
- Corrected **22** retail save media-mismatch definitions across the embedded registry.
- Fixed `cmd_save_trim` padding-trimming edge cases and `cmd_save_info` truncation pre-checks for `extra_ranges`.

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
