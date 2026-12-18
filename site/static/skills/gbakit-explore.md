---
name: gbakit-explore
description: Tool reference for identifying GBA ROMs via the public gbakit JSON index, verifying and extracting asset maps, ripping palettes/tiles/tilemaps, scanning tables and audio, discovering/rendering soundtracks, decoding/encoding compressed streams, and tracing ARM/Thumb code with gbakit.
---

# gbakit-explore

## Public gbakit JSON Endpoints

Base URL: `https://jidoughost-tl.github.io/gbakit`

| Endpoint | Contents |
| --- | --- |
| `/data/rom-index.json` | Maps lowercase ROM SHA-256 to `slug`, `title`, `game_code`, `publisher`, `rom_size`, `save_media`, `save_def_id`, `asset_count`, `accounted_pct`, `asset_typed_pct`, `dark_matter_pct`, `rom_map_url`, `asset_map_url` |
| `/data/rom-maps/<slug>.json` | `gametl.rom-map.v1` cartography map (`summary`, `asset_kinds`, `banks`, `top_dark_islands`) |
| `/data/asset-maps/<slug>.json.gz` | Gzipped `formatkit.asset-map.v1` asset map (top-level keys: `"media"`, `"free_space"`, `"entries"`) |

## 1. Identify ROM & Fetch Maps

```bash
gbakit info game.gba --json
gbakit detect game.gba --json
gbakit checksum game.gba --check --json
SHA=$(sha256sum game.gba | awk '{print $1}')

curl -fsSL https://jidoughost-tl.github.io/gbakit/data/rom-index.json -o rom-index.json
SLUG=$(python3 -c 'import json,sys; print(json.load(open("rom-index.json"))[sys.argv[1]]["slug"])' "$SHA")

curl -fsSL "https://jidoughost-tl.github.io/gbakit/data/rom-maps/$SLUG.json" -o rom-map.json
curl -fsSL "https://jidoughost-tl.github.io/gbakit/data/asset-maps/$SLUG.json.gz" | gunzip > asset-map.json
```

- `gbakit inspect` is an alias for `gbakit info`.
- `gbakit checksum --check` exits with code `1` if the `0xBD` header complement checksum is invalid (omit `--check` for diagnostic exit `0`).
- If a ROM is not in `rom-index.json`, generate a fresh map locally with:
  ```bash
  gbakit map generate game.gba -o asset-map.json --force --json
  ```

## 2. Verify & Extract Assets

```bash
gbakit map verify game.gba asset-map.json --json
gbakit assets extract game.gba --asset-map asset-map.json -o extracted/ --force --json
```

- Use `--id ENTRY_ID -o entry.json` on `assets extract` to extract a single entry (including `gba.data.schema` tables as structured JSON).
- Use `gbakit assets export game.gba --asset-map asset-map.json -o exported/ --force --json` to export all identified/mapped assets with an `export-manifest.json`.
- Render a Markdown summary of any asset map with `gbakit map markdown asset-map.json --rom game.gba -o report.md --force`.

## 3. Rip Graphics, Render Raw Tiles & Scan Tables / Audio

```bash
# Rip detected palettes, 4bpp/8bpp tilesets, tilemaps, and sprites
gbakit gfx rip game.gba -o ripped/ --json

# Render a raw 4bpp tile slice with a palette at a known ROM offset
gbakit gfx tile4 game.gba --offset 0x10000 --palette 0x18000 -o tiles.ppm

# Audit shared vs. unique 10-bit tile references in a mapped BG tilemap
gbakit assets tile-usage game.gba asset-map.json --id title_map --json

# Split live emulator PPU dumps (96 KiB VRAM, 1 KiB PRAM, 1 KiB OAM, optional 1 KiB I/O)
# into transparent RGBA layer PNGs (composite.png, bg0.png..bg3.png, obj.png)
gbakit ppu split --vram vram.bin --pram pram.bin --oam oam.bin --io io.bin -o layers/ --force --json

# Scan Wait State 0 (0x08000000) pointer tables and fixed-stride record tables
gbakit table scan game.gba --kind all --json

# Scan ARM audio engines (M4A/Sappy, GAX, MusyX, Krawall, etc.)
gbakit audio scan game.gba --json

# Discover and render soundtracks across all 21 shipped GBA sound engines
gbakit sound list game.gba --json
gbakit sound render game.gba --track 0 -o track_000.wav --seconds 30 --fade-seconds 2 --force --json
gbakit sound render-all game.gba -o tracks/ --limit 10 --force --json

# List, decode, and encode GBA BIOS and studio compression streams (85 codecs)
gbakit compress list --json
gbakit compress decode --codec bios-lz77 game.gba --offset 0x10000 -o decoded.bin --force --json
gbakit compress encode --codec bios-lz77 decoded.bin -o encoded.lz77 --force --json
```

- `sound render` supports `--sample-rate <HZ>` (default `32768`) and channel isolation via `--mute-mask <MASK>` or `--channels <LIST>`.
- `compress list` enumerates all 85 registered `compress.*` codecs, decode/encode capabilities, and short aliases (e.g., `lz77`, `lz11`, `rle`, `huffman`, `rnc2`, `gzip`).

## 4. Trace ARM/Thumb Code & MultiBoot Payloads

```bash
gbakit analyze trace game.gba --json
gbakit analyze callgraph game.gba --json
gbakit rom multiboot game.gba --json
```

- `analyze trace` reports boot-reachable ARM/Thumb code extents from the entry vector.
- `rom multiboot` lists (or extracts with `-o out.mb.gba --index N`) embedded 256 KiB EWRAM MultiBoot payloads.
