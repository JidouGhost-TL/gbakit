# How to edit and repair GBA saves

Identify unknown `.sav` files against `gbakit`'s 1,451 embedded battery-save definitions, trim emulator padding to native hardware geometry, edit decoded fields, and re-sign checksums safely.

### Learning objectives

By the end of this guide, you will be able to:

1. **Identify and normalize** loose or padded GBA `.sav` files to native hardware geometry (`EEPROM_V124`, `SRAM_V113`, `FLASH512`, `FLASH1M`) using `gbakit save probe`, `save info`, and `save trim`.
2. **Verify and edit** mapped battery-save fields with automatic checksum re-signing using `gbakit save verify`, `save set`, and `save export`/`save import`.
3. **Repair** corrupted checksums across 54+ supported GBA save algorithms using `gbakit save fix`.

## Prerequisites

- `gbakit` CLI (`0.2.9+`) on your `PATH`. See the [Quickstart](../getting-started/quickstart.md) to build it.
- A GBA battery-save file (`.sav`, `.srm`, or `.eep`). Always keep a backup copy of your original save before editing.

## 1. Identify an unknown save and inspect its geometry

Probe a loose `.sav` file against all 1,451 embedded definitions (`1,449/1,451` with mapped fields, `17,879` total fields, `1,016` checksummed across `54+` algorithms) to find matching game codes and active slots.

```bash
gbakit save probe loose.sav --json
```

Inspect its raw hardware geometry (native size, trailing `0xFF`/`0x00` padding byte, and detected media type):

```bash
gbakit save info loose.sav --json
```

If you already know the 4-character game code (for example, `BPEE` for *Pokémon Emerald* or `AHRE` for *Hamtaro: Ham-Ham Heartbreak*), inspect all decoded slots and fields directly:

```bash
gbakit save inspect loose.sav --format BPEE --json
```

## 2. Trim trailing emulator padding

Flashcarts and emulators frequently pad 512 B EEPROM or 32 KiB SRAM dumps to 64 KiB or 128 KiB. Trim trailing `0xFF`/`0x00` padding down to native hardware size before writing back to a cartridge or sharing the save:

```bash
gbakit save trim loose.sav -o clean.sav --game BPEE --json
```

To override the detected target size explicitly (for example, `8192` bytes for 64 Kbit EEPROM):

```bash
gbakit save trim loose.sav -o clean.sav --size 8192 --force --json
```

## 3. Verify checksums and decode fields

Verify all checksummed blocks in the save file:

```bash
gbakit save verify AHRE clean.sav
```

Decode all mapped fields to pretty-printed JSON:

```bash
gbakit save decode AHRE clean.sav
```

## 4. Edit fields with automatic checksum re-signing

### Option A: Edit a single field in one command

Use `gbakit save set` to update a field and automatically re-compute every affected checksum (and re-apply any reversible save transforms such as `XorKeyMask`, `DynamicRotate`, or EEPROM `rev8` block reversal).

```bash
gbakit save set clean.sav play_time_hours 123 -o edited.sav --format BPEE --json
```

### Option B: Round-trip multiple edits through JSON

Export the decoded save to JSON, edit multiple fields in your editor, and import it back with checksum re-signing:

```bash
gbakit save export clean.sav --format BPEE -o save.json
# Edit save.json in your editor
gbakit save import save.json --format BPEE -o edited.sav --json
```

### Option C: Export a `formatkit.schema/1` schema for CSV or `schema patch`

Every one of the 1,451 embedded save definitions exports cleanly to `formatkit.schema/1`:

```bash
gbakit save export-schema BPEE -o bpee.schema.json
gbakit schema patch clean.sav --schema bpee.schema.json \
  --set play_time_hours=123 \
  -o edited.sav --json
```

## 5. Repair a damaged save's checksums

If a save file was modified in a hex editor or partially corrupted and fails in-game integrity checks, recompute and write all valid checksums:

```bash
gbakit save fix AHRE damaged.sav -o repaired.sav
```

## Verify it worked

Run `gbakit save verify` on your edited or repaired save file.

```bash
gbakit save verify AHRE repaired.sav
```

Expected output:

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
| Emulator ignores `edited.sav` | Some emulators expect a fixed 128 KiB padded file or `.srm` extension. | Match the emulator's expected filename/extension, or check `save info` on a fresh save created by that emulator. |

## Related

- [CLI Reference: `save` and `schema`](../reference/cli-reference.md)
- [Architecture: Declarative Binary Schemas](../concepts/architecture.md#declarative-binary-schemas)
- [How to inspect and patch ROM assets](./how-to-inspect-and-patch-assets.md)
