# Architecture: How gbakit Works

## Overview

`gbakit` is a clean-room Game Boy Advance (GBA) format toolkit written in Rust on top of **FormatKit (`0.2.3`)**. It separates low-level hardware codecs, format registries, declarative asset maps, and binary schemas into composable crates so the same verified parsing and write-back logic powers the native CLI (`gbakit-cli`), Rust library consumers (`gbakit`), and the Browser Workbench (`gbakit-wasm`).

For plain-English definitions of GBA hardware terms (`AGB header`, `Wait State 0`, `BGR555`, `CopyGroup`, `VWF`), see the [GBA & Preservation Glossary](../reference/glossary.md).

## Background and Context

GBA ROM hacking and preservation tools have historically been fragmented across single-game GUI editors, ad-hoc Python scripts, and unsafe C utilities that hardcode ROM offsets. That fragmentation creates three recurring problems:

- **Silent corruption:** Patching a compressed graphic, text string, or save block without verifying bounds, pointers, or checksums breaks hardware boots.
- **Unverifiable coverage:** Without a machine-checkable map of a cartridge, reverse engineers duplicate effort across overlapping offsets.
- **Non-portable logic:** Platform-locked tools cannot run in a browser or CI pipeline without rewriting parsers from scratch.

`gbakit` addresses these constraints with three foundational design rules:

1. **Clean-room, memory-safe Rust:** Workspace crates enforce `#![forbid(unsafe_code)]` (or `#![deny(unsafe_code)]` in standalone `#![no_std]` synth crates) and validate every offset, length, and decompression bound against explicit limits.
2. **FormatKit contract:** Every format registers into a code-generated capability manifest (`formatkit.capabilities.v1` — **149** registered formats on `gbakit 0.2.9` with `0` capabilities drift: **135** Tier 3 + **14** Tier 2).
3. **Byte-exact verification:** Parsers, codecs, audio synthesizers, save schemas, and modding write-back pipelines are verified against headless `libmgba` ARM7TDMI goldens and round-trip idempotency tests.

### Capability Tiers and Verbs (`CAPABILITIES.md`)

Every format in [CAPABILITIES.md](../../CAPABILITIES.md) declares a **maturity tier** and a set of **capability verbs**:

- **Tier 3 (Production-Verified — 135 formats):** Enforces strict structural invariants and/or byte-identical repacking verified against retail ROMs and round-trip tests.
- **Tier 2 (Umbrella / Multi-Variant Scanner — 14 formats):** Covers umbrella or multi-variant scanners (for example, `compress.studio-codecs` or `audio.arm-sound-engines`) where manual verification with `gbakit map verify` is recommended before patching.
- **Capability verbs:**
  - `parse`: Identify format headers, bounds, and metadata cleanly.
  - `decode`: Convert binary ROM/save data into usable assets (PNG, WAV, MIDI, JSON, CSV).
  - `reproduce`: Re-encode or repack data back to valid binary bytes (byte-identical or hardware-equivalent).
  - `edit`: Perform safe in-place or relocated write-back into an existing ROM or save file.
  - `author`: Create brand-new standalone artifacts from scratch (for example, e-Reader DotCode strips or `vpk0` streams).

## How It Works

### Layered Workspace Architecture

`gbakit` organizes its 11 workspace crates and 23 standalone format/synth crates into four layers:

```mermaid
flowchart TD
    subgraph Frontends["Frontends"]
        CLI["gbakit-cli (Native CLI)"]
        WASM["gbakit-wasm (Slim Browser Workbench)"]
    end

    subgraph Facade["Unified Facade & Orchestration"]
        GB["gbakit (Asset Maps, Schema Data, Atomic Batch Replace, PPU X-Ray)"]
    end

    subgraph Domain["Domain Crates"]
        ROM["gba-rom (AGB Header, 0x08000000 Bus, Studio Formats)"]
        COMP["gba-compress (BIOS & Studio Codecs)"]
        GFX["gba-gfx (BGR555, Tiles, OAM, Rip/Replace)"]
        SND["gba-sound (21 Audio Engines, WAV/MIDI/SF2)"]
        TXT["gba-text (.tbl Charmaps, Huffman, VWF Fonts)"]
        SAVE["gbakit-save + gba-saves (1,451 Save Defs, 54+ Checksums)"]
        PATCH["gba-patches (IPS/BPS/UPS, 90 Debug Menus, 193 Cheats)"]
    end

    subgraph External["FormatKit 0.2.3 & 23 Standalone Crates"]
        FK["formatkit-* (core, layout, pixel, codec, image, audio, patch, schema)"]
        STANDALONE["21 #![no_std] Synth Crates + gba-ereader + mobiclip"]
    end

    CLI --> GB
    WASM --> GB
    GB --> ROM & COMP & GFX & SND & TXT & SAVE & PATCH
    ROM & COMP & GFX & SND & TXT & SAVE & PATCH --> FK
    SND --> STANDALONE
    GB --> STANDALONE
```

- **Foundation (`formatkit-* =0.2.3`):** Provides shared pixel distance metrics, palette quantization, patch codecs, layout primitives, and the `formatkit.schema/1` declarative binary engine. `gbakit` pins `formatkit-*` with an exact `=0.2.3` lockstep pin during `0.2.x` pre-1.0 schema evolution so `formatkit.asset-map.v1`, `formatkit.capabilities.v1`, and `formatkit.schema/1` serialization stay guaranteed compatible across workspace and downstream builds.
- **23 Standalone Crates:** All **21** shipped GBA audio engines (`93.54%` synth-capable coverage across `1,535 / 1,641` audio-bearing ROMs) live in zero-dependency, `#![no_std]` crates verified against ARM7TDMI mixer goldens, alongside `gba-ereader` (DotCode + `vpk0` + Reed-Solomon ECC) and `mobiclip` (MOC5/VXGB video + FastAudio).
- **Domain Crates:** Each GBA subsystem (`gba-rom`, `gba-compress`, `gba-gfx`, `gba-sound`, `gba-text`, `gbakit-save`/`gba-saves`, `gba-patches`) owns its hardware invariants and exposes pure-Rust APIs.
- **Facade (`gbakit`):** Combines domain crates into whole-ROM workflows: `formatkit.asset-map.v1` generation/verification, `gba.data.schema` extraction/patching, `replace_batch_with_code_mods`, and hardware PPU layer compositing.

### Declarative Asset Maps and ROM Cartography

A `formatkit.asset-map.v1` document partitions a GBA cartridge into explicit, non-overlapping byte extents with SHA-256 digests, format IDs, optional relations (such as `relations.palette` linking a tileset to its BGR555 palette and tile-grid `width`), and one of five explicit **status tags**:

| Status | Meaning |
| --- | --- |
| `mapped` | Curated or structurally verified asset extent with known format, bounds, and schema/relations. |
| `identified` | Automatically detected format extent (for example, a BIOS LZ77 stream or audio bank) not yet manually curated. |
| `padding` | Confirmed cartridge filler bytes (`0xFF` or `0x00` trailing/alignment padding). |
| `opaque` | Explicitly acknowledged non-asset region (such as executable ARM/Thumb code) excluded from asset export. |
| `unmapped` | Remaining unaccounted byte gap tracked explicitly so nothing is silently omitted. |

Because every entry carries its exact byte range and format ID, `gbakit` can:

- **Verify** a map against a ROM (`bounds`, `SHA-256`, and live test-decodes).
- **Merge** newly discovered formats non-destructively while preserving human-curated labels and schemas.
- **Measure honest corpus coverage:** Under `rom-cartography-v19` (including Wave 17's `+139.43 MiB` pure format additions), `gbakit` achieves **`60.662%` honest accounted** bytes across the retail GBA corpus (**`46.301%` `asset_typed`**, **`37.202%` `dark_matter`**).

### Declarative Binary Schemas

`gbakit` unifies two large structured-data domains under `formatkit.schema/1`:

1. **In-ROM Game Data (`gba.data.schema`):** **49** retail-verified flagship schema packs spanning **22** titles are bundled in both `gbakit-cli` and the Browser Workbench. Any pointer table or fixed-stride record table discovered by `gbakit table scan` can also be exported as a `formatkit.schema/1` document for JSON or RFC-4180 CSV round-trip editing.
2. **Battery Saves (`save.gba-schema-v2`):** `gba-saves` embeds **1,451** battery-save definitions (**`1,449/1,451` = `99.86%`** with mapped fields, **`1,428/1,451` = `98.41%`** with `4+` fields, **`17,879`** total fields, and **`1,016`** checksummed across **`54+`** algorithms, including 34/34 live-verified Classic NES / Famicom Mini `EEPROM_V124` definitions). All **1,451/1,451** definitions pass `formatkit-schema` parity and round-trip idempotency checks.

### Safe In-ROM Write-Back and Atomic Batching

Modifying a GBA ROM safely requires handling four hardware realities: compressed size growth, `0x08000000` Wait State 0 pointers, shared 10-bit BG tilemap indices, and the 8-bit header complement checksum at `0xBD`.

`gbakit` centralizes these invariants in two mechanisms:

- **Extent Relocation (`replace_extent_in_rom`):** When a recompressed graphic, audio sample, or translated string fits inside its original slot, `gbakit` writes it in place and pads the remainder. When it grows and relocation is enabled, `gbakit` allocates aligned space in `0xFF` ROM free space and patches all verified `0x08xxxxxx` ROM pointers referencing the old offset.
- **Atomic Batch Engine (`replace_batch_with_code_mods`):** Runs **transactionally in memory** over a working ROM buffer. It combines raw hex `code_mods` (with optional `expected` byte guards), external `.ips`/`.bps` patches, and declarative asset `replacements`; validates all edits, `expected` byte guards, and byte-range collisions (including against the `0x00..0xC0` GBA header); allocates free tile slots (`--allocate`) when edited tilemap PNG cells diverge on a shared tile; and recomputes the `0xBD` header complement checksum once. If any guard or collision check fails, zero output bytes are written to disk.

### Slim Browser Workbench (`gbakit-wasm`)

The Browser Workbench compiles `gbakit-wasm` against the `gbakit` facade and core domain crates (`gba-rom`, `gba-compress`, `gba-gfx`, `gba-sound`, `gbakit-save`, `gba-saves`, `gba-patches`, plus the 49 bundled flagship `gba.data.schema` packs) so users can inspect ROMs, play 21-engine audio, edit saves, preview PPU/tile assets, and apply patches locally in the browser with zero server uploads.

The **`-46%`** slim WASM reduction (`9.68 MiB → 5.25 MiB` raw / `2.63 MiB` gzipped) comes from two build-time optimizations rather than dropping core functionality:

1. **Build-time save registry compression:** `crates/gbakit-saves/build.rs` raw-DEFLATE compresses all 1,451 embedded save definitions into a compact blob decompressed on demand.
2. **Binary size optimization:** `wasm-pack` runs `wasm-opt = ["-Oz"]` in release profile (`crates/gbakit-wasm/Cargo.toml`).

## Tradeoffs and Limitations

- **Dynamic Pointer Computation:** Automatic relocation (`--allow-relocate`) patches literal `0x08xxxxxx` ROM pointers stored in tables or literal pools. If a game computes an asset address via base-plus-offset arithmetic in Thumb/ARM code, relocation alone cannot update the code; you must either stay within the original byte capacity or include an assembly `code_mod` in `replace-batch`.
- **Heuristic vs. Verified Formats:** Tier 3 formats (135/149) enforce strict structural invariants and/or byte-identical repacking. Tier 2 formats (14/149) cover umbrella or multi-variant scanners where manual verification with `gbakit map verify` is recommended before patching.
- **Clean-Room Scope:** `gbakit` is a format toolkit, not an emulator. Live runtime verification of modified ROMs requires an external GBA emulator (such as mGBA) or real hardware.

## When to Use Asset Maps vs. Direct Offset Commands

| Criterion | Declarative Asset Map (`map` + `assets`) | Direct Offset Commands (`gfx`, `text`, `audio`) |
|---|---|---|
| **Best for** | Full-ROM translation pipelines, multi-asset mods, CI verification | Quick one-off edits at a known ROM offset |
| **Collision safety** | Automatic cross-asset and `0x00..0xC0` header collision checks (`replace-batch`) | Single-extent check only |
| **Shared-tile handling** | Built-in `tile-usage` auditing and `--allocate` slot allocation | Manual tile index management |
| **Reproducibility** | Version-controllable JSON map + batch spec + `--ips` output | Shell scripts with hardcoded hex offsets |
| **Setup cost** | Requires generating or curating a `formatkit.asset-map.v1` JSON file | Zero setup; pass `--offset` directly |

## Further Reading

- [Quickstart: Inspect and map your first GBA ROM](../getting-started/quickstart.md)
- [How to translate a GBA ROM](../guides/how-to-translate-a-rom.md)
- [How to edit and repair GBA saves](../guides/how-to-edit-and-repair-saves.md)
- [CLI Reference](../reference/cli-reference.md)
- [GBA & Preservation Glossary](../reference/glossary.md)
- [CAPABILITIES.md](../../CAPABILITIES.md) — Full list of all 149 registered formats
