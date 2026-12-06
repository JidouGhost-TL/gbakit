# Changelog

All notable changes to `gbakit` are documented in this file.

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
