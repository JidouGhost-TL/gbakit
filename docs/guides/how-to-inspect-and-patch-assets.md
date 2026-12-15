# How to inspect and patch GBA ROM assets

Extract and patch graphics, tilemaps, PPU layer dumps, audio samples, and structured data tables (`gba.data.schema` / `formatkit.schema/1`) with automatic BIOS recompression, pointer relocation, and BPS/IPS patch generation.

### Learning objectives

By the end of this guide, you will be able to:

1. **Inspect** GBA graphics, hardware PPU VRAM/PRAM/OAM dumps, audio engines, and ROM record tables using `gbakit gfx`, `ppu split`, `audio`, and `table`.
2. **Patch** 4bpp/8bpp tilesets, tilemaps, audio samples, and `gba.data.schema` tables back into a ROM with automatic recompression and pointer relocation.
3. **Package** any ROM modification into a standalone `.bps`, `.ips`, or `.ups` patch using `gbakit patch create`.

## Prerequisites

- `gbakit` CLI (`0.2.9+`) on your `PATH`. See the [Quickstart](../getting-started/quickstart.md) to build it.
- A GBA ROM (`mygame.gba`) and, for PPU X-Ray splitting, 96 KiB VRAM, 1 KiB PRAM, and 1 KiB OAM dumps from an emulator such as mGBA.

## 1. Split hardware PPU dumps into RGBA layer PNGs

When reverse-engineering a live screen frame from an emulator dump, split VRAM (`96 KiB`), PRAM (`1 KiB`), OAM (`1 KiB`), and optional LCD I/O registers (`1 KiB`) into separate RGBA layer PNGs (`composite.png`, `bg0.png`..`bg3.png`, and `obj.png`):

```bash
gbakit ppu split \
  --vram dump/vram.bin \
  --pram dump/pram.bin \
  --oam dump/oam.bin \
  --io dump/io.bin \
  -o layers/ --json
```

## 2. Rip and replace 4bpp/8bpp graphics and tilemaps

Rip palettes, tilesets, tilemaps, and sprites from a ROM:

```bash
gbakit gfx rip mygame.gba -o ripped_gfx/ --palettes --tilesets --tilemaps --sprites --json
```

Edit an exported PNG, then write it back to the ROM. `gbakit gfx replace` detects existing BIOS compression (`lz77-vram`, `lz77-wram`, `rle`, `huff4`, `huff8`), recompresses the edited image, and relocates the extent into `0xFF` free space with pointer patching when `--allow-relocate` is set:

```bash
gbakit gfx replace mygame.gba \
  --offset 0x1374A8 \
  --image edited_logo.png \
  --bpp 4 \
  --palette-offset 0x137488 \
  --write-palette \
  --allow-relocate \
  -o modded.gba --json
```

To replace a screenblock tilemap from a Tiled `.tmx` or raw `.scr` file:

```bash
gbakit gfx replace-map mygame.gba \
  --offset 0x200000 \
  --map edited_map.tmx \
  --palette-bank 0 \
  --allow-relocate \
  -o modded.gba --json
```

For map-driven tilemap PNG editing (including automatic free-tile allocation for shared tiles), use `gbakit assets replace`:

```bash
gbakit assets replace mygame.gba \
  --asset-map mygame.map.json \
  --id title_tilemap \
  --input edited_title.png \
  --allocate \
  --allow-relocate \
  -o modded.gba --json
```

## 3. Scan, export, and replace audio samples

Detect which of the 21 shipped GBA audio engines the ROM uses, export sequences/WAVs or a SoundFont 2 (`.sf2`) bank, and replace individual DirectSound samples from 16-bit WAV files:

```bash
# Detect audio engine, songs, and sample tables
gbakit audio scan mygame.gba --json

# Export sequences (MIDI/MOD/S3M) and 16-bit WAV samples
gbakit audio export mygame.gba -o out_audio/

# Compile a SoundFont 2 bank directly from the ROM
gbakit audio soundfont mygame.gba -o mygame.sf2 --json

# Replace a sample from a 16-bit WAV (pcm8, dpcm, pcm8-unsigned, ima-adpcm, ima-adpcm-arm)
gbakit audio replace mygame.gba \
  --offset 0x4A741C \
  --wav custom_sfx.wav \
  --codec pcm8 \
  --allow-relocate \
  -o modded.gba --json
```

## 4. Discover and patch structured data tables

Scan a ROM for Wait State 0 (`0x08000000`) pointer tables and fixed-stride record tables, then export a `formatkit.schema/1` JSON schema:

```bash
gbakit table scan mygame.gba --kind all --json
gbakit table export-schema mygame.gba --offset 0x3C0000 --count 150 --stride 28 -o stats.schema.json
```

Decode the table to JSON or RFC-4180 CSV, edit values, and patch them back:

```bash
# Decode to CSV for spreadsheet editing
gbakit schema decode mygame.gba --schema stats.schema.json --csv stats.csv --json

# Patch via --set or edited CSV
gbakit schema patch mygame.gba --schema stats.schema.json \
  --csv stats.csv \
  -o modded.gba --json
```

For ROMs with a declarative asset map containing `gba.data.schema` entries (including the 49 bundled flagship packs across 22 titles), extract and replace by entry ID:

```bash
gbakit assets extract mygame.gba --asset-map mygame.map.json --id item_table -o items.json
# Edit items.json
gbakit assets replace mygame.gba --asset-map mygame.map.json --id item_table --input items.json -o modded.gba --json
```

## 5. Package your changes as a BPS, IPS, or UPS patch

Generate a distributable patch from the original ROM to your modified ROM:

```bash
gbakit patch create mygame.gba modded.gba -o my_mod.bps --format bps
```

## Verify it worked

Verify the modified ROM's `0xBD` header checksum and confirm the patch reproduces `modded.gba` cleanly:

```bash
gbakit checksum modded.gba --json
gbakit patch apply my_mod.bps mygame.gba rebuilt.gba
cmp modded.gba rebuilt.gba && echo "Verified byte-identical rebuild"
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
| `ppu split` produces blank or misaligned BG layers | LCD I/O register dump (`--io`) was omitted, so default BG control/scroll registers were assumed. | Dump the 1 KiB I/O region (`0x04000000..0x04000400`) and pass `--io dump/io.bin`. |

## Related

- [CLI Reference: `ppu`, `gfx`, `audio`, `table`, `schema`, `assets`, `patch`](../reference/cli-reference.md)
- [How to translate a GBA ROM](./how-to-translate-a-rom.md)
- [Architecture: Declarative Asset Maps and ROM Cartography](../concepts/architecture.md)
