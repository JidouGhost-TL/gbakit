# gbakit FormatKit Cheatsheet

Quick reference for `gbakit` **0.2.8** built on **FormatKit 0.2.3** — synchronized with [capabilities.json](capabilities.json) and [CAPABILITIES.md](CAPABILITIES.md).

## Identity & Capabilities

```bash
gbakit --version --json          # formatkit.build-identity.v1
gbakit capabilities --json       # formatkit.capabilities.v1 (132 formats: 118 Tier 3, 14 Tier 2)
gbakit detect <file> --json      # Magic/invariant format detection (ignores file extensions)
```

### Maturity Tiers (`capabilities.json`)

| Tier | Meaning | Count |
|---:|---|---:|
| **3** | Production-verified (full parse/decode/reproduce or edit/author, retail-verified and/or byte-identical repacking) | 118 |
| **2** | Partial / heuristic / multi-variant umbrella | 14 |
| **1** | Experimental / prototype | 0 |

### Coverage Summary by Category

| Category | Count | Highlights |
|---|---:|---|
| `studio` | 70 | PLT0, IS-ASC03, PIFF/RBHF, Nitro-GBA, JCG, ANP, Chunsoft SIRO/AT4P, Griptonite, Camelot, Konami KCE/KCEJ/KCEO, Vicarious Visions, Digital Eclipse, Dimps, Capcom MMBN, Broccoli, Mistic Burp, Visual Impact, Halfbrick, Torus, Brownie Brown, and more |
| `compress` | 21 | GBA BIOS (`bios-lz77`, `bios-rle`, `bios-huffman`, `bios-diff`), `yaz0-raw`, `rnc2`, `alphadream-lz`, `visual-impact-lz87`, `gzip`, `zlib`, `rfx-rar20`, `eurocom-edl`, `a2m-lzss`, `natsume-le`, `ez00`, `nsp8`, `webfoot-lz`, `camelot-lz`, `pucrunch`, `bpe`, `studio-codecs` |
| `audio` | 11 | M4A/MP2000 (`audio.m4a-sappy`), 21 ARM sound engines (`audio.arm-sound-engines`), Krawall, GAX FX, Engine SW SFX, Full Fat, Ubisoft Milan, Mobius CCSF/GSM/PCM, Stream53 |
| `text` | 6 | Charmap scripts, Huffman scripts, VWF fonts, pointer-guided ASCII/Shift-JIS tables, Crave Bible Huffman |
| `rom` | 5 | `rom.agb-header`, `rom.multiboot`, `rom.multicart`, `rom.pointer-table`, `rom.record-table` |
| `gfx` | 3 | `gfx.gba-tiles-palettes` (BGR555, 4bpp/8bpp tiles, OAM, SCR/TMX), `gfx.gif`, `gfx.jpeg-jfif` |
| `video` | 3 | `video.mobiclip` (MOC5/VXGB), `video.fvgb`, `video.svq1-gba` |
| `archive` | 3 | `archive.pack`, `archive.wayforward`, `archive.sfcd` |
| `ereader` | 2 | `ereader.dotcode` (Reed-Solomon ECC + BMP/PBM/PGM), `ereader.vpk0` |
| `patch` | 2 | `patch.ips-bps-ups` (`ips`, `bps`, `ups`), `patch.classic-nes-unlock` |
| `schema` | 2 | `schema.formatkit-v1`, `gba.data.schema` |
| `save` | 1 | `save.gba-schema-v2` (1,451 embedded definitions across `gba-save-v2`, `eeprom-512b`, `eeprom-8k`, `sram-32k`, `flash-64k`, `flash-128k`) |
| `code` | 1 | `code.arm-thumb-analysis` |
| `link` | 1 | `link.gba-protocols` (Multi-Play, MultiBoot, Normal SPI, JOYBus, AGB-015 RFU) |
| `map` | 1 | `map.asset-map-v1` (`formatkit.asset-map.v1`) |

## Core FormatKit Workflows

### 1. Declarative Asset Maps (`formatkit.asset-map.v1`)

```bash
gbakit map generate rom.gba -o map.json                    # 100% byte-accounted map
gbakit map generate rom.gba --merge map.json -o map.json   # Non-destructive merge
gbakit map verify rom.gba map.json --json                  # Bounds, SHA-256, and decode checks
gbakit map report map.json -o map.md                       # Wiki-ready Markdown report
gbakit assets export rom.gba --asset-map map.json -o out_dir/  # Map-driven asset export
```

Schema entries in `formatkit.asset-map.v1` support both `mapping.kind: "schema"` with `mapping.schema_ref` resolved against `shared.schemas` and inline `mapping.params.schema`:

```json
{
  "shared": { "schemas": { "items": { "schema_version": "formatkit.schema/1", "...": "..." } } },
  "entries": [
    {
      "id": "item_table",
      "offset": 4096,
      "size": 256,
      "status": "mapped",
      "format_id": "gba.data.schema",
      "mapping": { "kind": "schema", "schema_ref": "items" }
    }
  ]
}
```

### 2. Declarative Binary Schemas (`formatkit.schema/1` & `gba.data.schema`)

```bash
gbakit schema verify data.bin --schema schema.json --json
gbakit schema decode data.bin --schema schema.json --csv out.csv --json
gbakit schema patch data.bin --schema schema.json --set items[0].price=500 -o patched.bin
gbakit assets extract rom.gba --asset-map map.json --id item_table -o item_table.json
gbakit assets replace rom.gba --asset-map map.json --id item_table --input edits.json -o patched.gba
gbakit table scan rom.gba --json                           # Pointer & fixed-stride record tables
```

### 3. Saves (`save.gba-schema-v2` + `formatkit.schema/1`)

```bash
gbakit save inspect game.sav --json
gbakit save verify bpee game.sav
gbakit save export-schema bpee -o bpee.schema.json         # Export any of 1,451 defs to formatkit.schema/1
gbakit save set game.sav play_time_hours 123 -o fixed.sav --format bpee
gbakit save fix bpee game.sav -o fixed.sav                 # Repair checksums safely
```

### 4. Compression, Graphics, Audio, Text & Patches

```bash
gbakit compress decode-lz77 rom.gba 0x1000 out.bin
gbakit gfx rip rom.gba -o ripped/
gbakit sound wav rom.gba --offset 0x10000 -o sample.wav
gbakit patch create orig.gba mod.gba -o mod.bps --format bps
gbakit patch apply mod.bps orig.gba rebuilt.gba
```

## Global CLI Contract

- `--json`: deterministic JSON on `stdout`; structured error envelope on `stderr`.
- `-q` / `--quiet`: suppress non-essential informational output on `stderr`.
- `--force`: required to overwrite existing output files or non-empty output directories.
