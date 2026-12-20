---
name: gbakit-saves
description: Tool reference for detecting, inspecting, decoding, editing, repairing checksums, exporting declarative schemas, and verifying GBA EEPROM, SRAM, and Flash save files with gbakit.
---

# gbakit-saves

## 1. Back Up Save & Resolve Definition ID

Work on a copy:

```bash
cp original.sav original.sav.bak
cp original.sav work.sav
```

Look up `save_def_id` (lowercase 4-char game code across 1,451 built-in definitions) from ROM SHA-256 via `rom-index.json`:

```bash
SHA=$(sha256sum game.gba | awk '{print $1}')
curl -fsSL https://jidoughost-tl.github.io/gbakit/data/rom-index.json -o rom-index.json
DEF=$(python3 -c 'import json,sys; print(json.load(open("rom-index.json"))[sys.argv[1]].get("save_def_id") or "")' "$SHA")
```

Or probe a save file directly when you do not have the ROM:

```bash
gbakit detect work.sav --json
gbakit save probe work.sav --json
gbakit save info work.sav --json
```

Pass the explicit `--format "$DEF"` (alias `--def`; 4-char game code such as `bpee` or `a2ae`) when reading or writing with `inspect`, `export`, `set`, or `import`, since many GBA titles share identical `512 B` / `8 KiB` EEPROM, `32 KiB` SRAM, or `64 KiB` / `128 KiB` Flash sizes.

> **Positional vs. flag argument order:** `save verify`, `save decode`, and `save fix` take `<DEF_OR_CODE>` as the **first positional argument** before `<SAVE_SAV>`. `save inspect`, `save export`, `save set`, and `save import` take the file path first and accept `--format <CODE_OR_ID>` (alias `--def`). `save trim` takes `<FILE_SAV>` first and accepts `--game <CODE>` (alias `--def`).

## 2. Inspect, Verify & Decode Save

```bash
gbakit save verify "$DEF" work.sav
gbakit save inspect work.sav --format "$DEF" --json
gbakit save decode "$DEF" work.sav > decoded.json
gbakit save export work.sav --format "$DEF" -o save.json --json
```

- `save verify` validates structural invariants and checksums (exits non-zero if checksums fail).
- `save decode` emits pretty JSON of all decoded fields directly to `stdout` (redirect to a file if needed).
- `save inspect` / `save export` lists field names, decoded values, and checksum status.

## 3. Edit Fields or Patch via Declarative Schema

Edit a single field directly (re-computes checksums automatically):

```bash
gbakit save set work.sav play_time_hours 123 --format "$DEF" -o edited.sav --json
```

Or round-trip a full JSON export:

```bash
gbakit save import save.edited.json --format "$DEF" -o edited.sav --json
```

Or export any of the 1,451 built-in save definitions to a `formatkit.schema/1` JSON schema for `schema decode` / `schema patch` / `schema verify`:

```bash
gbakit save export-schema "$DEF" -o "$DEF.schema.json"
gbakit schema decode work.sav --schema "$DEF.schema.json" --json
gbakit schema patch work.sav --schema "$DEF.schema.json" --set play_time_hours=123 -o edited.sav --json
gbakit schema verify edited.sav --schema "$DEF.schema.json" --json
```

## 4. Repair Checksums, Trim Padding & Re-Verify

```bash
gbakit save fix "$DEF" damaged.sav -o repaired.sav
gbakit save trim padded.sav --game "$DEF" -o trimmed.sav --force --json
gbakit save verify "$DEF" repaired.sav
gbakit save inspect repaired.sav --format "$DEF" --json
```

- `save fix` repairs internal save-data checksums (EEPROM/SRAM/Flash) and prints a JSON summary to `stdout`. To verify or repair a GBA ROM's 8-bit header complement checksum at `0xBD`, use `gbakit checksum game.gba --check --json` or `gbakit checksum game.gba --fix -o fixed.gba --force --json`.
