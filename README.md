# gbakit

A clean-room Game Boy Advance (GBA) format toolkit in Rust. Inspect and map GBA ROMs, edit and repair battery saves across 1,451 games, rip and replace graphics/audio/text, unlock 90 hidden debug menus, and build atomic translation patches — locally in your browser, from the CLI, or as a Rust library.

## Try It Now

- **No install (Browser):** Open the **[Offline GBA Browser Workbench](https://jidoughost-tl.github.io/gbakit/workbench/)** — 100% local WebAssembly (0 bytes uploaded) for inspecting ROMs, browsing assets, playing 21-engine audio, editing/repairing `.sav` files, editing data tables, and applying IPS/BPS patches.
- **CLI install:** Download a prebuilt binary from [GitHub Releases](https://github.com/JidouGhost-TL/gbakit/releases) (when published), or build from source with Rust `1.94.1+`:
  ```sh
  cargo build --release -p gbakit-cli
  ```
- **Rust library:** Add `gbakit` from Git (`cargo add --git https://github.com/JidouGhost-TL/gbakit gbakit`; workspace crates are currently `publish = false` and built on `formatkit =0.2.3`, while the 23 standalone audio/e-Reader/Mobiclip crates below are published on `crates.io`):
  ```rust
  let rom = std::fs::read("mygame.gba")?;
  let header = gbakit::rom::AgbHeader::parse(&rom)?;
  println!("{} [{}] valid={}", header.title, header.game_code, header.is_valid());
  ```
- **Wiki & Community:** **[GBA Reference Wiki](https://jidoughost-tl.github.io/gbakit/)** · **[GitHub Wiki](https://github.com/JidouGhost-TL/gbakit/wiki)** · **[Community Discord](https://discord.gg/khwxFSVNrS)**
- **Zero-ROM Synthetic Smoke Test:** Verify any local install with zero retail ROMs:
  ```sh
  gbakit --version --json
  gbakit capabilities --json
  python3 tools/release-smoke.py --bin target/release/gbakit --json
  ```

## Quick CLI Recipes

```sh
# Inspect header, backup tags, and 0xBD checksum (use --check for CI exit-1 gating)
gbakit info mygame.gba
gbakit checksum mygame.gba --check --json

# Generate and verify a declarative ROM asset map
gbakit map generate mygame.gba -o mygame.map.json
gbakit map verify mygame.gba mygame.map.json

# Identify, decode, edit, and checksum-repair a battery save
gbakit save probe loose.sav
gbakit save decode BPEE clean.sav
gbakit save set clean.sav play_time_hours 123 -o edited.sav --format BPEE
gbakit save fix AHRE damaged.sav -o repaired.sav

# Discover & render 21-engine soundtracks, decode/encode 26 compression codecs, or rip graphics/SF2
gbakit sound list mygame.gba --json
gbakit sound render mygame.gba --track 0 -o track_000.wav --seconds 30
gbakit compress list --json
gbakit compress decode --codec bios-lz77 mygame.gba --offset 0x100000 -o raw.bin
gbakit compress encode --codec bios-lz77-vram raw.bin -o repacked.lz77
gbakit gfx rip mygame.gba -o out_gfx/
gbakit audio soundfont mygame.gba -o mygame.sf2

# Bulk-extract delimited strings (.strings.json), apply atomic translations, or unlock debug menus
gbakit assets strings base.gba base.map.json --id dialogue_bank -o dialogue.strings.json
gbakit assets replace-batch base.gba base.map.json --spec batch.json -o translated.gba --allocate --allow-relocate
gbakit patch debug-menu mygame.gba -o mygame.debug.gba --json
gbakit patch create mygame.gba translated.gba -o mod.bps --format bps --json
```

## Supported Operations and Limits

| Area | Capabilities | Limits |
| --- | --- | --- |
| **ROM Inspection & Maps** | 192-byte AGB header, `0xBD` checksum verify/`--check`/fix, SDK backup tags, power-of-2 expansion up to 32 MiB, `formatkit.asset-map.v1` generate/merge/verify/export across 149 registered formats. | `gbakit` is a format toolkit, not an emulator; runtime verification requires an emulator (such as mGBA) or real hardware. |
| **Battery Saves** | 1,451 embedded save definitions across 54+ checksum algorithms, reversible transforms (`XorKeyMask`, `DynamicRotate`, EEPROM `rev8`), geometry trimming, JSON/CSV schema export, and transactional checksum repair. | `save fix` recomputes checksums and syncs `CopyGroup` mirrors; it refuses blank `0x00`/`0xFF` or broken-magic files and cannot reconstruct overwritten gameplay bytes or prove in-game menu acceptance. |
| **Graphics & PPU** | Rip and replace 4bpp/8bpp tilesets, BGR555 palettes, screenblock tilemaps (`.tmx`/`.scr`/PNG with `--allocate`), BIOS recompression (`lz77`, `rle`, `huff4`/`huff8`), and emulator VRAM/PRAM/OAM/I/O layer splitting (`ppu split`). | Automatic relocation (`--allow-relocate`) patches literal `0x08xxxxxx` ROM pointers; dynamic base-plus-offset pointer arithmetic in ARM/Thumb code requires keeping original size or adding a `code_mod`. |
| **Text & Translation** | 8 built-in charmaps + custom `.tbl`, pointer-table scanning, bulk delimited string extraction/re-injection (`assets strings` → `.strings.json` → `assets replace` / `replace-batch`), raw/LZ77/Intelligent Systems Huffman/Camelot Huffman extract & replace, 1bpp/2bpp VWF font sheets + width tables, and atomic `assets replace-batch --spec` builds. | Assembly `code_mods` are assembled externally (e.g., `armips`/`devkitARM`) and applied safely with `expected` byte guards. |
| **Audio, Compression, Video & e-Reader** | 21 GBA sound engines (`sound list/render/render-all` PCM WAV synthesis with channel mute/solo, MIDI/MOD/S3M/WAV/SF2 export, PCM8/DPCM/IMA-ADPCM sample write-back), 26 BIOS & studio compression codecs (`compress list/decode/encode`), Mobiclip v1/v2 & SFCD video export, studio archives (`PACK`/`WAYFORWARD`/`SFCD`), and e-Reader DotCode/`vpk0` encode/decode/render. | `audio replace` targets DirectSound sample pools; full sequence re-compilation across all 21 engines is not included. Two studio codecs (`rfx-rar20`, `eurocom-edl`) are decode-only. |
| **Patches & Cheats** | Unified IPS/UPS/BPS create/apply (with `--json` and `--force`), 90 live-verified debug-menu micro-patches, 193 verified retail button-combo cheats, and Classic NES / Famicom Mini Stage 2 unlocker. | IPS has a 16 MiB (`24-bit`) address ceiling; use `--format bps` for 32 MiB ROMs and public releases. |

## Documentation

| Guide | Type | Purpose |
| --- | --- | --- |
| [Quickstart: Inspect and map your first GBA ROM](docs/getting-started/quickstart.md) | **Tutorial** | Use the zero-install Browser Workbench or build `gbakit`, inspect a ROM header and checksum, generate an asset map, and export assets. |
| [How to translate a GBA ROM](docs/guides/how-to-translate-a-rom.md) | **How-To** | Localize text, VWF fonts, tilemaps (`tile-usage`, `--allocate`), data tables, and `code_mods` atomically with `assets replace-batch --spec`. |
| [How to edit and repair GBA saves](docs/guides/how-to-edit-and-repair-saves.md) | **How-To** | Edit or repair `.sav` files in the Browser Workbench or CLI across 1,451 embedded definitions. |
| [How to inspect and patch GBA ROM assets](docs/guides/how-to-inspect-and-patch-assets.md) | **How-To** | Discover offsets, rip/replace graphics and audio, patch `gba.data.schema` tables, split PPU dumps, and build BPS/IPS patches. |
| [Architecture: How gbakit Works](docs/concepts/architecture.md) | **Explanation** | Layered crates, FormatKit contracts, ROM cartography, atomic batching, and slim WASM design tradeoffs. |
| [CLI Reference](docs/reference/cli-reference.md) | **Reference** | Complete, verified reference for all `gbakit` commands, exit codes, JSON error envelopes, flags, and `BatchSpec` JSON. |
| [Asset Maps & Batch Replacement](docs/reference/asset-maps.md) | **Reference** | Full specification of `formatkit.asset-map.v1`, extent/relocation rules, `BatchSpec`, and `gbakit map` commands. |
| [Save Definitions (`gba-save` v2)](docs/reference/save-definitions.md) | **Reference** | Specification of declarative GBA save JSON, 55 checksum algorithms, reversible transforms, and `formatkit-schema` bridge. |
| [Text Definitions & VWF Fonts](docs/reference/text-definitions.md) | **Reference** | Specification of `.tbl` charmaps, 8 built-in presets, IS/Camelot 16-bit Huffman text, and 1bpp/2bpp VWF fonts. |
| [GBA Hardware Rules Reference](docs/reference/hardware.md) | **Reference** | Clean-room GBA memory map, 192-byte AGB header & `0xBD` checksum, PPU, BIOS SWIs `0x10..0x18`, audio, and save media. |
| [JSON Schemas](docs/schemas/formatkit.asset-map.v1.schema.json) | **Schema** | Machine-validated Draft 2020-12 schemas for [asset maps](docs/schemas/formatkit.asset-map.v1.schema.json), [save definitions](docs/schemas/save-definition.schema.json), and [batch specs](docs/schemas/batch-spec.schema.json). |
| [GBA & Preservation Glossary](docs/reference/glossary.md) | **Reference** | Plain-English definitions of GBA hardware, PPU, audio, save, and FormatKit terms. |
| [Contributing](CONTRIBUTING.md) & [Release Pipeline](docs/reference/release.md) | **Contributor** | Dev setup, FormatKit boundaries, `#![forbid(unsafe_code)]`, privacy/clean-room gates, WASM + Playwright E2E, and offline bundles. |
| [CAPABILITIES.md](CAPABILITIES.md) & [FORMATKIT-CHEATSHEET.md](FORMATKIT-CHEATSHEET.md) | **Reference** | Code-generated manifest of all 149 registered formats and FormatKit workflow cheatsheet. |

### Public JSON API & AI Agent Skills

The hosted [GBA Reference Wiki](https://jidoughost-tl.github.io/gbakit/) also serves machine-readable static JSON endpoints and ready-to-load AI agent skill playbooks (100% static, zero ROM bytes):

- **ROM Catalog Index:** `https://jidoughost-tl.github.io/gbakit/data/rom-index.json`
- **Per-Title Asset Maps (gzipped `formatkit.asset-map.v1`):** `https://jidoughost-tl.github.io/gbakit/data/asset-maps/<slug>.json.gz`
- **AI Agent Skills:** `https://jidoughost-tl.github.io/gbakit/skills/gbakit-*.md`

## Verification

Workspace unit tests, schema parity checks, and Clippy lints run 100% standalone with **zero `libmgba` dependency**:

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

### Live `libmgba` Modding Write-Back Proofs (Offline QA)

Every write-back pipeline (`gbakit gfx replace`, `gbakit audio replace`, `gbakit text replace`) is verified offline by modifying retail ROMs and booting them in headless `libmgba.so.0.10`:

| Pipeline & Title | Operation | Before | After |
| --- | --- | :---: | :---: |
| **`gbakit gfx replace`** — *Pokémon FireRed* (`BPRE`) | In-place `lz77-vram` 8bpp BG0 logo (`0xEAB8C4`, `5,590/6,857 B`) | ![FireRed Before](https://jidoughost-tl.github.io/gbakit/images/modding/bpre_before.png) | ![FireRed After](https://jidoughost-tl.github.io/gbakit/images/modding/bpre_after.png) |
| **`gbakit gfx replace`** — *Advance Wars* (`AWRE`) | **Relocated** `lz77-vram` 4bpp OBJ logo (`0x1374A8 → 0x3F7B80`, 1 ptr patched) | ![Advance Wars Before](https://jidoughost-tl.github.io/gbakit/images/modding/awre_before.png) | ![Advance Wars After](https://jidoughost-tl.github.io/gbakit/images/modding/awre_after.png) |
| **`gbakit gfx replace`** — *Metroid: Zero Mission* (`BMXE`) | **Relocated** `lz77-vram` 4bpp OBJ icons (`0x45C0F4 → 0x760D38`, 2 ptrs patched) | ![Metroid ZM Before](https://jidoughost-tl.github.io/gbakit/images/modding/bmxe_before.png) | ![Metroid ZM After](https://jidoughost-tl.github.io/gbakit/images/modding/bmxe_after.png) |
| **`gbakit text replace`** — *Pokémon FireRed* (`BPRE`) | **Relocated** `pokemon-gen3-en` VWF string (`0x1C582D → 0x456734`, 1 ptr patched) | ![FireRed Text Before](https://jidoughost-tl.github.io/gbakit/images/modding/bpre_text_before.png) | ![FireRed Text After](https://jidoughost-tl.github.io/gbakit/images/modding/bpre_text_after.png) |

`gbakit audio replace` is likewise live-verified in `libmgba.so.0.10` on *Pokémon FireRed* (`BPRE`, M4A `WaveData` `0x4A741C`, both `in_place` and `relocated` with **23** voicegroup pointers patched, producing `56.28%` / `48.39%` live DirectSound stereo PCM diff over 600 frames).

## Research & Crate Architecture

<details>
<summary>Corpus coverage, workspace crates, and 23 standalone format/synth crates</summary>

### Research Corpus & Companion Tools

- **Corpus Cartography (`rom-cartography-v19`):** **3,409 / 3,409** unique GBA ROMs cataloged (3,052 retail + 357 non-retail incl. 32 GBA Video carts; `60.662%` honest accounted, `46.301%` `asset_typed`, `37.202%` `dark_matter`, Wave 17 `+139.43 MiB` pure).
- **Format & Schema Registry:** **149** registered clean-room formats (`0` capabilities drift; **135** Tier 3 + **14** Tier 2), **49** retail-verified flagship `gba.data.schema` packs across **22** titles, **1,451** embedded battery-save definitions (`1,449/1,451` = `99.86%` with mapped fields, `1,428/1,451` = `98.41%` with `4+` fields, `17,879` total fields, `1,016` checksummed across `54+` algorithms, `1,451/1,451` `formatkit-schema` parity & idempotency, incl. **34 / 34** Classic NES / Famicom Mini `EEPROM_V124` defs), **90** debug-menu micro-patches (Waves 1–15), **193** button-combo cheats, and a `-46%` slim **Browser Workbench WASM** (`5.25 MiB` raw / `2.63 MiB` gzipped).
- **Companion Ghidra Extension:** **[`JidouGhost-TL/ghidra-gba`](https://github.com/JidouGhost-TL/ghidra-gba)** (`v0.3.0`) — Clean-room Ghidra GBA ARM7TDMI loader, compiler-tuned analyzers, MMIO/SWI/BIOS auto-annotator, and save/audio analyzer.

### Workspace Crates

| Crate | Responsibility |
| --- | --- |
| `gba-rom` | Checked 192-byte AGB headers, complement checksum (`0xBD`), `0x08000000` bus mapping, SDK backup tags, peripheral detection, pointer-table & fixed-stride record-table scanners, `rom.multicart` sub-ROM dispatch, MultiBoot helpers, `replace_extent_in_rom`, and studio format modules (`FormatKit 0.2.3`). |
| `gba-compress` | Complete GBA BIOS codecs (`LZ77`, `LZ11`, `RLE`, Huffman 4/8-bit, `BitUnPack`, `Diff8`/`Diff16`), pointer-table & linear BIOS scanners, plus studio codecs (Hudson LZ, Konami Dict, Shin'en Mode 7, `RLE!`, `SGGA`, Chunsoft `AT4P`/`AT3P`, Griptonite Mode-3, Sting `LZ16`, A2M-LZSS, Natsume Le, `EZ00`, `NSP8`). |
| `gba-gfx` | `BGR555` palettes, allocation-free 4bpp/8bpp tiles, 4bpp/8bpp graphics ripper & write-back, OAM sprites & affine matrices, text BG compositor, Mode 3/4 framebuffers, and 1bpp/2bpp font glyphs. |
| `gba-sound` | Multi-engine GBA audio scanner, exporter (MIDI / MOD / S3M / WAV16), SoundFont 2 (`.sf2`) compiler across 21 shipped engines (`93.54%` synth-capable), and WAV16 → GBA ROM sample write-back delegating DSP/mixing to 21 standalone `#![no_std]` crates. |
| `gba-text` | `.tbl` charmap parser/encoder (8 built-ins + custom `.tbl`), pointer-table string scanner, raw & BIOS LZ77 text read/write, Intelligent Systems & Camelot 16-bit Huffman text, and 1bpp/2bpp VWF font sheet + width-table dump/replace. |
| `gba-save` | Declarative GBA battery-save Schema v2 engine, `SaveGeometry` detection & trimming, loose save probing, 54+ checksum algorithms, reversible `SaveTransform` & EEPROM `rev8` block reversal, verification, repair, and field decode/edit. |
| `gba-saves` | Embedded registry of 1,451 battery-save definitions (raw-DEFLATE compressed at build time for slim native & WASM binaries). |
| `gba-patches` | Embedded registry of 90 live-verified `.ips` debug-menu micro-patches, 193 retail button-combo cheats, Classic NES / Famicom Mini Stage 2 unlocker, and unified IPS / UPS / BPS patcher. |
| `gbakit` / `gbakit-cli` | Facade crate and CLI covering 149 formats ([CAPABILITIES.md](CAPABILITIES.md)) and 49 flagship `gba.data.schema` packs. |
| `gbakit-wasm` | Slim Browser Workbench WASM bundle (`5.25 MiB` raw / `2.63 MiB` gzipped) backed by `gbakit` and core domain crates. |

### 21 Byte-Exact GBA Synth Crates (`93.54%` Synth-Capable Coverage)

All **21** shipped GBA audio engines are backed by **zero-dependency**, **`#![no_std]`**, **`#![deny(unsafe_code)]`** standalone crates verified against `libmgba` ARM7TDMI goldens:

| # | Crate | Version | Repository | Scope & ARM7TDMI Goldens |
| ---: | --- | --- | --- | --- |
| 1 | `m4a` | `0.1.1` | [`JidouGhost-TL/m4a-rs`](https://github.com/JidouGhost-TL/m4a-rs) | Nintendo M4A/Sappy — 6 ARM variants + Dynamic-`MPlayStart`, 7,424 B goldens |
| 2 | `gax` | `0.1.3` | [`JidouGhost-TL/gax-rs`](https://github.com/JidouGhost-TL/gax-rs) | Shin'en GAX — 3 versions + ARM7TDMI mixer signatures, 1,792 B goldens |
| 3 | `musyx` | `0.1.3` | [`JidouGhost-TL/musyx-rs`](https://github.com/JidouGhost-TL/musyx-rs) | Factor 5 MusyX — dual-kernel ARM7TDMI mixer (incl. `RelocBank32`), 100% byte-exact goldens |
| 4 | `krawall` | `0.1.1` | [`JidouGhost-TL/krawall-rs`](https://github.com/JidouGhost-TL/krawall-rs) | Krawall — 3 revisions, 3,072 B goldens |
| 5 | `konami-kce` | `0.1.1` | [`JidouGhost-TL/konami-kce-rs`](https://github.com/JidouGhost-TL/konami-kce-rs) | Konami KCE — 5 KCEJ ARM7TDMI mixer generations, 1,920 B goldens |
| 6 | `rare-audio` | `0.1.1` | [`JidouGhost-TL/rare-audio-rs`](https://github.com/JidouGhost-TL/rare-audio-rs) | Rareware GBA — 4 revisions incl. *Banjo-Pilot* `-1` carry bleed, 2,688 B goldens |
| 7 | `logik-state` | `0.1.1` | [`JidouGhost-TL/logik-state-rs`](https://github.com/JidouGhost-TL/logik-state-rs) | Logik State GBAModPlay — 6 revisions incl. `GBAMOD1.` & 4-bit IMA ADPCM, 1,856 B goldens |
| 8 | `southpaw-audio` | `0.1.1` | [`JidouGhost-TL/southpaw-audio-rs`](https://github.com/JidouGhost-TL/southpaw-audio-rs) | Southpaw GBA — 5 revisions incl. 5-frame echo mixer, 2,976 B goldens |
| 9 | `rd1-kaede` | `0.1.1` | [`JidouGhost-TL/rd1-kaede-rs`](https://github.com/JidouGhost-TL/rd1-kaede-rs) | Nintendo R&D1 "Kaede" — 2 revisions (*WarioWare* / *Rhythm Tengoku*), 2,368 B goldens |
| 10 | `paragon5` | `0.1.1` | [`JidouGhost-TL/paragon5-rs`](https://github.com/JidouGhost-TL/paragon5-rs) | Paragon 5 GBASS — 2 revisions, 1,024 B goldens |
| 11 | `ead-sma` | `0.1.0` | [`JidouGhost-TL/ead-sma-rs`](https://github.com/JidouGhost-TL/ead-sma-rs) | Nintendo EAD SMA — 2 revisions (*SMA 2–4* + *Zelda: ALttP*), 1,352 B goldens |
| 12 | `engine-sw-audio` | `0.1.1` | [`JidouGhost-TL/engine-sw-audio-rs`](https://github.com/JidouGhost-TL/engine-sw-audio-rs) | Engine Software — Stereo EIRE v1.x/v2.0 + Mono DirectSound A EIRE (`Mono16Ch`/`Mono8Ch`), 1,728 B goldens |
| 13 | `cosmigo-sonix` | `0.1.0` | [`JidouGhost-TL/sonix-rs`](https://github.com/JidouGhost-TL/sonix-rs) | Cosmigo Sonix — 3 revisions + verbatim `MThd` MIDI export, 2,688 B goldens |
| 14 | `natsume-audio` | `0.1.0` | [`JidouGhost-TL/natsume-audio-rs`](https://github.com/JidouGhost-TL/natsume-audio-rs) | Natsume Hybrid DMG PSG + DirectSound PCM dual-pipeline synth |
| 15 | `delaney-gba` | `0.1.0` | [`JidouGhost-TL/delaney-gba-rs`](https://github.com/JidouGhost-TL/delaney-gba-rs) | Michael Delaney / Allister Brimble Stereo DirectSound + 4 DMG PSG channels |
| 16 | `fullfat-audio` | `0.1.0` | [`JidouGhost-TL/fullfat-audio-rs`](https://github.com/JidouGhost-TL/fullfat-audio-rs) | Full Fat Mono DirectSound (`RevA` / `RevB`) + sequence decoder |
| 17 | `hudson-jp-audio` | `0.1.0` | [`JidouGhost-TL/hudson-jp-audio-rs`](https://github.com/JidouGhost-TL/hudson-jp-audio-rs) | Hudson / Red / Rocket Games JP 6-channel PSG + dual manual-FIFO DirectSound |
| 18 | `skyworks-hybrid` | `0.1.0` | [`JidouGhost-TL/skyworks-hybrid-rs`](https://github.com/JidouGhost-TL/skyworks-hybrid-rs) | Skyworks 10.5 kHz Dual-FIFO Hybrid PSG+PCM (`Rev1` 6-ch / `Rev2` 8-ch) |
| 19 | `webfoot-audio` | `0.1.0` | [`JidouGhost-TL/webfoot-audio-rs`](https://github.com/JidouGhost-TL/webfoot-audio-rs) | Webfoot Technologies Stereo DirectSound (`15,978 Hz`, 15-ch IT tracker + 16 SFX) |
| 20 | `skyworks-pcm-stream` | `0.1.0` | [`JidouGhost-TL/skyworks-pcm-stream-rs`](https://github.com/JidouGhost-TL/skyworks-pcm-stream-rs) | Skyworks 4-Channel DirectSound A Streaming PCM Mixer (`RevA` / `RevB`) |
| 21 | `torus-gba-audio` | `0.1.0` | [`JidouGhost-TL/torus-gba-audio-rs`](https://github.com/JidouGhost-TL/torus-gba-audio-rs) | Torus Games Stereo DirectSound Audio Engine (20 retail ROMs, `+21.05 MiB`) |

### 2 Standalone Non-Synth Format Crates (Wired into `gbakit`)

| # | Crate | Version | Repository | Scope & Verification |
| ---: | --- | --- | --- | --- |
| 22 | `gba-ereader` | `0.1.0` | [`JidouGhost-TL/gba-ereader-rs`](https://github.com/JidouGhost-TL/gba-ereader-rs) | ROM-verified Olympus/Nintendo DotCode + `vpk0` + GF(256) `0x187` RS(64,48) + printable renderer, 17,546 B ARM goldens + live retail `PSAE` optical scan boot proof (`gbakit ereader`) |
| 23 | `mobiclip` | `0.1.0` | [`JidouGhost-TL/mobiclip-rs`](https://github.com/JidouGhost-TL/mobiclip-rs) | ActImagine Mobiclip GBA v1 (35 retail games / 188 streams, audio + BGR555 video) + GBA v2 (64 MiB GBA Matrix mapper + `VXGB`/`SFCD` + byte-exact FastAudio, 32/32 GBA Video carts), 52 ARM golden files (`gbakit video`) |

</details>

## Community & Support

Join the Discord to discuss GBA reverse engineering, modding, or ask for help on your own project: **https://discord.gg/khwxFSVNrS**
