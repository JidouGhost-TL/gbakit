# Inspect and map your first GBA ROM with gbakit

Build the `gbakit` CLI from source, inspect a Game Boy Advance ROM's hardware header and checksum, generate a declarative asset map, and export its identified assets into a local folder.

## What you'll build

By the end of this tutorial, you will have a working `gbakit` binary, a verified `formatkit.asset-map.v1` JSON map of a GBA ROM, a Markdown coverage report, and a directory of exported ROM assets ready for inspection or editing.

**Time:** ~10 minutes  
**Difficulty:** Beginner

### Learning objectives

By the end of this tutorial, you will be able to:

1. **Build** the `gbakit` CLI from the Rust workspace and verify its version and format capabilities in under 5 minutes.
2. **Inspect** a GBA ROM's 192-byte AGB header, SDK backup tags, and `0xBD` complement checksum using `gbakit info` and `gbakit checksum`.
3. **Generate, verify, and export** a `formatkit.asset-map.v1` asset map and Markdown report for any GBA ROM using only the `gbakit` CLI.

## Prerequisites

Before starting, make sure you have:

- **Rust 1.94.1 or later** and **Cargo** installed (`rustc --version`).
- **Git** installed to clone the repository.
- A legal Game Boy Advance ROM image on disk (this tutorial refers to it as `mygame.gba`).

## Step 1: Build the gbakit CLI

Clone the repository and compile the release binary.

```bash
git clone https://github.com/JidouGhost-TL/gbakit.git
cd gbakit
cargo build --release -p gbakit-cli
```

Confirm the binary runs and reports its build identity.

```bash
./target/release/gbakit --version --json
```

You should see:

```json
{
  "schema": "formatkit.build-identity.v1",
  "tool": "gbakit",
  "version": "0.2.9",
  "formatkit_version": "0.2.3",
  "profile": "release"
}
```

For shorter commands in the remaining steps, add `./target/release` to your `PATH` (or invoke `./target/release/gbakit` directly).

```bash
export PATH="$PWD/target/release:$PATH"
```

## Step 2: Inspect the ROM header and checksum

Run `gbakit info` on your ROM to decode the 192-byte AGB header, game code, maker code, SDK backup-memory tags, and detected peripherals.

```bash
gbakit info mygame.gba
```

You should see the parsed title, 4-character game code, ROM size, header checksum status, and any detected save media tags (such as `SRAM_V113`, `FLASH1M_V103`, or `EEPROM_V124`).

Next, verify the 8-bit header complement checksum at offset `0xBD` in machine-readable JSON.

```bash
gbakit checksum mygame.gba --json
```

You should see:

```json
{
  "rom": "mygame.gba",
  "bytes": 16777216,
  "checksum_header": 161,
  "checksum_header_hex": "0xA1",
  "checksum_computed": 161,
  "checksum_computed_hex": "0xA1",
  "valid": true
}
```

## Step 3: Generate a declarative asset map

Scan the ROM and write a `formatkit.asset-map.v1` JSON file. This command runs `gbakit`'s clean-room format detectors across the cartridge and accounts for every byte range.

```bash
gbakit map generate mygame.gba -o mygame.map.json
```

Verify that every entry in the generated map matches the ROM's SHA-256 hashes, byte bounds, and codec decoders.

```bash
gbakit map verify mygame.gba mygame.map.json --json
```

You should see a JSON verification report with zero bound or hash errors.

## Step 4: Render a Markdown coverage report

Convert the JSON asset map into a human-readable Markdown report that summarizes coverage and lists every mapped asset.

```bash
gbakit map markdown mygame.map.json --rom mygame.gba -o mygame-map.md
```

Open `mygame-map.md` in any editor or Markdown viewer to browse the ROM's discovered assets, offsets, and formats.

## Step 5: Export identified assets

Use the asset map to export all identified and mapped assets (palettes, tilesets, audio, archives, and data tables) into a directory along with an `export-manifest.json` index.

```bash
gbakit assets export mygame.gba --asset-map mygame.map.json -o out_assets/
```

List the output directory to confirm the exported files and manifest.

```bash
ls out_assets/
```

You should see `export-manifest.json` alongside subdirectories or files for each exported asset entry.

## Complete example

Here is the full shell sequence from this tutorial:

```bash
#!/usr/bin/env bash
set -euo pipefail

ROM="${1:-mygame.gba}"

# 1. Build and expose gbakit on PATH
cargo build --release -p gbakit-cli
export PATH="$PWD/target/release:$PATH"

# 2. Verify CLI identity, ROM header, and 0xBD checksum
gbakit --version --json
gbakit info "$ROM"
gbakit checksum "$ROM" --json

# 3. Generate and verify a declarative asset map
gbakit map generate "$ROM" -o mygame.map.json --force
gbakit map verify "$ROM" mygame.map.json --json

# 4. Render a Markdown report and export mapped assets
gbakit map markdown mygame.map.json --rom "$ROM" -o mygame-map.md --force
gbakit assets export "$ROM" --asset-map mygame.map.json -o out_assets/ --force
```

## What you learned

By completing this tutorial, you can now:

- Build the `gbakit` CLI from source and check its FormatKit build identity.
- Inspect any GBA ROM's AGB header, backup tags, and `0xBD` complement checksum.
- Generate, verify, report on, and export a `formatkit.asset-map.v1` asset map.

## Next steps

- Ready to localize text, fonts, and tilemaps atomically? Follow [How to translate a GBA ROM](../guides/how-to-translate-a-rom.md).
- Working with `.sav` files? Follow [How to edit and repair GBA saves](../guides/how-to-edit-and-repair-saves.md).
- Want to understand how asset maps, schemas, and relocation work under the hood? Read [Architecture](../concepts/architecture.md).
- Need a specific flag or subcommand? Look it up in the [CLI Reference](../reference/cli-reference.md).
