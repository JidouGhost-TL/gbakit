# gbakit CLI Reference

Complete command-line reference for `gbakit` (`0.2.9`, FormatKit `0.2.3`). Every command, subcommand, argument, exit code, and option below is verified against `gbakit --help` and `crates/gbakit-cli/src/`.

## Global Options and Contract

```bash
gbakit [OPTIONS] [COMMAND]
```

| Option | Short | Description |
|---|---|---|
| `--version` | `-V` | Print version string. Combine with `--json` to emit `formatkit.build-identity.v1`. |
| `--json` | — | Global flag forwarded to all commands. Emits deterministic JSON on `stdout` (where supported) and structured JSON error envelopes on `stderr`. |
| `--quiet` | `-q` | Suppress non-essential informational output on `stderr`. |
| `--help` | `-h` | Print help for `gbakit` or any subcommand. |

### Scope of `--json`, `--force`, and Piping

- **`--json`:** Accepted globally before or after the subcommand and always switches `stderr` errors to the JSON error envelope below. Structured JSON output is supported across inspection, mapping, asset, sound (`sound list|render|render-all`), compression (`compress list|decode|encode`), schema, save, text, graphics, and patch (`patch apply|create|debug-menu|test|list-debug-menus|classic-nes-unlock`) commands. Legacy raw-file helpers (`sound wav`, `compress decode-*`, `ereader decode/encode/render/vpk-*`) emit plain text on `stdout`.
- **`--force`:** Consistent output-safety guard enforced across file- and directory-writing commands (`checksum --fix`, `map generate`, `map markdown`, `assets export|extract|strings|replace|replace-batch`, `sound render|render-all`, `compress decode|encode`, `patch apply|create|debug-menu`, `schema patch`, `text replace|huffman-replace|camelot-replace|font-dump|font-replace|font-widths`, `gfx replace|replace-map`, `audio replace`, `ppu split`, `save trim`). Existing outputs are never overwritten unless `--force` is passed.
- **Safe piping (`BrokenPipe`):** Piping `gbakit` output into tools that close stdout early (such as `head`, `jq`, or `sed -q`) exits cleanly without a Rust panic backtrace.

### Exit Codes & JSON Error Envelope

| Exit Code | Error `code` | Meaning |
| --- | --- | --- |
| `0` | — | Success (`--help`, `--version`, passing checks, completed writes). |
| `1` | `checksum_mismatch` \| `io_error` \| `runtime_error` | Runtime, file I/O, verification, or checksum/CRC-32 mismatch error. |
| `2` | `cli_usage` | CLI usage error, invalid flag/value, or output overwrite refused without `--force`. |

When `--json` is active and an error occurs, `gbakit` writes a single-line JSON envelope to `stderr`:

```json
{"ok":false,"error":{"code":"cli_usage","message":"refusing to overwrite existing file ...","exit_code":2}}
```

---

## Core Inspection & Capabilities

### `gbakit capabilities`

Emit the code-generated `formatkit.capabilities.v1` manifest covering all 149 registered formats (see [CAPABILITIES.md](../../CAPABILITIES.md)).

```bash
gbakit capabilities [--json]
```

**`CAPABILITIES.md` Tier & Verb Legend:**
- **Tiers:** `tier 3` (135 formats) = production-verified parser/decoder/repacker; `tier 2` (14 formats) = umbrella or multi-variant scanner (verify with `gbakit map verify` before patching).
- **Verbs:** `parse` (identify headers/bounds), `decode` (export usable assets), `reproduce` (re-encode/repack binary bytes), `edit` (in-ROM or in-save write-back), `author` (create standalone format files from scratch).

### `gbakit detect`

Identify a file's format by magic bytes and structural invariants (ignores file extensions).

```bash
gbakit detect <PATH> [--json]
```

| Argument | Required | Description |
|---|---|---|
| `<PATH>` | ✅ | Path to the file to inspect. |

### `gbakit info` (alias: `gbakit inspect`)

Inspect a GBA ROM's 192-byte AGB header, complement checksum, SDK backup-memory tags, trailing padding, and detected peripherals.

```bash
gbakit info <ROM> [--json]
gbakit inspect <ROM> [--json]
```

### `gbakit checksum`

Compute, verify, or repair the GBA 8-bit header complement checksum at offset `0xBD`.

```bash
gbakit checksum <ROM> [--check] [--fix] [-o <OUTPUT>] [--force] [--json]
```

| Option | Type | Required | Default | Description |
|---|---|---|---|---|
| `<ROM>` | `path` | ✅ | — | Path to the GBA ROM image. |
| `--check` | `flag` | ❌ | `false` | CI gate (alias `--strict`): exit with code `1` (`checksum_mismatch`) if the stored `0xBD` checksum does not match the computed value. |
| `--fix` | `flag` | ❌ | `false` | Repair the header complement checksum at offset `0xBD`. |
| `-o, --output` | `path` | ❌ | — | Output path for the repaired ROM (requires `--fix`). |
| `--force` | `flag` | ❌ | `false` | Overwrite an existing file or modify `<ROM>` in place with `--fix`. |

- **Exit code note:** Without `--check`, `gbakit checksum <ROM>` exits `0` even when `"valid": false` (diagnostic mode). Pass `--check` in CI pipelines to fail with exit code `1` on an invalid `0xBD` checksum.

---

## ROM Structure, Analysis & MultiBoot

### `gbakit analyze`

Run ARM/Thumb boot reachability tracing or callgraph extraction.

```bash
gbakit analyze trace <ROM> [--json]
gbakit analyze callgraph <ROM> [--dot | --json]
```

### `gbakit rom`

Expand ROMs, scan pointer tables, or extract embedded MultiBoot payloads.

```bash
gbakit rom expand <INPUT> (--size <SPEC> | --next-pow2) -o <OUTPUT> [--fill <BYTE>] [--exact] [--json]
gbakit rom tables <ROM> [--min-entries <N>]
gbakit rom multiboot <ROM> [-o <OUT_MB>] [--index <N>] [--json]
```

| Subcommand | Key Options | Description |
|---|---|---|
| `expand` | `--size <SPEC>`, `--next-pow2`, `-o <OUTPUT>`, `--fill <0xff\|0x00\|hex\|dec>` (default `0xff`), `--exact` | Safely expand a ROM up to 32 MiB. |
| `tables` | `--min-entries <N>` (default `8`) | Scan Wait State 0 (`0x08000000`) pointer tables. |
| `multiboot` | `-o <OUT_MB>`, `--index <N>` | Scan and extract embedded 256 KiB EWRAM MultiBoot payloads. |

### `gbakit multiboot`

Serve a GBA MultiBoot payload over a serial link.

```bash
gbakit multiboot serve <PAYLOAD_MB> [--socket <PATH>] [--baud <N>] [--palette <HEX>] [--mock] [--json]
```

### `gbakit link`

Dissect GBA link-cable, RFU (`AGB-015`), or JOYBus captures, or run a virtual link bridge.

```bash
gbakit link dissect <CAPTURE_JSON_OR_JSONL> [--json] [--rfu] [--joybus]
gbakit link bridge [--listen 127.0.0.1:5000] [--players 2] [--mode multi|rfu] [--log <CAPTURE_JSONL>] [--max-transfers <N>] [--idle-timeout-ms <MS>] [--json]
```

---

## Declarative Asset Maps (`gbakit map`)

### `gbakit map generate`

Auto-generate or non-destructively merge a `formatkit.asset-map.v1` JSON map.

```bash
gbakit map generate <ROM> [-o <OUTPUT>] [--merge <MAP>] [--with-code-refs] [--force] [--json]
```

| Option | Type | Required | Default | Description |
|---|---|---|---|---|
| `<ROM>` | `path` | ✅ | — | Path to the GBA ROM image. |
| `-o, --output` | `path` | ❌ | `stdout` | Write asset map JSON to file. |
| `--merge` | `path` | ❌ | — | Preserve curated `mapped`/`opaque` entries from an existing map. |
| `--with-code-refs` | `flag` | ❌ | `false` | Scan 4-byte-aligned ROM words for `0x08xxxxxx` code/data references. |
| `--force` | `flag` | ❌ | `false` | Overwrite an existing output file. |

### `gbakit map verify`

Verify an asset map against a ROM (fingerprint, bounds, SHA-256 hashes, and test-decodes).

```bash
gbakit map verify <ROM> <MAP> [--json]
```

### `gbakit map markdown`

Render a wiki-ready Markdown report from a `formatkit.asset-map.v1` JSON file.

```bash
gbakit map markdown <MAP> [--rom <ROM>] [-o <OUTPUT>] [--force] [--json]
```

---

## Map-Driven Asset Pipeline (`gbakit assets`)

> **`assets export` vs. `assets extract`:** `assets export` dumps all identified/mapped ROM assets to a directory with an `export-manifest.json` index; `assets extract` extracts mapped assets — or a single entry via `--id` — including `gba.data.schema` tables as editable JSON.

### `gbakit assets export`

Export identified and mapped assets from a ROM using a declarative asset map, writing `export-manifest.json`.

```bash
gbakit assets export <ROM> --output <DIR> [--asset-map <MAP>] [--force] [--json]
```

### `gbakit assets extract`

Extract identified and mapped assets (including `gba.data.schema` entries as structured JSON).

```bash
gbakit assets extract <ROM> --output <OUT> [--asset-map <MAP>] [--id <ID>] [--force] [--json]
```

### `gbakit assets strings`

Split a mapped ROM entry (raw or compressed) into delimited string records in `.strings.json` format for bulk editing and round-trip re-injection via `assets replace` or `assets replace-batch`.

```bash
gbakit assets strings <ROM> <MAP> --id <ID> [--table <BUILTIN_OR_TBL>] [--terminator <HEX>] [-o <OUT_JSON>] [--force] [--json]
```

| Option | Type | Required | Default | Description |
|---|---|---|---|---|
| `<ROM>` | `path` | ✅ | — | Path to the GBA ROM image. |
| `<MAP>` | `path` | ✅ | — | Path to the `formatkit.asset-map.v1` JSON file. |
| `--id` | `string` | ✅ | — | Entry ID in the asset map to split into strings. |
| `--table` | `string\|path` | ❌ | entry table or `ascii` | Charmap preset name (e.g. `pokemon-gen3-en`) or path to a custom `.tbl` file. |
| `--terminator` | `hex` | ❌ | charmap terminator or `00` | Hex byte sequence delimiter (e.g. `00`, `FF`, `00FF`). |
| `-o, --output` | `path` | ❌ | `stdout` | Write `.strings.json` bundle to a file instead of `stdout`. |
| `--force` | `flag` | ❌ | `false` | Overwrite an existing output file. |

### `gbakit assets replace`

Replace a single mapped asset in a ROM (supports `.strings.json` bundles, `gba.data.schema` JSON, tilemap PNG/PPM with `--allocate`, or raw binary).

```bash
gbakit assets replace <ROM> --asset-map <MAP> --id <ID> --input <FILE> -o <OUTPUT> [--allocate] [--allow-relocate] [--force] [--json]
```

| Option | Type | Required | Default | Description |
|---|---|---|---|---|
| `--asset-map` | `path` | ✅ | — | Path to the `formatkit.asset-map.v1` JSON file. |
| `--id` | `string` | ✅ | — | Entry ID in the asset map to replace. |
| `--input` | `path` | ✅ | — | Replacement input (`.strings.json`, schema JSON, tilemap PNG/PPM, or raw binary; alias `--from`). |
| `-o, --output` | `path` | ✅ | — | Output path for the patched GBA ROM. |
| `--allocate` | `flag` | ❌ | `false` | Allocate free tile slots when edited tilemap PNG cells diverge on a shared tile. |
| `--allow-relocate` | `flag` | ❌ | `false` | Relocate resized extents into ROM free space and patch pointers. |
| `--force` | `flag` | ❌ | `false` | Overwrite an existing output file. |

### `gbakit assets replace-batch`

Apply `code_mods` and asset `replacements` atomically with byte-range collision checks and a single `0xBD` header checksum recompute.

```bash
gbakit assets replace-batch <ROM> <MAP> --spec <SPEC> -o <OUTPUT> [--ips <IPS>] [--map-out <MAP_OUT>] [--allocate] [--allow-overlap] [--allow-relocate] [--force] [--json]
```

| Option | Type | Required | Default | Description |
|---|---|---|---|---|
| `<ROM>` | `path` | ✅ | — | Path to the base GBA ROM image. |
| `<MAP>` | `path` | ✅ | — | Path to the `formatkit.asset-map.v1` JSON file. |
| `--spec` | `path` | ✅ | — | Batch specification JSON (array or wrapped object; see [BatchSpec JSON Schema](#batchspec-json-schema)). |
| `-o, --output` | `path` | ✅ | — | Output path for the patched GBA ROM. |
| `--ips` | `path` | ❌ | — | Write an IPS patch from `<ROM>` to `<OUTPUT>`. |
| `--map-out` | `path` | ❌ | — | Write the updated `formatkit.asset-map.v1` JSON. |
| `--allocate` | `flag` | ❌ | `false` | Allocate free tile slots when edited tilemap PNG cells diverge on a shared tile. |
| `--allow-overlap` | `flag` | ❌ | `false` | Permit byte-range overlaps between `code_mods`, `replacements`, and the GBA header (`0x00..0xC0`). |
| `--allow-relocate` | `flag` | ❌ | `false` | Relocate resized extents into ROM free space. |
| `--force` | `flag` | ❌ | `false` | Overwrite existing output files. |

#### BatchSpec JSON Schema

`--spec` accepts either a bare JSON array of replacement entries or a wrapped object:

```json
{
  "order": "code-mods-first",
  "allow_overlap": false,
  "code_mods": [
    {
      "label": "optional-name",
      "offset": "0x00012340",
      "expected": "00 48 00 47",
      "bytes": "01 48 00 47"
    },
    {
      "label": "external-patch",
      "patch": "path/to/mod.ips"
    }
  ],
  "replacements": [
    {
      "id": "asset_entry_id",
      "input": "path/to/replacement.png"
    }
  ]
}
```

- `order`: `"code-mods-first"` (default) or `"replacements-first"`.
- `allow_overlap`: `boolean` (default `false`).
- `code_mods`: array of raw hunks (`offset` as integer or `"0x..."`, `bytes` as hex string or byte array, optional `expected` guard, optional `label`/`name`) and/or patch entries (`patch` path to `.ips` or `.bps`, optional `label`/`name`).
- `replacements`: array of `{ "id": "<entry_id>", "input": "<path>" }` (`"from"` accepted as an alias for `"input"`). Each replacement input can be a `.strings.json` bundle, `gba.data.schema` JSON, tilemap PNG/PPM, or raw binary.
- **Relative path resolution:** Relative `input` (or `from`) and `patch` paths resolve relative to **`spec.json`'s parent directory**, not the current working directory.

### `gbakit assets tile-usage`

Audit shared vs. unique 10-bit tile references in a GBA text BG tilemap entry.

```bash
gbakit assets tile-usage <ROM> <MAP> --id <ID> [--json]
```

---

## Schemas & Data Tables (`gbakit schema`, `gbakit table`)

### `gbakit schema`

Decode, verify, and patch binary files using `formatkit.schema/1` JSON schemas.

```bash
gbakit schema decode <INPUT> --schema <SCHEMA> [--csv <CSV>] [--json]
gbakit schema verify <INPUT> --schema <SCHEMA> [--json]
gbakit schema patch  <INPUT> --schema <SCHEMA> -o <OUTPUT> [--set <PATH=VALUE>...] [--csv <CSV>] [--force] [--json]
```

### `gbakit table`

Discover Wait State 0 pointer tables and fixed-stride record tables, and export `formatkit.schema/1` schemas.

```bash
gbakit table scan <ROM> [--kind pointer|record|all] [--min-entries <N>] [--limit <N>] [--json]
gbakit table export-schema <ROM> --offset <HEX_OR_DEC> --count <N> [--stride <BYTES>] [--kind pointer|record] [--id <SCHEMA_ID>] [-o <OUTPUT>] [--json]
```

- `scan` defaults: `--kind all`, `--min-entries` defaults to `8` (pointer) / `16` (record).
- `export-schema`: setting `--stride` infers `--kind record`; otherwise defaults to `pointer`.

---

## Battery Saves (`gbakit save`)

Covers 1,451 embedded GBA battery-save definitions across 54+ checksum algorithms.

> **Positional vs. flag forms:** `verify`, `decode`, and `fix` take `<DEF_OR_CODE>` as the **first positional argument** before `<SAVE_SAV>`. `inspect`, `set`, `export`, and `import` take the file path first and accept `--format <CODE_OR_ID>` (alias `--def`). `trim` accepts `--game <CODE>` (alias `--def`).

```bash
gbakit save probe         <FILE_SAV> [--json]
gbakit save info          <FILE_SAV> [--json]
gbakit save inspect       <SAVE_SAV> [--format <CODE_OR_ID>] [--json]
gbakit save trim          <FILE_SAV> [-o <OUT_SAV>] [--size <BYTES>] [--game <CODE>] [--force] [--json]
gbakit save verify        <DEF_OR_CODE> <SAVE_SAV>
gbakit save decode        <DEF_OR_CODE> <SAVE_SAV>
gbakit save fix           <DEF_OR_CODE> <SAVE_SAV> -o <OUT_SAV>
gbakit save set           <SAVE_SAV> <FIELD_NAME> <VALUE> [-o <OUT_SAV>] [--format <CODE_OR_ID>] [--json]
gbakit save export        <SAVE_SAV> [-o <OUT_JSON>] [--format <CODE_OR_ID>] [--json]
gbakit save import        <INPUT_JSON> [-o <OUT_SAV>] [--format <CODE_OR_ID>] [--json]
gbakit save export-schema <GAME_CODE> [-o <OUT_SCHEMA_JSON>] [--json]
```

- `--def` is accepted as an alias for `--format` (on `inspect`, `set`, `export`, `import`) and `--game` (on `trim`).
- `--target-size` is accepted as an alias for `--size` on `trim`.

---

## Text, Charmaps & VWF Fonts (`gbakit text`)

```bash
gbakit text tables [--json]
gbakit text scan            <ROM> [--table <BUILTIN_OR_TBL>] [--min-entries <N>] [--limit <N>] [--json]
gbakit text extract         <ROM> --offset <OFF> [--table <BUILTIN_OR_TBL>] [--lz77] [--max-len <N>] [--json]
gbakit text replace         <ROM> --offset <OFF> --text <STR> -o <OUT> [--table <BUILTIN_OR_TBL>] [--lz77] [--capacity <N>] [--allow-relocate] [--pad-byte <N>] [--force] [--json]
gbakit text huffman-extract <ROM> --tree <OFF> --root <OFF> --offset <OFF> [--max-len <N>] [--json]
gbakit text huffman-replace <ROM> --tree <OFF> --root <OFF> --offset <OFF> --text <STR> -o <OUT> [--capacity <N>] [--allow-relocate] [--pad-byte <N>] [--force] [--json]
gbakit text camelot-extract <ROM> --trees <OFF> [--offsets <OFF>] --offset <OFF> [--max-len <N>] [--json]
gbakit text camelot-replace <ROM> --trees <OFF> [--offsets <OFF>] --offset <OFF> --text <STR> -o <OUT> [--capacity <N>] [--allow-relocate] [--pad-byte <N>] [--force] [--json]
gbakit text font-dump       <ROM> --offset <OFF> --count <N> --width <PX> --height <PX> --bpp 1|2 -o <OUT_PNG_OR_PPM> [--lsb] [--cols <N>] [--force] [--json]
gbakit text font-replace    <ROM> --offset <OFF> --image <IN_PNG_OR_PPM> --count <N> --width <PX> --height <PX> --bpp 1|2 -o <OUT> [--lsb] [--cols <N>] [--force] [--json]
gbakit text font-widths     <ROM> --offset <OFF> --count <N> [--from-image <SHEET> --width <PX> --height <PX> [--cols <N>] [--pad <PX>] -o <OUT> [--force]] [--json]
```

Built-in charmaps: `ascii`, `pokemon-gen3-en`, `shift-jis`, `capcom-megaman-en`, `breath-of-fire-en`, `tactics-ogre-en`, `metroid-fusion-en`, `utf16-le`.

---

## Graphics & Hardware PPU (`gbakit gfx`, `gbakit ppu`)

### `gbakit gfx`

```bash
gbakit gfx rip         <ROM> [-o <OUT_DIR>] [--palettes] [--tilesets] [--tilemaps] [--sprites] [--json]
gbakit gfx tile4       <ROM> --offset <HEX> --palette <HEX> -o <OUT_PPM>
gbakit gfx replace     <ROM> --offset <OFF> --image <IN_PNG_OR_PPM> -o <OUT> [--bpp 4|8] [--palette-offset <OFF>] [--write-palette] [--compression auto|raw|lz77-vram|lz77-wram|rle|huff4|huff8] [--capacity <BYTES>] [--allow-relocate] [--pad-byte <N>] [--force] [--json]
gbakit gfx replace-map <ROM> --offset <OFF> --map <IN_TMX_OR_SCR> -o <OUT> [--palette-bank <0..15>] [--compression auto|raw|lz77-vram|lz77-wram|rle|huff4|huff8] [--capacity <BYTES>] [--allow-relocate] [--pad-byte <N>] [--force] [--json]
```

- `gfx replace` defaults: `--bpp 4`, `--compression auto`.
- `gfx replace-map` defaults: `--compression auto`.

### `gbakit ppu split`

Split GBA VRAM (96 KiB), PRAM (1 KiB), OAM (1 KiB), and optional LCD I/O (1 KiB) dumps into `composite.png`, `bg0.png`..`bg3.png`, and `obj.png`.

```bash
gbakit ppu split --vram <VRAM> --pram <PRAM> --oam <OAM> [--io <IO>] -o <OUT_DIR> [--force] [--json]
```

---

## Audio, Video, Compression, Archives & e-Reader

> **`gbakit audio` vs. `gbakit sound`:** `gbakit audio` exports raw sequences/sample pools, compiles `.sf2` SoundFonts, and replaces ROM samples; `gbakit sound` discovers tracks across all 21 shipped GBA sound engines and renders tracks directly to PCM WAV (`sound list`, `sound render`, `sound render-all`), plus legacy low-level `wav` and `m4a` helpers.

### `gbakit audio`

```bash
gbakit audio scan      <ROM> [--all] [--json]
gbakit audio export    <ROM> [-o <OUT_DIR>] [--song <ID>]
gbakit audio soundfont <ROM> [-o <OUT_SF2>] [--json]
gbakit audio replace   <ROM> --offset <OFF> --wav <IN_WAV> -o <OUT> [--codec pcm8|dpcm|pcm8-unsigned|ima-adpcm|ima-adpcm-arm] [--rate <HZ>] [--loop-start <SAMPLES>] [--raw-capacity <BYTES>] [--allow-relocate] [--force] [--json]
```

### `gbakit sound`

Discover and render GBA soundtracks across all 21 shipped sound engines directly to 16-bit PCM WAV (with channel mute/solo support), plus legacy single-offset `wav` and `m4a` utilities.

```bash
gbakit sound list       <ROM> [--json]
gbakit sound render     <ROM> --track <INDEX> [-o <OUT_WAV>] [--seconds <SEC>] [--fade-seconds <SEC>] [--sample-rate <HZ>] [--mute-mask <MASK> | --channels <LIST>] [--force] [--json]
gbakit sound render-all <ROM> -o <OUT_DIR> [--seconds <SEC>] [--fade-seconds <SEC>] [--sample-rate <HZ>] [--limit <N>] [--force] [--json]
gbakit sound wav        <ROM> --offset <HEX> -o <OUT_WAV>
gbakit sound m4a        <ROM> --song-header <HEX>
```

| Subcommand / Option | Default | Description |
|---|---|---|
| `sound list <ROM>` | — | Auto-detect sound engines and enumerate zero-based track indices, engine IDs, names, channel counts, and offsets. |
| `sound render --track <N>` | `-o track_<NNN>.wav` | Render a discovered track to 16-bit PCM WAV. `--seconds` (`30`), `--fade-seconds` (`2`), `--sample-rate` (`32768`). |
| `--mute-mask <MASK>` | `0` | Decimal or `0x`-prefixed bitmask (bit `N=1` mutes channel `N`; mutually exclusive with `--channels`). |
| `--channels <LIST>` | all | Comma-separated channel indices to solo/enable (e.g. `0,1,2,3`; mutually exclusive with `--mute-mask`). |
| `sound render-all -o <DIR>` | `--out-dir` alias | Batch-render discovered tracks into `<DIR>/track_<NNN>.wav` (cap with `--limit <N>`). |
| `--force` | `false` | Allow overwriting existing output WAV files. |

### `gbakit video`

Scan and export ActImagine Mobiclip MOC5/VXGB and SFCD video streams.

```bash
gbakit video scan   <ROM> [--json]
gbakit video export <ROM> -o <OUT_DIR> [--max-frames <N>]
```

### `gbakit compress`

List, decode, and encode GBA BIOS and studio compression streams across all **26 registered codecs** (24 bidirectional decode+encode + 2 decode-only: `compress.rfx-rar20` and `compress.eurocom-edl`), plus legacy `decode-*` aliases.

```bash
gbakit compress list   [--json]
gbakit compress decode --codec <CODEC> <INPUT> [--offset <HEX_OR_DEC>] -o <OUT_FILE> [--force] [--json]
gbakit compress encode --codec <CODEC> <INPUT> -o <OUT_FILE> [--force] [--json]

# Legacy single-codec aliases (kept for backward compatibility)
gbakit compress decode-<lz77|lz11|hudson|konami|shinen|rle|huffman|diff> <FILE> <HEX_OFFSET> <OUT_FILE>
```

| Subcommand / Option | Default | Description |
|---|---|---|
| `compress list` | — | List all 26 registered `compress.*` codecs, decode/encode capabilities, and short aliases. |
| `compress decode --codec <CODEC>` | `--offset 0` | Decode a stream from `<INPUT>` at `--offset` using any canonical `compress.*` ID or short alias (e.g. `lz77`, `lz11`, `rle`, `huffman`, `diff`, `rle-excl`, `sgga`, `at4p`, `griptonite-m3`, `griptonite-huff`, `sting-lz16`, `a2m-lzss`, `bpe`, `natsume-le`, `ez00`, `nsp8`, `rnc2`, `webfoot-lz`, `camelot-lz`, `pucrunch`, `alphadream-lz`, `lz87`, `gzip`, `zlib`, `rfx-rar20`, `eurocom-edl`). |
| `compress encode --codec <CODEC>` | — | Encode raw bytes from `<INPUT>` using any of the 24 encoder-capable codecs (including variants such as `bios-lz77-vram`, `bios-huff4`, `bios-huff8`, `bios-diff8`, `bios-diff16`, `camelot-lz0`/`lz1`/`lz2`). |
| `--force` | `false` | Overwrite an existing output file. |

### `gbakit archive`

Scan, extract, repack, and replace `PACK`, `WAYFORWARD`, and `SFCD` studio archives.

```bash
gbakit archive scan    <ROM> [--json]
gbakit archive extract <ROM_OR_ARCHIVE> [--offset <OFF>] -o <OUT_DIR> [--json]
gbakit archive repack  <IN_DIR> -o <OUT_BIN> [--format pack|wayforward|sfcd] [--json]
gbakit archive replace <ROM> --offset <OFF> --input <DIR_OR_BIN> -o <OUT> [--format pack|wayforward|sfcd] [--capacity <BYTES>] [--allow-relocate] [--pad-byte <N>] [--json]
```

### `gbakit ereader`

Decode, encode, and render Nintendo GBA e-Reader DotCode strips and standalone `vpk0` streams.

```bash
gbakit ereader decode     <STRIP_RAW> -o <OUT_BIN> [--decompress]
gbakit ereader encode     <IN_BIN> -o <OUT_RAW> [--short | --long]
gbakit ereader render     <STRIP_RAW> -o <OUT_BMP_PBM_PGM> [--dpi <300|600|1200>]
gbakit ereader vpk-decode <IN_VPK> -o <OUT_BIN>
gbakit ereader vpk-encode <IN_BIN> -o <OUT_VPK> [--method <0|1>]
```

- `ereader render` default: `--dpi 300`.

---

## Patches & Cheats (`gbakit patch`, `gbakit cheat`)

### `gbakit patch`

Create, apply, and test IPS/BPS/UPS patches, 90 embedded debug-menu micro-patches, and the Classic NES / Famicom Mini Stage 2 unlocker.

```bash
gbakit patch test               <ROM> [--json]
gbakit patch list-debug-menus   [--json]
gbakit patch debug-menu         <ROM> [-o <OUT_GBA>] [--force] [--json]
gbakit patch classic-nes-unlock <ROM> -o <OUT_IPS_OR_GBA> [--ips] [--mirror-only] [--json]
gbakit patch apply              <PATCH> <INPUT> <NEW_OUTPUT> [--force] [--json]
gbakit patch create             <ORIG> <MODIFIED> -o <OUT_PATCH> [--format bps|ups|ips] [--force] [--json]
```

- `patch debug-menu`: When `-o` is omitted, writes to `<ROM>.debug.gba` (replacing the `.gba` extension with `.debug.gba`). Supports `--force` and `--json`.
- `patch apply` / `patch create`: Support `--force` (refusing to overwrite an existing output without it) and `--json` for structured machine-readable summaries. `patch apply` fails with exit code `1` on CRC-32 or bounds mismatch.

### `gbakit cheat`

List and verify 193 live-verified retail button-combo cheats (zero ROM patching required).

```bash
gbakit cheat list   [--json]
gbakit cheat verify <GAME_CODE> [--json]
```

---

## See Also

- [Quickstart: Inspect and map your first GBA ROM](../getting-started/quickstart.md)
- [How to translate a GBA ROM](../guides/how-to-translate-a-rom.md)
- [How to edit and repair GBA saves](../guides/how-to-edit-and-repair-saves.md)
- [How to inspect and patch GBA ROM assets](../guides/how-to-inspect-and-patch-assets.md)
- [Architecture: How gbakit Works](../concepts/architecture.md)
- [GBA & Preservation Glossary](./glossary.md)
