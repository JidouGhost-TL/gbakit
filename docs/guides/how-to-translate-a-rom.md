# How to translate a GBA ROM

Localize text scripts, variable-width fonts, tilemap graphics, structured data tables, and assembly code mods in a single atomic build pipeline that guards against byte collisions and produces a distributable IPS patch.

> **Workflow scope:** Use `gbakit assets strings` → edit `.strings.json` → `gbakit assets replace` / `replace-batch` for bulk delimited dialogue banks (including custom `.tbl` charmaps and compressed entries). Use `gbakit text extract` / `text replace` for targeted single-offset strings (including IS/Camelot Huffman), and `gbakit table scan` → `export-schema` → `schema decode --csv` → `schema patch --csv` (or `gba.data.schema` JSON entries inside `replace-batch`) for structured data tables (items, moves, menus). Assembly/VWF hooks in `code_mods` are assembled externally (for example, with `armips` or `devkitARM`) and applied safely by `gbakit` with `expected` byte guards.

### Learning objectives

By the end of this guide, you will be able to:

1. **Extract and replace** GBA dialogue strings and 1bpp/2bpp VWF font sheets with auto-computed width tables using `gbakit text`.
2. **Audit** shared 10-bit tile references in a GBA text BG tilemap with `gbakit assets tile-usage` before editing localized graphics.
3. **Assemble** an atomic translation build combining `code_mods` and asset `replacements` via `gbakit assets replace-batch --spec`, outputting a checksum-valid ROM, updated asset map, and `.ips` patch.

## Prerequisites

- `gbakit` CLI (`0.2.9+`) on your `PATH`. See the [Quickstart](../getting-started/quickstart.md) to build it.
- A clean base GBA ROM (`base.gba`).
- A custom `.tbl` charmap file (or one of the 8 built-in charmaps listed by `gbakit text tables`).

## 1. Generate a baseline asset map with code references

Generate an asset map with `--with-code-refs` so `gbakit` records 4-byte-aligned `0x08xxxxxx` ROM pointers for safe relocation.

```bash
gbakit map generate base.gba --with-code-refs -o base.map.json
```

If you maintain a curated map with named entries (such as `title_tilemap` or `item_table`), merge it non-destructively so `gbakit` keeps your labels and schemas alongside auto-detected extents:

```bash
gbakit map generate base.gba --with-code-refs --merge curated.map.json -o base.map.json --force
```

Example `curated.map.json` defining a named tilemap and a `gba.data.schema` table:

```json
{
  "schema": "formatkit.asset-map.v1",
  "schema_version": 1,
  "kit": "gbakit",
  "media": {
    "kind": "flat-rom",
    "fingerprint": {}
  },
  "entries": [
    {
      "id": "title_tilemap",
      "offset": 2097152,
      "size": 2048,
      "status": "mapped",
      "format_id": "gfx.gba-tilemap",
      "mapping": {
        "kind": "raw-image",
        "params": { "width": 32, "height": 32 },
        "relations": { "tiles": "title_tiles", "palette": "title_pal" }
      }
    },
    {
      "id": "item_table",
      "offset": 3932160,
      "size": 4200,
      "status": "mapped",
      "format_id": "gba.data.schema",
      "mapping": {
        "kind": "schema",
        "schema_ref": "item_table_schema"
      }
    }
  ]
}
```

## 2. Scan and edit text, tables, and VWF fonts

List the built-in charmaps or pass your own `.tbl` file to scan pointer tables for dialogue strings.

```bash
# List built-in charmaps (ascii, pokemon-gen3-en, shift-jis, capcom-megaman-en, etc.)
gbakit text tables

# Scan pointer tables using a built-in or custom .tbl charmap
gbakit text scan base.gba --table custom.tbl --min-entries 10 --json

# Extract a specific string (add --lz77 if BIOS LZ77-compressed)
gbakit text extract base.gba --offset 0x1C582D --table custom.tbl --json
```

Use distinct output filenames at each step so you never overwrite your input ROM in place:

```bash
# Dump a 128-glyph 8x16 2bpp VWF font sheet to PNG
gbakit text font-dump base.gba \
  --offset 0x200000 --count 128 --width 8 --height 16 --bpp 2 \
  -o font.png

# After editing font.png, re-inject the font sheet into work-font.gba
gbakit text font-replace base.gba \
  --offset 0x200000 --image font.png --count 128 --width 8 --height 16 --bpp 2 \
  -o work-font.gba

# Auto-compute and write the updated 128-entry VWF width table from the edited PNG
gbakit text font-widths work-font.gba \
  --offset 0x633B03 --count 128 \
  --from-image font.png --width 8 --height 16 --pad 1 \
  -o work-widths.gba
```

To bulk-extract a mapped text bank (raw or compressed) into an editable `.strings.json` bundle, edit the strings in place, and re-inject via `assets replace` (or include it in `batch.json` in Step 5):

```bash
# Split a mapped ROM entry into delimited string records (.strings.json)
gbakit assets strings base.gba base.map.json \
  --id dialogue_bank --table custom.tbl --terminator 00 \
  -o edits/dialogue_en.strings.json

# After editing edits/dialogue_en.strings.json, patch a single bank directly (or put it in batch.json)
gbakit assets replace base.gba --asset-map base.map.json \
  --id dialogue_bank --input edits/dialogue_en.strings.json \
  --allow-relocate -o work-dialogue.gba --json
```

To replace a single raw, LZ77, Intelligent Systems Huffman, or Camelot Huffman string directly (with automatic pointer relocation into `0xFF` free space):

```bash
gbakit text replace work-widths.gba \
  --offset 0x1C582D --table custom.tbl \
  --text "New translated dialogue!" \
  --allow-relocate -o work-text.gba --json
```

> **Keep your ROM and asset map in sync:** If you modified the ROM in this step (especially with `--allow-relocate`), regenerate or refresh `work.map.json` against `work-text.gba` before running `tile-usage` or `replace-batch`:
> ```bash
> gbakit map generate work-text.gba --with-code-refs --merge curated.map.json -o work.map.json --force
> ```
> If you do **not** run direct Step 2 edits and instead place all edits in `batch.json`, pass `base.gba` and `base.map.json` straight through to Step 6.

## 3. Audit shared tiles before editing localized graphics

GBA text background tilemaps often reuse a single 8×8 tile index across multiple screen cells. Editing a PNG that changes only one copy of a shared tile can corrupt other cells unless `gbakit` allocates a new tile slot.

Audit a mapped tilemap entry before editing its exported PNG:

```bash
gbakit assets tile-usage work-text.gba work.map.json --id title_tilemap --json
```

Inspect the JSON report for shared vs. unique 10-bit tile indices and available free tile slots. When shared tiles are present, pass `--allocate` during replacement so `gbakit` allocates free tile slots automatically when edited cells diverge.

## 4. Expand the ROM if your translation needs free space

If relocated scripts, fonts, or graphics exceed existing `0xFF` trailing space, expand the ROM to the next power of two (up to 32 MiB) into a new output file before running your final batch build:

```bash
gbakit rom expand work-text.gba --next-pow2 -o work-expanded.gba --fill 0xff --json
gbakit map generate work-expanded.gba --with-code-refs --merge curated.map.json -o work.map.json --force
```

## 5. Author an atomic batch specification

Create a `batch.json` file that combines externally assembled `code_mods` (raw hex hunks with `expected` byte guards, or external `.ips`/`.bps` patches) and declarative asset `replacements` (edited `.strings.json` bundles, tilemap PNGs, `gba.data.schema` JSON files, or raw binaries).

> **Path resolution:** Relative `input` and `patch` paths inside `batch.json` resolve relative to **`batch.json`'s parent directory**, not your current working directory.

```json
{
  "order": "code-mods-first",
  "allow_overlap": false,
  "code_mods": [
    {
      "label": "vwf-hook",
      "offset": "0x00012340",
      "expected": "00 48 00 47",
      "bytes": "01 48 00 47"
    },
    {
      "label": "engine-asm",
      "patch": "patches/vwf_hook.ips"
    }
  ],
  "replacements": [
    {
      "id": "dialogue_bank",
      "input": "edits/dialogue_en.strings.json"
    },
    {
      "id": "title_tilemap",
      "input": "edits/title_en.png"
    },
    {
      "id": "item_table",
      "input": "edits/items_en.json"
    }
  ]
}
```

Example `edits/items_en.json` extracted via `gbakit assets extract` and edited for localization:

```json
{
  "schema": "gba.data.schema",
  "id": "item_table",
  "records": [
    { "index": 0, "name": "Potion", "price": 300 },
    { "index": 1, "name": "Antidote", "price": 100 }
  ]
}
```

## 6. Run the atomic batch build and emit a patch

Apply all code mods and asset replacements in one atomic pass. `gbakit` checks for byte-range collisions (including against the `0x00..0xC0` GBA header), allocates free tiles if `--allocate` is set, relocates resized extents if `--allow-relocate` is set, recomputes the `0xBD` header checksum once, and optionally writes an `.ips` patch and updated asset map.

```bash
gbakit assets replace-batch work-expanded.gba work.map.json \
  --spec batch.json \
  --allocate \
  --allow-relocate \
  -o translated.gba \
  --ips translation.ips \
  --map-out translated.map.json \
  --force \
  --json
```

> **32 MiB ROMs or pre-step edits:** If your working ROM already differs from `base.gba` (from Step 2 or Step 4) or exceeds 16 MiB (the IPS format ceiling), generate your final distributable patch directly from `base.gba` to `translated.gba` in BPS format:
> ```bash
> gbakit patch create base.gba translated.gba -o translation.bps --format bps
> ```

## Verify it worked

Check both the `0xBD` header complement checksum and the updated asset map against `translated.gba`.

```bash
gbakit checksum translated.gba --check --json
gbakit map verify translated.gba translated.map.json --json
```

Expected output from `gbakit checksum`:

```json
{
  "rom": "translated.gba",
  "bytes": 16777216,
  "checksum_header": 184,
  "checksum_header_hex": "0xB8",
  "checksum_computed": 184,
  "checksum_computed_hex": "0xB8",
  "valid": true,
  "fixed": false
}
```

Test your distributable patch against the clean base ROM to confirm it reproduces `translated.gba` byte-for-byte:

```bash
gbakit patch apply translation.bps base.gba rebuilt.gba
cmp translated.gba rebuilt.gba && echo "Exact match"
```

Expected output:

```text
Exact match
```

## Troubleshooting

| Problem | Cause | Fix |
|---|---|---|
| `expected` byte mismatch in `code_mods` | Base ROM region/revision does not match the expected bytes at `offset`. | Verify the base ROM SHA-256 and game code with `gbakit info base.gba`, or update `offset`/`expected` in `batch.json`. |
| Byte-range overlap error during `replace-batch` | Two `code_mods`, two `replacements`, or a mod and the GBA header (`0x00..0xC0`) touch the same bytes. | Resolve the conflicting offset in `batch.json`, or pass `--allow-overlap` only when intentional. |
| Replacement fails because new data is larger than original slot | Resized extent cannot fit in place without relocation. | Pass `--allow-relocate` (and expand the ROM with `gbakit rom expand --next-pow2` if free space is exhausted). |
| Edited tilemap PNG alters unrelated cells | Two screen cells shared the same 10-bit tile index. | Run `gbakit assets tile-usage` to inspect shared tiles, and pass `--allocate` to `replace-batch` or `assets replace`. |
| `input` or `patch` file not found in `replace-batch` | Relative paths in `batch.json` are resolved relative to `batch.json`'s parent directory, not `CWD`. | Adjust the relative paths in `batch.json` relative to the directory containing `batch.json`. |
| Hardware or emulator rejects patched ROM at boot | `0xBD` header checksum is stale after manual hex edits. | Run `gbakit checksum translated.gba --fix -o translated.gba --force`. |

## Related

- [CLI Reference: `assets`, `text`, `checksum`, `rom`](../reference/cli-reference.md)
- [How to inspect and patch ROM assets](./how-to-inspect-and-patch-assets.md)
- [GBA & Preservation Glossary](../reference/glossary.md)
- [Architecture: Safe In-ROM Write-Back and Atomic Batching](../concepts/architecture.md#safe-in-rom-write-back-and-atomic-batching)
