---
name: gbakit-translate
description: Tool reference for extracting GBA text, tables, and graphics with gbakit, translating baked-in graphic text with img-tl, patching text/schema/graphics back into a ROM with optional relocation, and round-trip verifying BPS/IPS patches.
---

# gbakit-translate

## Tools

- `gbakit` (`v0.3.2+`)
- `img-tl` (`>= 0.1.1`; `pip install img-tl` for offline deterministic rendering, or `pip install "img-tl[gemini]"` for optional Gemini detection/redraw)

## 1. Identify ROM, Fetch Asset Map & Extract

```bash
gbakit info game.gba --json
SHA=$(sha256sum game.gba | awk '{print $1}')

curl -fsSL https://jidoughost-tl.github.io/gbakit/data/rom-index.json -o rom-index.json
SLUG=$(python3 -c 'import json,sys; print(json.load(open("rom-index.json"))[sys.argv[1]]["slug"])' "$SHA")

curl -fsSL "https://jidoughost-tl.github.io/gbakit/data/asset-maps/$SLUG.json.gz" | gunzip > asset-map.json
gbakit map verify game.gba asset-map.json --json
gbakit assets extract game.gba --asset-map asset-map.json -o extracted/ --force --json
```

- Public `asset-map.json` (`formatkit.asset-map.v1`) stores asset entries in top-level `"entries"` and trailing/unused regions in `"free_space"`.
- If a ROM needs extra room for expanded text or graphics, expand safely to the next power of 2 (up to 32 MiB) first:
  ```bash
  gbakit rom expand game.gba --next-pow2 -o work.gba --json
  ```

## 2. Edit Text Scripts, `.strings.json` Bundles & VWF Fonts

### Bulk String Extraction & Re-Insertion (`assets strings` + `.strings.json`)

For mapped text entries in `asset-map.json` (raw or compressed), split delimited records into a `.strings.json` bundle, edit the `"text"` fields, and re-insert via `assets replace` or `assets replace-batch`:

```bash
# Split a mapped ROM entry into delimited string records (.strings.json)
gbakit assets strings game.gba asset-map.json --id dialogue_block \
  --table ascii --terminator 00 -o dialogue.strings.json --force --json

# Re-insert edited .strings.json directly (or include it in a replace-batch spec)
gbakit assets replace game.gba --asset-map asset-map.json --id dialogue_block \
  --input dialogue.strings.json -o patched.gba --allow-relocate --force --json
```

- `--table` accepts any built-in charmap name (e.g. `ascii`, `pokemon-gen3-en`, `shift-jis`) or a custom `.tbl` file (defaults to the entry's table or `ascii`).
- `--terminator` accepts a hex byte sequence (e.g. `00`, `FF`, `00FF`; defaults to the charmap terminator or `00`).

### Charmap, LZ77, Huffman & Camelot Scripts

```bash
# List built-in charmaps and scan for text pointer tables
gbakit text tables --json
gbakit text scan game.gba --table shift-jis --json

# Extract and replace a string (pass --lz77 for BIOS LZ77-compressed blocks)
gbakit text extract game.gba --offset 0x120000 --table shift-jis --json
gbakit text replace game.gba --offset 0x120000 --text "NEW GAME" \
  --table shift-jis --allow-relocate -o patched.gba --json
```

- For Huffman-encoded scripts: `gbakit text huffman-extract` / `huffman-replace` (`--tree`, `--root`, `--offset`, `--allow-relocate`).
- For Camelot dual-tree scripts: `gbakit text camelot-extract` / `camelot-replace` (`--trees`, `--offsets`, `--offset`, `--allow-relocate`).
- Dump and re-import 1bpp/2bpp bitmap fonts and variable-width tables:
  ```bash
  gbakit text font-dump game.gba --offset 0x200000 --count 128 --width 8 --height 12 --bpp 1 -o font.png --json
  gbakit text font-replace game.gba --offset 0x200000 --image edited/font.png --count 128 --width 8 --height 12 --bpp 1 -o patched.gba --json
  gbakit text font-widths game.gba --offset 0x208000 --count 128 --from-image edited/font.png --width 8 --height 12 --pad 1 -o patched.gba --json
  ```

## 3. Edit Structured Data Tables (`gba.data.schema` / `formatkit.schema/1`)

```bash
# Discover pointer or fixed-stride record tables and export a schema
gbakit table scan game.gba --kind all --json
gbakit table export-schema game.gba --offset 0x80000 --count 64 --stride 16 -o items.schema.json

# Decode to RFC-4180 CSV, edit the CSV, and patch back cleanly
gbakit schema decode game.gba --schema items.schema.json --csv items.csv --json
gbakit schema patch game.gba --schema items.schema.json --csv items.edited.csv -o patched.gba --json

# Or extract/replace a mapped gba.data.schema entry directly via the asset map
gbakit assets extract game.gba --asset-map asset-map.json --id item_table -o item_table.json --force --json
gbakit assets replace game.gba --asset-map asset-map.json --id item_table \
  --input item_table.edited.json -o patched.gba --allow-relocate --force --json
```

## 4. Translate Graphic Assets with `img-tl`

Rip candidate palettes, tilesets, tilemaps, and sprites:

```bash
gbakit gfx rip game.gba -o ripped/ --json
```

Use `img-tl` to erase and re-render baked-in text while preserving exact pixel dimensions and leaving all pixels outside declared regions bit-for-bit identical.

### Offline Deterministic Rendering (`pip install img-tl`)

Create a sibling `<stem>.tl.json` beside `<stem>.png` (matching basename; every region requires `"jp"` even when providing `"en"` directly). Sample exact `#RRGGBB` colors from the ripped PNG, set `"crisp": true` for 1-bit pixel edges, and use `"erase_method": "clear"` + `"alpha_policy": "replace"` for transparent sprite/UI text:

```json
{
  "image": "menu.png",
  "regions": [
    {
      "id": "start",
      "box": [16, 12, 96, 20],
      "jp": "はじめから",
      "en": "NEW GAME",
      "method": "render",
      "erase_method": "solid",
      "erase_color": "#000000",
      "fill": "#FFFFFF",
      "align": "center",
      "fit": "shrink",
      "crisp": true
    }
  ]
}
```

Key sidecar fields:
- `box`: `[x, y, w, h]` (`w > 0`, `h > 0`).
- `erase_method`: `"solid"` (uses `erase_color` or perimeter median), `"edge-fill"`, `"clear"` (transparent plate), or `"nano"` (generative).
- `alpha_policy`: `"preserve"` (default) or `"replace"` (required for transparent text sprites).
- `fit`: `"clip"` or `"shrink"` (steps `font_px` down to 5px floor until text fits).
- `crisp`: `true` disables antialiasing for pixel-art output.

Run `img-tl`:

```bash
img-tl run ripped/menu.tl.json -o edited/ --verify --json
img-tl auto-style ripped/menu.tl.json --plate-erase solid
img-tl run-dir ripped/ -r -o edited/ --verify --json
img-tl review-sheet ripped/ -r --output-dir edited/ -o review.html
```

### Optional Generative Logos / Detection (`pip install "img-tl[gemini]"`)

```bash
img-tl detect ripped/title.png --write-sidecar --auto-style --env ~/.config/img-tl/.env
img-tl run ripped/title.tl.json --env ~/.config/img-tl/.env \
  --candidates --variations 2 -o edited/ --review takes.html --verify --json
```

- `method`: `"nano-oneshot"` or `"nano-twostep"`; `notes`: art-direction prompt string.
- Transparent logos: `"alpha_policy": "replace"`, `"backdrop": "#FF00FF"`, `"backdrop_despill": true`, `"upscale": 2`, `"crisp": true`.

## 5. Audit Tile Usage, Re-Insert Graphics & Atomic Batch Builds

```bash
# Audit shared vs. unique 10-bit tile references before editing a BG tilemap
gbakit assets tile-usage game.gba asset-map.json --id menu_map --json

# Replace a mapped tilemap PNG, allocating free tile slots when edited cells diverge on shared tiles
gbakit assets replace game.gba --asset-map asset-map.json --id menu_map --input edited/menu.png \
  -o patched.gba --allocate --allow-relocate --force --json

# Replace 4bpp or 8bpp tileset (auto-detects BIOS LZ77/RLE/raw compression)
gbakit gfx replace game.gba --offset 0x150000 --image edited/menu.png \
  --bpp 4 --compression auto --allow-relocate -o patched.gba --json

# Replace a BG screenblock tilemap (.tmx or .scr)
gbakit gfx replace-map game.gba --offset 0x160000 --map edited/menu.tmx \
  --palette-bank 0 --compression auto --allow-relocate -o patched.gba --json

# Apply code mods + multiple asset replacements atomically with collision checks
# and a single 0xBD header checksum recompute (optional --ips and --map-out)
gbakit assets replace-batch game.gba asset-map.json --spec batch.json \
  -o patched.gba --ips translation.ips --map-out asset-map.patched.json \
  --allocate --allow-relocate --force --json
```

- Pass `--write-palette` (requires `--palette-offset <hex|dec>`) on `gfx replace` to also update the paired BGR555 palette.
- Pass `--capacity N` to enforce a strict in-place byte budget without relocation.
- `batch.json` accepts either a JSON array `[{"id": "...", "input": "..."}]` or a wrapped object `{"code_mods": [...], "replacements": [...], "order": "code-mods-first", "allow_overlap": false}`. Each replacement `"input"` can be a `.strings.json` bundle, `gba.data.schema` JSON, tilemap PNG/PPM, or raw binary.
- Relative `"input"` / `"patch"` paths inside `batch.json` resolve relative to **`batch.json`'s parent directory**, not the current working directory.

## 6. Verify Checksum, Split PPU Layers & Export BPS / IPS Patch

```bash
gbakit info patched.gba --json
gbakit checksum patched.gba --check --json
# Repair GBA header complement checksum at 0xBD if modified outside replace-batch:
gbakit checksum patched.gba --fix -o patched.gba --force --json

# Inspect live emulator PPU dumps (composite.png, bg0.png..bg3.png, obj.png) for visual QA:
gbakit ppu split --vram vram.bin --pram pram.bin --oam oam.bin --io io.bin -o layers/ --force --json

# Export BPS (recommended for GBA ROMs > 16 MiB) or IPS patch and round-trip verify:
gbakit patch create game.gba patched.gba -o translation.bps --format bps --force --json
gbakit patch apply translation.bps game.gba check.gba --force --json
sha256sum patched.gba check.gba
```

- `patch apply` argument order is `<patch> <input> <new-output>`.
- Prefer `--format bps` (or `ups`) over `ips` whenever patched offsets exceed `0xFFFFFF` (16 MiB).
