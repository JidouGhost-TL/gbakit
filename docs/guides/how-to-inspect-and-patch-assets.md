# How to inspect and patch GBA ROM assets

Discover asset offsets in a GBA ROM, rip and replace 4bpp/8bpp graphics, audio samples, and structured data tables (`gba.data.schema` / `formatkit.schema/1`), split optional emulator PPU memory dumps, and package your changes as a BPS/IPS patch.

### Learning objectives

By the end of this guide, you will be able to:

1. **Discover** ROM asset offsets, palettes, audio engines, and record tables using `gbakit map generate`, `gfx rip`, `audio scan`, and `table scan`.
2. **Patch** 4bpp/8bpp tilesets, tilemaps, audio samples, and `gba.data.schema` tables back into a ROM with automatic recompression and pointer relocation.
3. **Split** optional mGBA hardware PPU memory dumps (`ppu split`) and **package** ROM edits into a standalone `.bps`, `.ips`, or `.ups` patch using `gbakit patch create`.

## Prerequisites

- `gbakit` CLI (`0.2.9+`) on your `PATH`. See the [Quickstart](../getting-started/quickstart.md) to build it.
- A legal GBA ROM (`mygame.gba`).

## Which command should I use?

| Goal | Command | Best for |
| --- | --- | --- |
| Export or replace mapped assets by ID | `gbakit assets export` / `assets replace` | Editing named tilemaps (with `--allocate` shared-tile safety) or `gba.data.schema` entries from a `formatkit.asset-map.v1` map. |
| Rip or replace raw/compressed graphics at an offset | `gbakit gfx rip` / `gfx replace` / `gfx replace-map` | Quick one-off PNG/PPM or Tiled `.tmx` edits at a known ROM `--offset` with automatic BIOS recompression. |
| Edit fixed-stride tables in a spreadsheet | `gbakit table scan` → `export-schema` → `schema decode`/`patch` | Bulk-editing stats, items, or moves via RFC-4180 CSV or `--set`. |
| Combine multiple assets + ASM `code_mods` | `gbakit assets replace-batch --spec` | Multi-asset mods and translations needing cross-asset collision checks and a single `0xBD` checksum recompute. |

---

## 1. Discover asset offsets from the ROM (no emulator required)

Before patching any graphic, sample, or table, scan the ROM to find real offsets, palette locations, strides, and asset-map IDs:

```bash
# 1. Generate an asset map (gives entry --id values, offsets, and format IDs)
gbakit map generate mygame.gba -o mygame.map.json --force

# 2. Rip graphics to PNGs + a JSON manifest (gives --offset and --palette-offset)
gbakit gfx rip mygame.gba -o ripped_gfx/ --palettes --tilesets --tilemaps --sprites --json

# 3. Scan audio engines and sample pools (gives sample --offset values)
gbakit audio scan mygame.gba --json

# 4. Scan Wait State 0 pointer tables and fixed-stride record tables (gives --offset, --count, --stride)
gbakit table scan mygame.gba --kind all --json
```

Example discovery output from `gbakit table scan --json` showing where `--offset`, `--count`, and `--stride` come from:

```json
{
  "record_tables": [
    { "offset": "0x3C0000", "count": 150, "stride": 28, "confidence": 0.97 }
  ]
}
```

Use the offsets, palette addresses, strides, and map IDs reported by these scans in the patching steps below.

---

## 2. Replace 4bpp/8bpp graphics and tilemaps

Edit an exported PNG from `ripped_gfx/`, then write it back to the ROM. `gbakit gfx replace` detects existing BIOS compression (`lz77-vram`, `lz77-wram`, `rle`, `huff4`, `huff8`), recompresses the edited image, and relocates the extent into `0xFF` free space with pointer patching when `--allow-relocate` is set:

```bash
gbakit gfx replace mygame.gba \
  --offset 0x1374A8 \
  --image edited_logo.png \
  --bpp 4 \
  --palette-offset 0x137488 \
  --write-palette \
  --allow-relocate \
  -o modded-gfx.gba --json
```

To replace a screenblock tilemap from a Tiled `.tmx` or raw `.scr` file:

```bash
gbakit gfx replace-map mygame.gba \
  --offset 0x200000 \
  --map edited_map.tmx \
  --palette-bank 0 \
  --allow-relocate \
  -o modded-map.gba --json
```

For map-driven tilemap PNG editing (including automatic free-tile allocation for shared 10-bit tile indices), use `gbakit assets replace` with an `--id` from `mygame.map.json`:

```bash
gbakit assets replace mygame.gba \
  --asset-map mygame.map.json \
  --id title_tilemap \
  --input edited_title.png \
  --allocate \
  --allow-relocate \
  -o modded-tilemap.gba --force --json
```

---

## 3. Export and replace audio samples

Export sequences/WAVs across all 21 shipped GBA audio engines, compile an M4A/Sappy ROM's instrument bank as a playable SoundFont 2 (`.sf2`), or replace an individual DirectSound sample at an `--offset` reported by `gbakit audio scan`:

```bash
# Export sequences (MIDI/MOD/S3M) and 16-bit WAV samples
gbakit audio export mygame.gba -o out_audio/

# Export an M4A / Sappy ROM's instrument bank as a SoundFont 2 (.sf2)
gbakit audio soundfont mygame.gba -o mygame.sf2 --json

# Replace a sample from a 16-bit WAV (pcm8, dpcm, pcm8-unsigned, ima-adpcm, ima-adpcm-arm)
gbakit audio replace mygame.gba \
  --offset 0x4A741C \
  --wav custom_sfx.wav \
  --codec pcm8 \
  --allow-relocate \
  -o modded-audio.gba --json
```

---

## 4. Export and patch structured data tables

Take an `--offset`, `--count`, and `--stride` from Step 1's `gbakit table scan` and export a `formatkit.schema/1` JSON schema:

```bash
gbakit table export-schema mygame.gba \
  --offset 0x3C0000 --count 150 --stride 28 \
  -o stats.schema.json
```

Decode the table to RFC-4180 CSV for spreadsheet editing, then patch the edited CSV back into the ROM. Passing both `--csv stats.csv` and `--json` writes the CSV rows to `stats.csv` and prints a structured JSON summary to `stdout`:

```bash
# Write RFC-4180 CSV to stats.csv and print JSON summary to stdout
gbakit schema decode mygame.gba --schema stats.schema.json --csv stats.csv --json

# Patch edited CSV back into a new ROM
gbakit schema patch mygame.gba --schema stats.schema.json \
  --csv stats.csv \
  -o modded-schema.gba --json
```

For ROMs with a declarative asset map containing `gba.data.schema` entries (including the 49 bundled flagship packs across 22 titles), extract and replace by entry `--id`:

```bash
gbakit assets extract mygame.gba --asset-map mygame.map.json --id item_table -o items.json --force
# Edit items.json
gbakit assets replace mygame.gba --asset-map mygame.map.json --id item_table --input items.json -o modded-items.gba --force --json
```

---

## 5. (Optional) Split emulator PPU dumps into RGBA layer PNGs

When reverse-engineering a live screen frame from an emulator, you can split raw GBA PPU memory dumps into separate RGBA layer PNGs (`composite.png`, `bg0.png`..`bg3.png`, and `obj.png`).

### Dumping PPU memory from mGBA

1. Pause the game on the target frame in **mGBA** and open **Tools → View Memory**.
2. Dump each hardware memory region to a `.bin` file:

| Region | Start Address | Size | Output file |
| --- | --- | --- | --- |
| **VRAM** (tiles & tilemaps) | `0x06000000` | `96 KiB` (`0x18000` B) | `dump/vram.bin` |
| **PRAM** (BGR555 palettes) | `0x05000000` | `1 KiB` (`0x400` B) | `dump/pram.bin` |
| **OAM** (sprites & affine) | `0x07000000` | `1 KiB` (`0x400` B) | `dump/oam.bin` |
| **LCD I/O** (mode & scroll) | `0x04000000` | `1 KiB` (`0x400` B) | `dump/io.bin` *(strongly recommended)* |

Run `gbakit ppu split` on the dumps (always pass `--io` when available so `gbakit` uses the exact BG mode, layer enables, and scroll registers):

```bash
gbakit ppu split \
  --vram dump/vram.bin \
  --pram dump/pram.bin \
  --oam dump/oam.bin \
  --io dump/io.bin \
  -o layers/ --force --json
```

---

## 6. Package your changes as a BPS, IPS, or UPS patch

Generate a distributable patch from the original ROM to your modified ROM (for example `modded-gfx.gba`; prefer `--format bps` for 32 MiB ROMs and built-in CRC-32 checks):

```bash
gbakit patch create mygame.gba modded-gfx.gba -o my_mod.bps --format bps
```

## Verify it worked

Verify the modified ROM's `0xBD` header checksum and confirm the patch reproduces `modded-gfx.gba` cleanly:

```bash
gbakit checksum modded-gfx.gba --json
gbakit patch apply my_mod.bps mygame.gba rebuilt.gba
cmp modded-gfx.gba rebuilt.gba && echo "Verified byte-identical rebuild"
```

Expected output:

```text
Verified byte-identical rebuild
```

## Troubleshooting

| Problem | Cause | Fix |
|---|---|---|
| `--compression auto: no LZ77/RLE/Huffman stream detected` | Target offset holds uncompressed raw tiles or tilemap bytes. | Pass `--compression raw --capacity <bytes>` explicitly to `gfx replace` or `gfx replace-map`. |
| `--write-palette requires --palette-offset` | `--write-palette` was set without specifying where the BGR555 palette lives in ROM. | Add `--palette-offset <hex>` matching the palette's ROM offset. |
| Relocated asset fails to appear in-game | The game computes the asset's ROM pointer dynamically instead of storing a direct `0x08xxxxxx` literal. | Keep the replacement within original slot size (omit `--allow-relocate`) or update the table/code with `assets replace-batch`. |
| `ppu split` produces blank or misaligned BG layers | LCD I/O register dump (`--io`) was omitted, so default BG control/scroll registers were assumed. | Dump the 1 KiB I/O region (`0x04000000..0x04000400`) from mGBA and pass `--io dump/io.bin`. |

## Related

- [CLI Reference: `ppu`, `gfx`, `audio`, `table`, `schema`, `assets`, `patch`](../reference/cli-reference.md)
- [GBA & Preservation Glossary](../reference/glossary.md)
- [How to translate a GBA ROM](./how-to-translate-a-rom.md)
- [Architecture: Declarative Asset Maps and ROM Cartography](../concepts/architecture.md)
