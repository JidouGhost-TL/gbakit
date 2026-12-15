# gbakit

A clean-room Game Boy Advance (GBA) format toolkit in Rust built on **[FormatKit](https://github.com/JidouGhost-TL/formatkit)** (`0.2.3`).

- **Documentation & GBA Research Wiki:** **https://jidoughost-tl.github.io/gbakit/** & **[GitHub Wiki](https://github.com/JidouGhost-TL/gbakit/wiki)** — **3,409 / 3,409** unique GBA ROMs accounted for (3,052 retail + 357 non-retail incl. 32 GBA Video carts; **`rom-cartography-v19`**: `60.662%` honest accounted, `46.301%` `asset_typed`, `37.202%` `dark_matter`, Wave 17 `+139.43 MiB` pure), **149** registered clean-room formats (`0` capabilities drift; **135** Tier 3 + **14** Tier 2), **49** retail-verified flagship `gba.data.schema` packs across **22** titles (bundled in CLI & Browser Workbench), **1,451** embedded battery-save definitions (**`1,449/1,451` = `99.86%`** with mapped fields, **`1,428/1,451` = `98.41%`** with `4+` fields, **`17,879`** total fields, **`1,016`** checksummed across **`54+`** algorithms, `1,451/1,451` `formatkit-schema` parity & idempotency, including **34 / 34** live-verified Classic NES / Famicom Mini `EEPROM_V124` defs), **90** live-verified interactive debug-menu `.ips` micro-patches (Waves 1–15), **193** live-verified button-combo cheats, Classic NES / Famicom Mini Stage 2 unlocker, **21** shipped GBA audio engines (**`1,535 / 1,641` = `93.54%`** synth-capable coverage) backed by **23 standalone clean-room GBA crates**, and a `-46%` slim **Browser Workbench WASM** (`5.25 MiB` raw / `2.63 MiB` gzipped).
- **Companion Ghidra Extension:** **[`JidouGhost-TL/ghidra-gba`](https://github.com/JidouGhost-TL/ghidra-gba)** (`v0.2.0`) — Clean-room Ghidra 12.1.3 GBA ARM7TDMI loader, compiler-tuned analyzers, MMIO/SWI/BIOS auto-annotator, and save/audio analyzer.
- **Community Discord:** **https://discord.gg/khwxFSVNrS** — Come discuss the wonders of GBA RE, modding, etc. — also the best way to report issues or bugs, or ask for help on your own project.

## Documentation

| Guide | Type | Purpose |
| --- | --- | --- |
| [Quickstart: Inspect and map your first GBA ROM](docs/getting-started/quickstart.md) | **Tutorial** | Build `gbakit`, inspect a ROM header and checksum, generate an asset map, and export assets. |
| [How to translate a GBA ROM](docs/guides/how-to-translate-a-rom.md) | **How-To** | Localize text, VWF fonts, tilemaps (`tile-usage`, `--allocate`), and `code_mods` atomically with `assets replace-batch --spec`. |
| [How to edit and repair GBA saves](docs/guides/how-to-edit-and-repair-saves.md) | **How-To** | Probe, trim, inspect, edit, and checksum-repair `.sav` files across 1,451 embedded definitions. |
| [How to inspect and patch GBA ROM assets](docs/guides/how-to-inspect-and-patch-assets.md) | **How-To** | Split PPU layers (`ppu split`), rip/replace graphics and audio, patch `gba.data.schema` tables, and build BPS/IPS patches. |
| [Architecture: How gbakit Works](docs/concepts/architecture.md) | **Explanation** | Layered crates, FormatKit contracts, ROM cartography, atomic batching, and slim WASM design tradeoffs. |
| [CLI Reference](docs/reference/cli-reference.md) | **Reference** | Complete, verified reference for all `gbakit` commands, subcommands, flags, defaults, and `BatchSpec` JSON. |
| [CAPABILITIES.md](CAPABILITIES.md) & [FORMATKIT-CHEATSHEET.md](FORMATKIT-CHEATSHEET.md) | **Reference** | Code-generated manifest of all 149 registered formats and FormatKit workflow cheatsheet. |

## Workspace Crates

| Crate | Responsibility |
| --- | --- |
| `gba-rom` | Checked 192-byte AGB headers, complement checksum (`0xBD`), `0x08000000` bus mapping, SDK backup tags, byte-level peripheral detection (`gbakit inspect`), ROM pointer-table & fixed-stride record-table scanners (`pointer_table` / `data_table`), `rom.multicart` 64 KiB bank-aligned sub-ROM dispatch, Multiboot (`0x02000000`) helpers, `replace_extent_in_rom` relocation/repacking, and clean-room studio format modules (`FormatKit 0.2.3`) |
| `gba-compress` | Complete GBA BIOS codecs: LZ77 (`0x10` WRAM/VRAM), LZ11, RLE (`0x30`), Huffman 4/8-bit decode & encode (`0x24`/`0x28`), `BitUnPack` (`SWI 0x10`), `Diff8`/`Diff16` (`0x81`/`0x82`), Pointer-Table & Linear BIOS compression scanning, plus studio codecs (Hudson LZ, Konami Dict, Shin'en Mode 7, `RLE!`, `SGGA`, Chunsoft `AT4P`/`AT3P`, Griptonite Mode-3, Sting `LZ16`, A2M-LZSS, Natsume Le, `EZ00`, `NSP8`) |
| `gba-gfx` | `BGR555` palettes, allocation-free 4bpp/8bpp tiles, **4bpp/8bpp graphics ripper & write-back** (PNG/PPM → 4bpp/8bpp tiles + BGR555 palette + BIOS recompression + in-place/relocated ROM patching), OAM sprites & affine matrices (`ObjAttr`/`ObjAffine`), text BG compositor, Mode 3/4 framebuffers, 1bpp/2bpp font glyphs |
| `gba-sound` | Multi-engine GBA audio scanner (`detect_sound_engines()`), exporter (MIDI / MOD / S3M / WAV16), SoundFont 2 (`.sf2`) compiler across **21 shipped GBA sound engines (93.54% synth-capable)**, and **WAV16 → GBA ROM sample write-back** (PCM8, Pokémon Gen 3 DPCM, IMA ADPCM4 + in-place/relocated ROM patching), delegating byte-exact ARM7TDMI DSP/mixing to **21 standalone zero-dep `#![no_std]` crates** |
| `gba-text` | GBA `.tbl` charmap parser/encoder (8 built-ins: `ascii`, `pokemon-gen3-en`, `shift-jis`, `capcom-megaman-en`, `breath-of-fire-en`, `tactics-ogre-en`, `metroid-fusion-en`, `utf16-le`, plus custom `.tbl`), pointer-table string scanner, raw & BIOS LZ77 text read/write, Intelligent Systems & Camelot 16-bit Huffman text decode/encode/replace, and 1bpp/2bpp VWF font sheet + width-table dump/replace |
| `gba-save` | Declarative GBA battery-save Schema v2 engine, `SaveGeometry` detection & padding trimming, loose save probing, 54+ checksum algorithms (`sum8`/`16`/`32`, word-sums, `xor8`/`16`/`32`, `sum_xor16`, `rol32_add`, `Crc16` incl. XMODEM, `Crc16NesGba`/`V1`, `exclude_ranges`/`extra_ranges`/`xor_key`), reversible `SaveTransform` (`XorKeyMask`, `DynamicRotate`) & EEPROM `rev8` block reversal, verification, repair, and field decode/edit |
| `gba-saves` | Embedded registry of **1,451** battery-save definitions (**`1,449/1,451` = `99.86%`** with mapped fields, **`1,428/1,451` = `98.41%`** with `4+` fields, **`17,879`** total fields, **`1,016`** checksummed across `54+` algorithms, `1,451/1,451` `formatkit-schema` parity & idempotency, incl. **34 / 34** live-verified Classic NES / Famicom Mini `EEPROM_V124` defs) |
| `gba-patches` | Embedded registry of **90** live-verified `.ips` debug-menu micro-patches (Waves 1–15), **193** live-verified retail button-combo cheats, Classic NES / Famicom Mini Stage 2 unlocker, and unified IPS / UPS / BPS patcher |
| `gbakit` / `gbakit-cli` | Facade crate and CLI (`capabilities`, `detect`, `info`/`inspect`, `checksum`, `analyze`, `rom`, `multiboot`, `compress`, `patch`, `cheat`, `save`, `sound`, `audio`, `link`, `gfx`, `ppu`, `archive`, `ereader`, `video`, `text`, `map`, `assets`, `schema`, `table`) covering **149 formats** ([CAPABILITIES.md](CAPABILITIES.md)) and **49** flagship `gba.data.schema` packs across 22 titles |
| `gbakit-wasm` | Slim Browser Workbench WASM bundle (`5.25 MiB` raw / `2.63 MiB` gzipped, `-46%`) sharing core ROM, graphics, save, patch, and `gba.data.schema` crates in-browser |

## Standalone Published Format & Synth Crates (23 Crates)

### 21 Byte-Exact GBA Synth Crates (`93.54%` Synth-Capable Coverage)

All **21** shipped GBA audio engines are backed by **zero-dependency**, **`#![no_std]`**, **`#![deny(unsafe_code)]`** standalone crates published on crates.io & GitHub and verified against `libmgba` ARM7TDMI goldens:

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

## CLI Quick Reference

### Multi-Engine Audio (`gbakit audio`)

```sh
# Auto-detect sound engine and inspect songs, soundbanks, and samples
gbakit audio scan mygame.gba [--json]

# Export sequences (MIDI / MOD / S3M) and 16-bit WAV samples
gbakit audio export mygame.gba -o out_audio/ [--song <id>]

# Compile a SoundFont 2 (.sf2) bank directly from a GBA ROM
gbakit audio soundfont mygame.gba -o mygame.sf2 [--json]

# Replace a GBA audio sample from a 16-bit WAV (PCM8, Gen 3 DPCM, or IMA ADPCM4)
gbakit audio replace mygame.gba --offset 0x45678 --wav new.wav -o modded.gba \
  [--codec pcm8|dpcm|pcm8-unsigned|ima-adpcm|ima-adpcm-arm] [--allow-relocate] [--json]
```

### Nintendo e-Reader DotCode & `vpk0` (`gbakit ereader`)

```sh
# Decode a raw e-Reader DotCode strip (optionally decompressing embedded vpk0 payload)
gbakit ereader decode strip.raw -o payload.bin [--decompress]

# Encode a payload into a short or long e-Reader DotCode strip
gbakit ereader encode payload.bin -o strip.raw [--short|--long]

# Render a DotCode strip to a printable BMP/PBM/PGM image at 300/600/1200 DPI
gbakit ereader render strip.raw -o card.bmp --dpi 600

# Decode or encode standalone vpk0 streams
gbakit ereader vpk-decode data.vpk -o data.bin
gbakit ereader vpk-encode data.bin -o data.vpk [--method 0|1]
```

### Mobiclip & GBA Video (`gbakit video`)

```sh
# Scan a GBA ROM or GBA Video cartridge for Mobiclip v1/v2 or SFCD video streams
gbakit video scan myvideo.gba [--json]

# Export decoded video frames and audio tracks
gbakit video export myvideo.gba -o out_video/ [--max-frames <n>]
```

### PPU Graphics Ripper & Modding Write-Back (`gbakit gfx`)

```sh
# Rip palettes, 4bpp/8bpp tilesets, tilemaps, and sprites from a GBA ROM
gbakit gfx rip mygame.gba -o out_gfx/ [--palettes] [--tilesets] [--tilemaps] [--sprites] [--json]

# Replace a 4bpp/8bpp tileset (and optional palette) from PNG/PPM with BIOS recompression & pointer patching
gbakit gfx replace mygame.gba --offset 0x12340 --image sprite.png -o modded.gba \
  [--bpp 4|8] [--palette-offset 0x10000] [--write-palette] [--allow-relocate] [--json]
```

### Text, Charmaps (`.tbl`) & VWF Font Sheets (`gbakit text`)

```sh
# List built-in charmaps (ascii, pokemon-gen3-en, shift-jis, capcom-megaman-en, breath-of-fire-en, tactics-ogre-en, metroid-fusion-en, utf16-le)
gbakit text tables [--json]

# Scan ROM pointer tables for strings under a built-in or custom .tbl charmap
gbakit text scan mygame.gba --table pokemon-gen3-en [--min-entries 10] [--json]

# Extract or replace raw or BIOS LZ77-compressed strings (in-place or relocated into 0xFF free space)
gbakit text extract mygame.gba --offset 0x1C582D --table pokemon-gen3-en [--lz77] [--json]
gbakit text replace mygame.gba --offset 0x1C582D --table pokemon-gen3-en \
  --text "Custom dialogue!" [--lz77] --allow-relocate -o modded.gba [--json]

# Decode or re-encode & replace custom 16-bit Huffman text (e.g., Fire Emblem GBA)
gbakit text huffman-extract mygame.gba --tree 0x15A72C --root 0x15D484 --offset 0xE8418 [--json]
gbakit text huffman-replace mygame.gba --tree 0x15A72C --root 0x15D484 --offset 0xE8418 \
  --text "Weapon Level maxed!" --allow-relocate -o modded.gba [--json]

# Dump/re-inject 1bpp/2bpp VWF font sheets and inspect/auto-compute VWF width tables
gbakit text font-dump    mygame.gba --offset 0x200000 --count 128 --width 8 --height 16 --bpp 2 -o font.png
gbakit text font-replace mygame.gba --offset 0x200000 --image font.png --count 128 --width 8 --height 16 --bpp 2 -o modded.gba
gbakit text font-widths  mygame.gba --offset 0x633B03 --count 256 [--from-image font.png --width 8 --height 16 -o modded.gba] [--json]
```

### Battery Save Identification, Trimming & Repair (`gbakit save`)

Covers **1,451** save definitions (**100.0%** of all **1,292** active battery-backed canonical retail GBA ROMs, including **34 / 34** live-verified Classic NES / Famicom Mini `EEPROM_V124` defs; **100%** saving corpus coverage):

```sh
# Probe loose .sav against embedded save definitions
gbakit save probe loose.sav [--json]

# Display detailed geometry, padding byte, and slot layout
gbakit save info loose.sav [--json]

# Trim trailing 0xFF/0x00 padding down to native hardware geometry
gbakit save trim loose.sav -o clean.sav [--force] [--size <bytes>] [--game <code>]

# Verify, decode, or repair checksums
gbakit save verify AHRE save.sav
gbakit save decode AHRE save.sav
gbakit save fix    AHRE damaged.sav -o repaired.sav
```

### Translation-Grade ROM Patching, Checksums & PPU X-Ray (`gbakit checksum`, `gbakit assets`, `gbakit ppu`)

```sh
# Verify or repair the GBA 8-bit header complement checksum (0xBD)
gbakit checksum mygame.gba [--json]
gbakit checksum mygame.gba --fix -o fixed.gba [--force] [--json]

# Audit shared vs. unique 10-bit tile references in a GBA text BG tilemap
gbakit assets tile-usage mygame.gba mygame.map.json --id title_tilemap [--json]

# Apply code_mods and asset replacements atomically with collision checks, --allocate, and single 0xBD checksum recompute
gbakit assets replace-batch mygame.gba mygame.map.json --spec batch.json \
  -o translated.gba [--allocate] [--allow-relocate] [--ips out.ips] [--map-out updated.map.json] [--json]

# Split GBA VRAM (96 KiB), PRAM (1 KiB), OAM (1 KiB), and optional LCD I/O (1 KiB) into RGBA layer PNGs
gbakit ppu split --vram vram.bin --pram pram.bin --oam oam.bin [--io io.bin] -o layers/ [--json]
```

### Debug Menu Micro-Patches, Classic NES Unlock & Unified IPS / UPS / BPS (`gbakit patch`)

`gbakit` embeds **90** live-verified `.ips` micro-patches (Waves 1–15) to re-enable dormant developer debug menus, plus the Classic NES / Famicom Mini Stage 2 unlocker:

```sh
# List all 90 supported games and target addresses
gbakit patch list-debug-menus [--json]

# Unlock debug menu automatically by game code (outputs game.debug.gba)
gbakit patch debug-menu mygame.gba [-o mygame.debug.gba]

# Unlock Classic NES / Famicom Mini Stage 2 payload
gbakit patch classic-nes-unlock nes_classic.gba -o unlocked.ips --ips [--json]

# Apply or create standalone IPS, UPS, or BPS patches
gbakit patch apply  patch.ips original.gba patched.gba
gbakit patch create original.gba modified.gba -o patch.bps --format bps
```

### Declarative ROM Asset Maps (`gbakit map`)

```sh
# Generate, merge, verify, or render a FormatKit asset-map.v1 JSON for any GBA ROM
gbakit map generate mygame.gba -o mygame.map.json [--merge existing.map.json]
gbakit map verify   mygame.gba mygame.map.json [--json]
gbakit map markdown mygame.map.json -o mygame-map.md
```

### Verified Retail Button-Combo Cheats (`gbakit cheat`)

`gbakit` embeds **193** 4-way counterfactually verified retail button-combo cheats (zero ROM patching required):

```sh
# List all 193 verified retail button-combo cheats
gbakit cheat list [--json]

# Inspect frame-accurate timing, button sequence, and target RAM address
gbakit cheat verify A2CE [--json]
```

All patches, cheat galleries, and standalone `.ips` downloads are available on the **[GBA Reference Wiki](https://jidoughost-tl.github.io/gbakit/)** and **[GitHub Wiki](https://github.com/JidouGhost-TL/gbakit/wiki)**.

## Live `libmgba` Modding Write-Back Proof

Every write-back pipeline (`gbakit gfx replace`, `gbakit audio replace`, `gbakit text replace`) is verified end-to-end by modifying retail ROMs and booting them in headless `libmgba.so.0.10`:

| Pipeline & Title | Operation | Before | After |
| --- | --- | :---: | :---: |
| **`gbakit gfx replace`** — *Pokémon FireRed* (`BPRE`) | In-place `lz77-vram` 8bpp BG0 logo (`0xEAB8C4`, `5,590/6,857 B`) | ![FireRed Before](https://jidoughost-tl.github.io/gbakit/images/modding/bpre_before.png) | ![FireRed After](https://jidoughost-tl.github.io/gbakit/images/modding/bpre_after.png) |
| **`gbakit gfx replace`** — *Advance Wars* (`AWRE`) | **Relocated** `lz77-vram` 4bpp OBJ logo (`0x1374A8 → 0x3F7B80`, 1 ptr patched) | ![Advance Wars Before](https://jidoughost-tl.github.io/gbakit/images/modding/awre_before.png) | ![Advance Wars After](https://jidoughost-tl.github.io/gbakit/images/modding/awre_after.png) |
| **`gbakit gfx replace`** — *Metroid: Zero Mission* (`BMXE`) | **Relocated** `lz77-vram` 4bpp OBJ icons (`0x45C0F4 → 0x760D38`, 2 ptrs patched) | ![Metroid ZM Before](https://jidoughost-tl.github.io/gbakit/images/modding/bmxe_before.png) | ![Metroid ZM After](https://jidoughost-tl.github.io/gbakit/images/modding/bmxe_after.png) |
| **`gbakit text replace`** — *Pokémon FireRed* (`BPRE`) | **Relocated** `pokemon-gen3-en` VWF string (`0x1C582D → 0x456734`, 1 ptr patched) | ![FireRed Text Before](https://jidoughost-tl.github.io/gbakit/images/modding/bpre_text_before.png) | ![FireRed Text After](https://jidoughost-tl.github.io/gbakit/images/modding/bpre_text_after.png) |

`gbakit audio replace` is likewise live-verified in `libmgba.so.0.10` on *Pokémon FireRed* (`BPRE`, M4A `WaveData` `0x4A741C`, both `in_place` and `relocated` with **23** voicegroup pointers patched, producing `56.28%` / `48.39%` live DirectSound stereo PCM diff over 600 frames).

## Community & Support

Come discuss the wonders of GBA RE, modding, etc. — also the best way to report issues or bugs, or ask for help on your own project: https://discord.gg/khwxFSVNrS

## Verification

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```
