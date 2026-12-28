# Changelog

All notable changes to `gbakit` are documented in this file.

## [0.3.2] - 2026-12-28

### Fixed
- **`gbakit-cli` & `gbakit-wasm` crates.io packaging:** Fixed `crates/gbakit-cli/build.rs` to parse `formatkit-core` from `CARGO_MANIFEST_DIR/Cargo.toml` before falling back to `../../Cargo.toml` and `"0.2.5"`; enforced `#![forbid(unsafe_code)]` in `crates/gbakit-wasm/build.rs` and added a `305`-format fallback when `../../capabilities.json` is absent inside a crates.io tarball.
- **Release & Site Audit Hardening:** Extended `tools/check-release.py` to validate `gbakit-*` internal pins (including `gbakit-save`) and byte-identical parity between `schemas/data/*.schema.json` and `crates/gbakit-wasm/schemas/data/*.schema.json`; updated `site/scripts/audit-site.mjs` to match both double- and single-quoted `href`/`src` attributes; enabled `main` branch triggers in `ci.yml`; removed `|| true` on `gh-pages` fetch and audited full `_pages_stage` in `deploy-pages.yml`.
- **Browser Workbench & Documentation:** Added `?slug=` query-parameter banner support in the Browser Workbench (`web/src/main.ts`), fixed broken `crates/gbakit-saves/` doc references to `crates/gba-saves/`, updated AI agent skills (`gbakit-translate.md`, `gbakit-explore.md`, `site/static/guides/agents/index.html`), and synchronized stale format counts and `#![forbid(unsafe_code)]` crate README notes.

## [0.3.1] - 2026-12-20

### Changed
- Renamed workspace crate `gba-save` to `gbakit-save` to resolve a crates.io package name collision and enable publishing all 11 workspace crates in 6-tier topological order.
- Updated `gbakit` facade (`pub use gbakit_save as save;`), `gba-saves`, `gbakit-wasm`, and release workflows accordingly.

## [0.3.0] - 2026-12-19

### Added
- **305 Registered Formats & 85 CLI Codecs (`95.003%` Strictly-Honest Corpus Coverage):**
  - Expanded format coverage to `305` registered formats (`0` capabilities drift) and `85` `gbakit compress` CLI codecs (`83/83` encodable codecs + 3 legacy codecs wired into `encode_compressed_slice` with round-trip verification and `AssetFraming` preservation).
  - Added Wave 8–12+ structured CLI extraction (`export_assets_with_map`) for 8 studio containers (`ns-pack`, `will-sprite-pack`, `strided-dir-archive`, `vv-headered-bank`, `chunsoft-siro-at4p`, `dimps-bg`, `fluid-tilemap-bank`, `capcom-rmf-bank`) and 20 `audio.*-sample` PCM8 WAV formats, plus matching `gbakit-wasm` Browser Workbench previews.
  - Added `studio.strided-dir-archive` per-entry gap slicing with strict fail-closed parent-ROM validation and ARM non-LR leaf-function code guards.
- **Translation-Grade CLI Primitives & Hardened CLI Contract:**
  - Added `gbakit checksum`, `gbakit assets replace-batch --spec` (with `expected`-byte-guarded `code_mods`, collision tracking for relocated pointer sites & shrunk tails, and compressed schema/string round-trips), `gbakit assets tile-usage` + `--allocate`, and `gbakit ppu split` (CLI + WASM).
  - Enforced canonical exit codes `{0, 1, 2}`, structured JSON `stderr` error envelope when `--json` is set, `--strict` flags on `save fix`/`sound`/`assets`, and `--force` overwrite guards.
- **Fail-Closed `gbakit map verify`:**
  - Replaced wildcard verification passthrough with fail-closed validation across all 305 formats, exact `consumed_end() == slice.len()` extent checks, and parent-ROM GBA bus bounds verification.
- **Documentation, AI Agent Skills & 4-Stage Zero-Trust CI:**
  - Completed full Diataxis `docs/` suite, 3 JSON Schemas, 11 crate READMEs, per-crate `LICENSE-MIT`/`LICENSE-APACHE`/`NOTICE`, and crates.io metadata (`publish = true`, `repository`, `homepage`, `readme`).
  - Added 4 pure-tool-reference AI Agent Skills (`site/static/skills/gbakit-{explore,translate,saves,codemod}.md`), `scripts/build_public_api.py`, `site/scripts/audit-site.mjs`, and 4-stage zero-trust release/consumer workflows.

### Changed
- **FormatKit `=0.2.5` Alignment:**
  - Upgraded all 9 `formatkit-*` workspace dependencies (including `formatkit-asset-map`) to exact `=0.2.5` pins and adopted shared `flag_lzss`, bitstreams, `append_match`, ARC CRC-16, charmap, RNC2, BPS splice, string-bank, and palette swatch primitives.
- **Saves Ecosystem Polish:**
  - Deduplicated all 14 exact `(offset, size)` duplicate fields across `1,451` embedded save definitions (`17,866` fields, `0` exact duplicates, `0` OOB, `0` editable magic/checksum overlaps) and fixed save-schema conditions.

### Fixed
- Hardened 8 edge-case compression encoders (`visual-impact-lz87`, `hudson-80`, `takara-dpcm`, `crawfish-lznp`, `culture-brain-lz`, `eighting-lz`, `konami-kce-lz`, `ns-lz`), unified compressed schema handling across single-entry and batch CLI paths, preserved Digital Eclipse unsigned PCM8 signedness (`pcm8-u8`), eliminated unchecked multicart extent arithmetic and `VvHeaderedBank::to_bytes()` panic paths, and enforced `#![forbid(unsafe_code)]` across all 11 workspace crates.

## [0.2.9] - 2026-12-13

### Changed
- **FormatKit `=0.2.3` Alignment:**
  - Upgraded all 8 `formatkit-*` workspace dependencies to exact `=0.2.3` pins and removed the direct `miniz_oxide` workspace dependency.
- **Tier-1 Codec & Core/Pixel Deduplication:**
  - Delegated `deflate_streams.rs` and `mistic_burp.rs` to `formatkit-codec::{gzip, inflate, deflate}` + `formatkit-core::checksum`, `gba-compress/src/bpe.rs` to `formatkit-codec::bpe`, `visual_impact.rs` to `formatkit-codec::okumura`, `mto_lzpack.rs` to `formatkit-codec::tagged_lz77`, and `eurocom_edl.rs` / `rfx_rar20.rs` / `pucrunch.rs` to `formatkit-core` bit cursors + `formatkit-codec::{huffman, sliding_window}`.
  - Delegated `climax_gfx`, `dimps_stage`, `capcom_mmbn`, and `griptonite_raw_bg` to `formatkit-pixel`, and `ptr_text.rs` to `formatkit-core::text`.
  - Replaced unchecked slice indexing in `mobius`, `brownie_bank`, and `torus_southpaw` with `formatkit-core` checked readers and enforced `#![forbid(unsafe_code)]` across 6 workspace crates.
- **Declarative `formatkit-layout` Migration (Split Reader/Writer Verified):**
  - Migrated 8 Wave 9–12 containers (`brownie_bank`, `magicpockets_vfs`, `torus_dpak`, `independent_arts`, `halfbrick_hbpak`, `fullfat_audio`, `ubisoft_soundbank`, `vanguard_pack`) onto `FixedRecordTableSpec`, `CountedOffsetArraySpec`, `ChunkStreamSpec`, and `PackPolicy`.
- **Thin-WASM Deduplication:**
  - Reduced `crates/gbakit-wasm/src/lib.rs` by `-48.6%` (`5,553 → 2,856` lines) via shared `gbakit::preview`, `gbakit::schema_csv`, and `gba_sound::encode_wav_pcm16_mono` (`formatkit-audio`); added `FORMATKIT-CHEATSHEET.md` and clarified `capabilities.rs` tier semantics.

### Added
- **`formatkit.asset-map.v1` Schema Contract & Complete Export Codecs:**
  - Added `MappingKind::Schema`, `AssetMapping::schema_ref`, `#[serde(deny_unknown_fields)]`, and `shared.schemas` resolution across CLI and Browser Workbench TypeScript.
  - Wired all 26 `compress.*` format IDs into `decode_compressed_slice` and `preview::parse_asset_format`.

### Fixed
- **Save Schema Safety:**
  - Removed stale header-overlapping legacy fields in `amte.json` and `bmxe.json`, emitted `editable: false` in `to_schema_doc()` for all magic/checksum-overlapping fields, and added a 1,451-definition CI invariant test.

## [0.2.8] - 2026-12-12

### Added
- **Wave-12 (+12 New Clean-Room Formats & `konami-kceo-f0` Multicart Fix -> `132` Registered Formats):**
  - Added `studio.visual-impact-vfs-v1` (+82.12 MiB across 29 ROMs), `audio.ubisoft-milan-soundbank` (+18.15 MiB across 7 ROMs), `studio.mto-lzpack` (+16.93 MiB across 8 ROMs), `compress.rfx-rar20` (+10.19 MiB across 7 ROMs), `studio.climax-gfx-bundle` (+8.30 MiB across 3 ROMs), `studio.broccoli-mcm-pipeline` (+5.18 MiB), `text.crave-bible-huff` (+2.35 MiB on `BIWE`), `compress.eurocom-edl` (+1.65 MiB across 4 ROMs), `studio.broccoli-mmm`, `studio.broccoli-dsc`, `studio.broccoli-dms`, and `studio.chunsoft-at3p-standalone`, plus the `studio.konami-kceo-f0` multicart fix (+4.41 MiB on `BFBP`).
- **Corpus Cartography Milestone (`rom-cartography-v16`):**
  - Reached **`58.348%`** honest accounted coverage (`+0.995 pp` / `+136.44 MiB` vs `v15`; `+25.11 pp` since `v6`), **`43.100%`** `asset_typed`, and broke `dark_matter` below 40% to **`39.454%`** (`5.283 GiB`), with **`0`** `asset_opaque`, **`1,706 / 1,706`** `gbakit map verify` PASS, **`0/0/0`** `map-sanity-v15`, and **`0 / 1,706`** SVG firewall violations.
- **Browser Workbench v2.1 (`crates/gbakit-wasm` + `web/`):**
  - Added Wave-10/11 WASM previews: `audio.fullfat-sample-bank` OKI ADPCM WAV playback, inline normalized `gfx.jpeg-jfif`, archive trees for `studio.halfbrick-hbpak`, `studio.torus-dpak`, `studio.visual-impact-vfs`, and `studio.independent-arts-daup`, plus canvas inspectors for `studio.capcom-mmbn-sprite`, `studio.digitaleclipse-sprite-bank`, `studio.dimps-bg`, and `studio.dimps-stage-map`.
  - Bundled **25** retail-verified flagship `gba.data.schema` packs for 1-click quick-load in Tab 4 (`BPEE`, `BPRE`, `BPGE`, `AXVE`, `AXPE`, `AE7E`, `BE8E`, `AGSE`, `AGFE`, `AFXE`).

## [0.2.7] - 2026-12-12

### Added
- **41 New Clean-Room Formats (`79 -> 120` Registered Formats) across Waves 8–11 & Fronts 2–5:**
  - **Wave-8 & Fronts 2–3:** Recursive multicart sub-ROM cartography fixes plus 12 studio, compression, and audio formats (`vv-sprite-bank`, `konami-kce-lz2bit`, `griptonite-raw-bg`, `konami-kceo-f0`, `pucrunch`, `marvelous-bpe-data`, `gax-fx-sample`, `krawall-voice`, `jupiter-aob`, `engine-sw-sfx`, `namco-kw-bpe`, and `namco-pf-bpe`).
  - **Wave-9 & Fronts 4–5:** Generic structural & text formats (`rom.pointer-table`, `text.ascii-table`, `text.sjis-table`), `studio.magicpockets-vfs`, `studio.griptonite-sprite-lzrle`, Mobius Entertainment (`lz-tileset`, `ccsf`, `gsm-voice`, `sfx-pcm`), `studio.torus-southpaw-tex-bank`, and `studio.brownie-offset-bank`.
  - **Wave-10:** `studio.torus-dpak`, `studio.digitaleclipse-sprite-bank`, `studio.digitaleclipse-level-table`, `gfx.jpeg-jfif`, `studio.kcej-sprite-bundle`, `studio.kcej-bg-bundle`, `studio.vanguard-sprite-pack`, `compress.alphadream-lz`, `studio.independent-arts-daup`, `studio.visual-impact-vfs`, and `compress.visual-impact-lz87`.
  - **Wave-11:** `studio.halfbrick-hbpak`, `audio.fullfat-sample-bank`, `compress.gzip`, `compress.zlib`, `studio.capcom-mmbn-sprite`, `studio.dimps-stage-map`, and `studio.dimps-bg`.
- **Corpus Cartography Milestone (`rom-cartography-v15`):**
  - Reached **`57.353%`** honest accounted coverage (`+5.08 pp` / `+696.37 MiB` vs `v0.2.6`), **`42.088%`** pure `asset_typed`, **`40.395%`** `dark_matter`, **`0`** `asset_opaque`, **`1,706 / 1,706`** `gbakit map verify` PASS, **`0/0/0`** `map-sanity`, and **`0 / 1,706`** SVG firewall violations.
- **Browser Workbench v2 (`crates/gbakit-wasm` + `web/`):**
  - Dynamic format count (`120` registered formats), inline WebAudio WAV preview & download, and Wave-8/9 Studio Archive / Pointer Table / ASCII & Shift-JIS Text / Canvas Inspector.
  - Verified with **4/4** adversarial Playwright E2E suites (`0/0/0/0` console/page/network/assertion errors).
- **12 Retail-Verified Flagship `gba.data.schema` Packs (`schemas/data/`):**
  - Added retail-verified data schema packs for *Pokémon Emerald*, *Pokémon FireRed*, *Fire Emblem*, *Golden Sun*, and *Final Fantasy Tactics Advance*, verified with bit-exact no-op patch + field mutation round-trips and a dedicated CI test suite.
- **13 Enriched Flagship Save Definitions (`+133` Ghidra-Verified Internal Fields):**
  - Enriched `bpee`, `bpge`, `axve`, `axpe`, `agse`, `amte`, `bmxe`, `a2ce`, `b3se`, `b4ze`, `amze`, `bm5e`, and `bzpe` while maintaining **`1,451 / 1,451`** `formatkit-schema 0.2.2` bit-for-bit corpus parity.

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
