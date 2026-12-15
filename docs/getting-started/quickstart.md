# Inspect and map your first GBA ROM with gbakit

Build the `gbakit` CLI from source, inspect a Game Boy Advance ROM's hardware header and checksum, generate a declarative asset map, and export its identified assets into a local folder.

> **Zero-Install Option:** Want to inspect a ROM, browse graphics/audio, or edit a `.sav` file without installing Rust? Open the **[Offline GBA Browser Workbench](https://jidoughost-tl.github.io/gbakit/workbench/)** (100% local WebAssembly, 0 bytes uploaded). If you want the CLI without compiling from source, check **[GitHub Releases](https://github.com/JidouGhost-TL/gbakit/releases)** for prebuilt binaries when published.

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

New to GBA hardware terms like `AGB header`, `0xBD checksum`, or `BGR555`? Keep the [GBA & Preservation Glossary](../reference/glossary.md) handy.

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

Expected output:

```json
{
  "schema": "formatkit.build-identity.v1",
  "tool": "gbakit",
  "version": "0.2.9",
  "formatkit_version": "0.2.3",
  "profile": "release"
}
```

Add `./target/release` to your `PATH` for shorter commands in the remaining steps (or invoke `./target/release/gbakit` directly).

**Linux / macOS (bash/zsh):**

```bash
export PATH="$PWD/target/release:$PATH"
```

**Windows (PowerShell):**

```powershell
$env:PATH = "$PWD\target\release;$env:PATH"
```

## Step 2: Inspect the ROM header and checksum

Run `gbakit info` on your ROM to decode the 192-byte AGB header, 4-character game code, maker code, SDK backup-memory tags, and detected peripherals.

```bash
gbakit info mygame.gba
```

You should see the parsed title, 4-character game code, ROM size, header checksum status, and any detected save media tags (such as `SRAM_V113`, `FLASH1M_V103`, or `EEPROM_V124`).

Next, verify the 8-bit header complement checksum at offset `0xBD` in machine-readable JSON.

```bash
gbakit checksum mygame.gba --json
```

Expected output:

```json
{
  "rom": "mygame.gba",
  "bytes": 16777216,
  "checksum_header": 161,
  "checksum_header_hex": "0xA1",
  "checksum_computed": 161,
  "checksum_computed_hex": "0xA1",
  "valid": true,
  "fixed": false
}
```

## Step 3: Generate a declarative asset map

Scan the ROM and write a `formatkit.asset-map.v1` JSON file. This command runs `gbakit`'s clean-room format detectors across the cartridge, maps every detected format extent, and marks remaining gaps explicitly (zero silent omissions).

```bash
gbakit map generate mygame.gba -o mygame.map.json
```

> **Overwrite safety (`--force`):** By default, `gbakit` refuses to overwrite existing output files or non-empty directories (exiting with code `2`). Pass `--force` whenever you want to re-run a command over an existing output path.

Each entry in `mygame.map.json` records an exact byte extent, format ID, status, and SHA-256 hash:

```json
{
  "id": "rom_header",
  "offset": 0,
  "size": 192,
  "sha256": "8f3a...c21e",
  "status": "identified",
  "format_id": "gba.rom-header",
  "verified": true
}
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

Expected output (exact filenames vary by ROM):

```text
export-manifest.json
audio_m4a_0001.bin
gfx_lz77_0001.png
palette_0001.pal
```

## Complete example

Here is the full shell sequence from this tutorial (using `--force` so it is safe to re-run):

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

- **Quick wins:** Unlock a hidden developer menu (`gbakit patch debug-menu mygame.gba -o mygame-debug.gba`, or omit `-o` to default to `mygame.debug.gba`), rip sprites/palettes (`gbakit gfx rip mygame.gba -o out_gfx/`), or export music/SoundFonts (`gbakit audio export mygame.gba -o out_audio/`).
- **Translate a ROM:** Follow [How to translate a GBA ROM](../guides/how-to-translate-a-rom.md).
- **Edit or repair saves:** Follow [How to edit and repair GBA saves](../guides/how-to-edit-and-repair-saves.md).
- **Inspect and patch individual assets:** Follow [How to inspect and patch GBA ROM assets](../guides/how-to-inspect-and-patch-assets.md).
- **Understand the design:** Read [Architecture: How gbakit Works](../concepts/architecture.md) or browse the [CLI Reference](../reference/cli-reference.md).
