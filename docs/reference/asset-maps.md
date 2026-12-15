# Asset Maps (`formatkit.asset-map.v1`) and Batch Replacement

Complete reference for `gbakit`'s declarative ROM asset map format (`formatkit.asset-map.v1`), extent/capacity and relocation rules, `BatchSpec` atomic replacement manifests, and `gbakit map` commands.

- **Machine-readable schemas:**
  - [formatkit.asset-map.v1.schema.json](../schemas/formatkit.asset-map.v1.schema.json)
  - [batch-spec.schema.json](../schemas/batch-spec.schema.json)
- **Implementation:** `crates/gbakit/src/asset_map.rs`, `crates/gbakit/src/replace_batch.rs`, `crates/gba-rom/src/relocate.rs`

---

## Top-Level `AssetMap` Document

All structs in `formatkit.asset-map.v1` enforce strict deserialization (`#[serde(deny_unknown_fields)]`). Unknown keys are rejected.

```json
{
  "schema": "formatkit.asset-map.v1",
  "schema_version": 1,
  "kit": "gbakit",
  "media": {
    "kind": "flat-rom",
    "fingerprint": {
      "rom_sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
    },
    "total_bytes": 16777216
  },
  "free_space": [
    {
      "offset": 15728640,
      "size": 1048576,
      "note": "trailing ROM padding"
    }
  ],
  "shared": {
    "schemas": {
      "items": {
        "schema_version": "formatkit.schema/1",
        "id": "example.items",
        "endian": "little",
        "coverage": "sparse",
        "body": { "kind": "record_table", "stride": 8, "count": { "kind": "fixed", "count": 16 }, "fields": [] }
      }
    }
  },
  "entries": []
}
```

### Root Fields

| Field | Type | Required | Description |
| --- | --- | :---: | --- |
| `schema` | `string` | ✅ | Constant `"formatkit.asset-map.v1"`. |
| `schema_version` | `u32` | ✅ | Constant `1`. |
| `kit` | `string` | ✅ | Originating toolkit identifier (`"gbakit"`). |
| `media` | `MediaDescriptor` | ✅ | Target ROM classification, cryptographic fingerprint, and byte length. |
| `free_space` | `FreeSpaceRegion[]` | ❌ | Declared safe relocation regions when a re-encoded asset grows beyond its original capacity. Defaults to `[]`. |
| `shared` | `object` | ❌ | Shared definitions referenced by entries (e.g., `shared.schemas` for `formatkit.schema/1` documents referenced via `mapping.schema_ref`). |
| `entries` | `AssetEntry[]` | ✅ | Ordered list of non-overlapping byte extents covering the ROM (`sum(entry.size) == media.total_bytes` on auto-generated maps). |

### `media` (`MediaDescriptor`)

| Field | Type | Required | Description |
| --- | --- | :---: | --- |
| `kind` | `"flat-rom" \| "filesystem-disc" \| "filesystem-rom"` | ✅ | Always `"flat-rom"` for standard GBA cartridge ROMs. |
| `fingerprint` | `MediaFingerprint` | ✅ | Neutral SHA-256 identity object (`rom_sha256`, optional `pvd_sha256`, `main_exe_sha256`). Each digest is 64 lowercase hex characters. |
| `total_bytes` | `u64` | ❌ | Exact byte length of the target ROM image. |
| `file_count` | `u64` | ❌ | File count for filesystem-backed media. |

### `free_space[]` (`FreeSpaceRegion`)

| Field | Type | Required | Description |
| --- | --- | :---: | --- |
| `offset` | `u64` | ✅ | Start ROM file offset of the free region. |
| `size` | `u64` | ✅ | Length of the free region in bytes. |
| `bank` | `u64` | ❌ | Optional bank index (unused for flat GBA ROMs). |
| `note` | `string` | ❌ | Human-readable provenance (e.g., `"trailing ROM padding"` or `"multicart pre-subrom bank padding"`). |

Auto-generation (`gbakit map generate`) automatically populates `free_space` with trailing uniform ROM padding regions `>= 64` bytes and inter-bank multi-cart padding.

---

## `entries[]` (`AssetEntry`)

Each entry describes one contiguous extent in the ROM.

| Field | Type | Required | Description |
| --- | --- | :---: | --- |
| `id` | `string` | ✅ | Unique entry identifier within the map (e.g., `"rom_header"`, `"m4a_sample_004a741c"`, `"items"`). |
| `path` | `string` | ❌ | Virtual path for filesystem-backed media. |
| `offset` | `u64` | ❌ | Zero-based ROM file offset (required for flat GBA ROM extents). |
| `lba` | `u64` | ❌ | Logical block address for disc media. |
| `size` | `u64` | ✅ | Current byte size of the extent in ROM. |
| `reserved_capacity` | `u64` | ❌ | Maximum safe in-place capacity in bytes (when larger than `size`, e.g., slack padding before the next asset). |
| `sha256` | `string` | ❌ | 64-character lowercase hex SHA-256 of `rom[offset..offset + size]`. |
| `status` | `"identified" \| "mapped" \| "opaque" \| "unknown"` | ✅ | Classification state of the extent. |
| `format_id` | `string` | ❌ | Registered FormatKit format ID (see [CAPABILITIES.md](../../CAPABILITIES.md), e.g., `"gba.rom-header"`, `"compress.bios-lz77"`, `"gba.data.schema"`). |
| `entropy` | `f64` | ❌ | Shannon entropy in bits/byte (`0.0..=8.0`, rounded to 3 decimal places). |
| `code_refs` | `string[]` | ❌ | Up to 8 Wait State 0 (`0x08xxxxxx`) reference sites found by `--with-code-refs`. |
| `references` | `PointerReference[]` | ❌ | Structured pointer/offset descriptors for automated relocation patching. |
| `mapping` | `AssetMapping` | ❌ | Declarative decode/relation/schema metadata for `mapped` or `opaque` entries. |
| `verified` | `bool` | ❌ | Whether the entry passed decoder validation during generation or verification. |

### Entry Statuses

| Status | Meaning | Preserved by `--merge`? |
| --- | --- | :---: |
| `identified` | Recognized automatically by built-in scanners (headers, audio engines, BIOS codecs, studio formats, archives, video). | Replaced by newer scanner detections unless curated |
| `mapped` | Curated entry with explicit `mapping` (tilemap/tileset/palette relations, `gba.data.schema` table, raw image/audio). | ✅ Highest priority (`250`) |
| `opaque` | Known non-asset region (`script`, `collision`, `table`, `padding`, `bytecode`, `other`). | ✅ Highest priority (`250`) |
| `unknown` | Unclassified gap emitted to maintain 100% byte accounting (`sum(size) == rom.len()`). | Recomputed around remaining gaps |

### `references[]` (`PointerReference`)

| Field | Type | Required | Description |
| --- | --- | :---: | --- |
| `at` | `u64` | ✅ | ROM file offset where the pointer value is stored. |
| `width` | `u32` | ✅ | Stored pointer width in bytes (e.g., `4` for GBA `u32` bus pointers). |
| `endian` | `"le" \| "be"` | ✅ | Byte order (`"le"` for GBA ARM7TDMI). |
| `form` | `string` | ✅ | Addressing form (e.g., `"bus-u32"` for `0x08000000 + offset`). |
| `shift` | `i64` | ❌ | Optional bit shift applied to the encoded value. |
| `add` | `i64` | ❌ | Optional constant offset added to the encoded value. |
| `bank` | `u64` | ❌ | Optional bank index. |
| `note` | `string` | ❌ | Human-readable note. |

### `mapping` (`AssetMapping`)

| Field | Type | Required | Description |
| --- | --- | :---: | --- |
| `kind` | `"raw-image" \| "raw-audio" \| "compressed" \| "exe-indexed" \| "companion" \| "opaque" \| "schema"` | ✅ | Mapping strategy for the entry. |
| `schema_ref` | `string` | ❌ | Key inside root `shared.schemas` resolving to a `formatkit.schema/1` document (used with `kind: "schema"` or `format_id: "gba.data.schema"`). |
| `params` | `object` | ❌ | Format-specific parameters (e.g., `width`, `height`, `bpp`, `free_tiles`, or inline `schema` object for `gba.data.schema`). |
| `paired_with` | `string \| string[]` | ❌ | Legacy companion entry ID(s). Prefer `relations`. |
| `relations` | `Record<string, string \| string[]>` | ❌ | Named links to companion entries, such as `{"tiles": "bg_tiles", "palette": "bg_pal"}`. |
| `inner_format` | `string` | ❌ | Payload format inside a compressed stream (e.g., `"gfx.gba-tiles-4bpp"`, `"gfx.gba-tilemap"`). |
| `opaque_class` | `"script" \| "collision" \| "table" \| "padding" \| "bytecode" \| "other"` | ❌ | Sub-classification when `kind` is `"opaque"`. |
| `evidence` | `string` | ❌ | Provenance string explaining how the entry was identified. |

#### `shared.schemas` and `schema_ref` Resolution

For structured binary tables (`format_id: "gba.data.schema"`), `gbakit` resolves schemas in two ways:
1. **Shared reference:** Set `mapping.kind: "schema"` (or `"exe-indexed"`) and `mapping.schema_ref: "<key>"`, and define the `formatkit.schema/1` document under `shared.schemas["<key>"]`.
2. **Inline schema:** Embed the `formatkit.schema/1` document directly in `mapping.params.schema`.

#### `free_tiles` Parameter for Tilemap `--allocate`

On a tileset entry referenced by a tilemap's `mapping.relations.tiles`, `mapping.params.free_tiles` declares spare tile indices available for `gbakit assets replace --allocate` / `replace-batch --allocate`. Accepted element forms:
- Single integer: `120`
- Range object: `{"first": 120, "count": 16}`
- Pair array: `[120, 16]`

Consumed tile indices are automatically removed and coalesced back into `{"first", "count"}` ranges when `--map-out` is written.

---

## Extent, Capacity, and Relocation Rules

`gbakit` writes replaced extents through `gba_rom::replace_extent_in_rom` (`crates/gba-rom/src/relocate.rs`):

1. **Header Protection:** Offsets `< 0xC0` (the 192-byte AGB cartridge header) are refused. ROM length is never grown implicitly (use `gbakit rom expand` first if more free space is needed).
2. **In-Place Replacement (`new_bytes.len() <= capacity`):**
   - Capacity is `entry.reserved_capacity.unwrap_or(entry.size)` (or `--capacity <N>` on standalone CLI commands).
   - Writes `new_bytes` at `entry.offset` and fills any slack bytes (`capacity - new_bytes.len()`) with `pad_byte` (default `0xFF`).
3. **Overflow Refusal (default):**
   - If `new_bytes.len() > capacity` and `--allow-relocate` is **not** set, replacement fails without modifying the ROM.
4. **Automatic Relocation (`--allow-relocate`):**
   - Searches for a 4-byte-aligned free-space run (`0xFF` preferred, then `0x00`, starting at `free_space_start`, default `0x200`, or from `free_space[]`).
   - Writes `new_bytes` to the new offset and optionally clears the vacated slot with `pad_byte`.
   - Rewrites 4-byte-aligned Wait State 0 bus pointers (`0x08000000 + old_offset` → `0x08000000 + new_offset`) across the ROM (or at explicit `references[]` offsets).
   - **Limitation:** Dynamic base-plus-offset pointer arithmetic computed in ARM/Thumb instructions cannot be rewritten by literal pointer scanning; keep the asset within `capacity` or pair the build with a `code_mod`.

---

## `BatchSpec` Atomic Replacement Manifest

`gbakit assets replace-batch` combines `code_mods` and declarative asset `replacements` in one atomic pass with byte-range collision detection and a single GBA header complement checksum recompute (`0xBD`) at the end.

See [batch-spec.schema.json](../schemas/batch-spec.schema.json) for the formal JSON Schema.

### Accepted Forms

1. **Bare Array Form:** A JSON array of `BatchSpecEntry` objects (`[{"id": "...", "input": "..."}]`).
2. **Wrapped Object Form:**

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
      "label": "engine-fix",
      "patch": "patches/engine_fix.bps"
    }
  ],
  "replacements": [
    {
      "id": "title_tilemap",
      "input": "art/title_en.png"
    },
    {
      "id": "items",
      "from": "tables/items_en.json"
    }
  ]
}
```

### Wrapped Object Fields

| Field | Type | Default | Description |
| --- | --- | --- | --- |
| `replacements` | `BatchSpecEntry[]` | `[]` | Asset replacements (`id` + `input`, alias `from`). At least one of `replacements` or `code_mods` must be non-empty. |
| `code_mods` | `CodeModSpec[]` | `[]` | Code modifications (aliases: `patches`, `hunks`). |
| `order` | `"code-mods-first" \| "replacements-first"` | `"code-mods-first"` | Execution order when both `code_mods` and `replacements` are present. |
| `allow_overlap` | `bool` | `false` | Permit overlapping byte writes between `code_mods`, `replacements`, and the GBA header (`0x00..0xC0`). |

### `CodeModSpec` Variants

| Variant | Fields | Description |
| --- | --- | --- |
| **Raw hunk** | `offset` (`u64` or `"0x..."`), `bytes` (hex string or `u8[]`), optional `expected` (hex string or `u8[]`), optional `label` (alias `name`) | Writes raw bytes at `offset`. If `expected` is provided, verifies exact base ROM bytes before writing. Hex strings ignore whitespace, commas, underscores, and `0x` prefixes. |
| **External patch** | `patch` (`string`), optional `label` (alias `name`) | Applies an `.ips` or `.bps` file (format auto-detected by magic header) and splices its changed spans into the working ROM. |

### Path Resolution Rule

All relative paths in `replacements[].input` (`from`) and `code_mods[].patch` are resolved relative to the **`spec.json` file's parent directory**, not the shell's current working directory.

---

## `gbakit map` Commands

```sh
# Auto-generate a 100% byte-accounted map
gbakit map generate game.gba -o game.map.json [--with-code-refs] [--force] [--json]

# Non-destructive merge (preserves curated mapped/opaque entries, free_space, shared, references)
gbakit map generate game.gba --merge game.map.json -o game.map.json --force

# Verify fingerprint, bounds, SHA-256 digests, and test-decode mapped/identified entries
gbakit map verify game.gba game.map.json [--json]

# Render a wiki-ready Markdown coverage report
gbakit map markdown game.map.json [--rom game.gba] [-o game.map.md] [--force] [--json]
```

## See Also

- [CLI Reference](./cli-reference.md)
- [How to translate a GBA ROM](../guides/how-to-translate-a-rom.md)
- [How to inspect and patch GBA ROM assets](../guides/how-to-inspect-and-patch-assets.md)
- [CAPABILITIES.md](../../CAPABILITIES.md)
