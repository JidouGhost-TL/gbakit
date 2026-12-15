# How to edit and repair GBA saves

Identify unknown `.sav` files against `gbakit`'s 1,451 embedded battery-save definitions, edit decoded fields with automatic checksum re-signing, and repair damaged checksums — either in your browser with zero install or from the CLI.

### Learning objectives

By the end of this guide, you will be able to:

1. **Edit and repair** a GBA `.sav` file in under two minutes using the zero-install Offline Browser Workbench.
2. **Identify, inspect, and edit** mapped battery-save fields with automatic checksum re-signing using `gbakit save probe`, `save decode`, `save set`, and `save export`/`save import`.
3. **Repair** corrupted checksums across 54+ supported GBA save algorithms using `gbakit save fix` while preserving emulator/flashcart save geometry.

---

> **Backup & mGBA / EverDrive / Flashcart Save Size Warning:** Always keep a backup copy of your original `.sav`/`.srm`/`.eep` file before editing. Emulators (such as mGBA) and flashcarts (such as EverDrive GBA) often expect fixed `64 KiB` or `128 KiB` padded `.sav`/`.srm` files even when the original cartridge used a `512 B` EEPROM or `32 KiB` SRAM chip. The Browser Workbench preserves your save's existing file geometry on export; in the CLI, **skip `save trim`** if you plan to load the edited save directly back into the same emulator or flashcart (only run `save trim` when targeting native cartridge chip size or sharing raw dumps).

## Option 0: Edit or repair in your browser (no install)

If you just want to edit fields or fix a checksum without installing Rust or using a terminal:

1. Open the **[Offline GBA Browser Workbench](https://jidoughost-tl.github.io/gbakit/workbench/)** (runs 100% locally in WebAssembly — 0 bytes uploaded).
2. Switch to the **Save Editor** tab and drop your `.sav`, `.srm`, or `.eep` file onto the page.
3. Let the workbench auto-probe the game, or use **Search Save Definitions (Game Code or Title)** to pick your 4-character Game Code (for example, `BPEE` or `AHRE`).
4. Inspect or edit any decoded field, or click **Fix Checksums** to re-sign damaged blocks and sync mirror slots without changing field values.
5. Click **Apply Edits & Download .sav** to write your changes, recalculate all checksums/mirrors, and download the repaired file, then copy it back to your emulator or flashcart (keeping the original filename and extension).

---

## Prerequisites (CLI workflow)

- `gbakit` CLI (`0.2.9+`) on your `PATH`. See the [Quickstart](../getting-started/quickstart.md) to build it.
- A GBA battery-save file (`.sav`, `.srm`, or `.eep`). Always keep a backup copy of your original save before editing.

> **Scripting tip:** Every `gbakit save` subcommand prints human-readable output by default. Append `--json` when piping output into scripts or CI.

---

## 1. Identify an unknown save and inspect its geometry

Probe a loose `.sav` file against all 1,451 embedded definitions to find matching 4-character game codes and active slots:

```bash
gbakit save probe loose.sav
```

Inspect its raw hardware geometry (native chip size, trailing `0xFF`/`0x00` padding byte, and detected media type):

```bash
gbakit save info loose.sav
```

If you already know the 4-character game code (for example, `BPEE` for *Pokémon Emerald* or `AHRE` for *Hamtaro: Ham-Ham Heartbreak*), inspect all decoded slots and fields directly:

```bash
gbakit save inspect loose.sav --format BPEE
```

## 2. (Optional) Trim trailing emulator padding

Only run this step if you want to strip trailing `0xFF`/`0x00` emulator padding down to native hardware chip size (for example, writing to a real cartridge or sharing a raw dump):

```bash
gbakit save trim loose.sav -o clean.sav --game BPEE
```

To override the detected target size explicitly (for example, `8192` bytes for 64 Kbit EEPROM):

```bash
gbakit save trim loose.sav -o clean.sav --size 8192 --force
```

*(If you skipped trimming for mGBA or EverDrive compatibility, use your original `loose.sav` in place of `clean.sav` below.)*

## 3. Verify checksums and discover field names

> **CLI argument order note:** `save verify`, `save decode`, and `save fix` take the 4-character game code as the **first positional argument** (`<CODE> <SAVE>`). `save inspect`, `save set`, `save export`, and `save import` take the save file first and accept `--format <CODE>` (or alias `--def <CODE>`). `save trim` accepts `--game <CODE>`.

Verify all checksummed blocks in the save file:

```bash
gbakit save verify BPEE clean.sav
```

Decode the save to list every mapped field name and its current value — use these exact field names when calling `save set`:

```bash
gbakit save decode BPEE clean.sav
```

## 4. Edit fields with automatic checksum re-signing

### Option A: Edit a single field in one command

Use `gbakit save set` with a field name from `save decode`. `gbakit` updates the field, recomputes every affected checksum, synchronizes declared `CopyGroup` mirror slots, and re-applies any reversible save transforms (`XorKeyMask`, `DynamicRotate`, or EEPROM `rev8` 8-byte block reversal):

```bash
gbakit save set clean.sav play_time_hours 123 -o edited.sav --format BPEE
```

### Option B: Round-trip multiple edits through JSON

Export the decoded save to JSON, edit multiple fields in your editor, and import it back with checksum re-signing:

```bash
gbakit save export clean.sav --format BPEE -o save.json
# Edit save.json in your editor
gbakit save import save.json --format BPEE -o edited.sav
```

### Option C: Export a `formatkit.schema/1` schema for CSV or `schema patch`

Every one of the 1,451 embedded save definitions exports cleanly to `formatkit.schema/1`:

```bash
gbakit save export-schema BPEE -o bpee.schema.json
gbakit schema patch clean.sav --schema bpee.schema.json \
  --set play_time_hours=123 \
  -o edited.sav
```

## 5. Repair a damaged save's checksums

If a save file was modified in a hex editor or fails in-game checksum checks, recompute and write all declared checksums and synchronize `CopyGroup` mirror slots transactionally:

```bash
gbakit save fix AHRE damaged.sav -o repaired.sav
```

**What `save fix` does and does not do:**
- **Repairs:** Recomputes all declared checksums across 54+ algorithms, updates mirror slots (`CopyGroup`), and preserves reversible transforms (`XorKeyMask`, `DynamicRotate`, EEPROM `rev8`).
- **Refuses:** Blank `0x00`/`0xFF` files and saves with missing or broken magic headers.
- **Cannot do:** Reconstruct overwritten gameplay bytes or guarantee in-game menu acceptance if gameplay state itself is out of range.

## Verify it worked

Run `gbakit save verify` on your edited or repaired save file:

```bash
gbakit save verify AHRE repaired.sav
```

Expected output (with `--json`):

```json
{
  "game_code": "AHRE",
  "valid": true
}
```

## Troubleshooting

| Problem | Cause | Fix |
|---|---|---|
| `could not automatically detect save format` | Loose save has no unique magic or multiple games share the layout. | Pass `--format <4-char-code>` (or `--def <id>`) explicitly. |
| `save verification failed` after `save trim` | Save was trimmed below its native hardware size or contained non-padding data at the tail. | Run `gbakit save info` on the original dump and pass `--game <code>` to `save trim`. |
| Checksum still fails on hardware for Classic NES / Famicom Mini saves | Save uses `EEPROM_V124` 8-byte reversed blocks (`rev8`) and `Crc16NesGba`/`Crc16NesGbaV1`. | Always use `gbakit save set` or `gbakit save fix` with the exact game code so `gbakit` handles `rev8` reversal automatically. |
| Emulator or EverDrive ignores `edited.sav` | The emulator/flashcart expects a fixed `64 KiB`/`128 KiB` padded file or `.srm` extension. | Skip `save trim`, match the original filename/extension, or check `save info` on a fresh save created by that emulator. |

## Related

- [CLI Reference: `save` and `schema`](../reference/cli-reference.md)
- [GBA & Preservation Glossary](../reference/glossary.md)
- [Architecture: Declarative Binary Schemas](../concepts/architecture.md#declarative-binary-schemas)
- [How to inspect and patch ROM assets](./how-to-inspect-and-patch-assets.md)
