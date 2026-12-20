# Save Definitions (`gbakit-save` Schema v2)

Complete reference for declarative GBA battery-save definitions in `gbakit-save`, covering media types, `eeprom_rev8`, reversible transforms, 55 checksum algorithms, field types/constraints, copy groups, protected-range rules, and the `formatkit-schema` bridge.

- **Machine-readable schema:** [save-definition.schema.json](../schemas/save-definition.schema.json)
- **Implementation:** `crates/gbakit-save/src/lib.rs`, `crates/gbakit-save/src/schema.rs`, `crates/gbakit-saves/` (1,451 embedded definitions)

---

## Top-Level `SaveDefinition`

```json
{
  "id": "example_game",
  "game_code": "AEXM",
  "title": "Example GBA Title",
  "media": "eeprom512",
  "size_bytes": 512,
  "eeprom_rev8": true,
  "transforms": [],
  "magic_signatures": [
    { "offset": 0, "bytes": [83, 65, 86, 49], "description": "SAV1 header" }
  ],
  "checksums": [
    {
      "name": "slot0_sum16",
      "algorithm": "sum16_le",
      "covered_start": 0,
      "covered_end": 254,
      "stored_offset": 254
    }
  ],
  "fields": [
    {
      "name": "coins",
      "offset": 16,
      "size": 2,
      "type": "u16_le",
      "description": "Player coin counter",
      "constraint": { "kind": "unsigned-range", "minimum": 0, "maximum": 9999 },
      "confidence": "confirmed"
    }
  ],
  "copy_groups": [
    { "name": "coins_mirror", "fields": ["coins", "coins_backup"] }
  ]
}
```

### Root Fields

| Field | Type | Required | Default | Description |
| --- | --- | :---: | --- | --- |
| `id` | `string` | ✅ | — | Unique lowercase identifier for this save definition. |
| `game_code` | `string` | ✅ | — | 4-character AGB game code (e.g., `"BPEE"`). |
| `title` | `string` | ✅ | — | Human-readable title label. |
| `media` | `SaveMediaKind` | ✅ | — | Backing save chip type: `"sram"`, `"flash512"`, `"flash1m"`, `"eeprom512"`, `"eeprom8k"`. |
| `size_bytes` | `usize` | ✅ | — | Canonical save image size in bytes (`<= 1,048,576`, `MAX_SAVE_SIZE`). |
| `eeprom_rev8` | `bool` | ❌ | `false` | Reverse every 8-byte block between raw on-disk emulator/flashcart EEPROM dumps and logical memory order (`file_offset = (logical & !7) \| (7 - (logical & 7))`). |
| `transforms` | `SaveTransform[]` | ❌ | `[]` | Reversible byte-level transforms applied after `eeprom_rev8` on decode, and in reverse order before `eeprom_rev8` on encode. |
| `magic_signatures` | `MagicSignature[]` | ❌ | `[]` | Fixed magic byte sequences required in logical layout. |
| `checksums` | `ChecksumSpec[]` | ❌ | `[]` | Checksum specifications verified by `save verify` and recomputed by `save fix` / `save set`. |
| `fields` | `FieldSpec[]` | ❌ | `[]` | Named typed fields decoded and edited in logical layout. |
| `copy_groups` | `CopyGroup[]` | ❌ | `[]` | Groups of non-overlapping mirror/backup fields kept synchronized during edits and repairs. |

### Save Media Kinds (`SaveMediaKind`)

| Value | Default Size | Hardware Chip |
| --- | ---: | --- |
| `"eeprom512"` | `512` B | 4 Kbit serial EEPROM (`EEPROM_V111` / `EEPROM_V12x`) |
| `"eeprom8k"` | `8,192` B | 64 Kbit serial EEPROM (`EEPROM_V12x`) |
| `"sram"` | `32,768` B | 256 Kbit battery-backed SRAM / FRAM (`SRAM_V11x` / `SRAM_F_V10x`) |
| `"flash512"` | `65,536` B | 512 Kbit Flash (`FLASH_V12x` / `FLASH512_V13x`) |
| `"flash1m"` | `131,072` B | 1 Mbit bank-switched Flash (`FLASH1M_V10x`) |

---

## Byte-Order and Reversible Transforms

Raw save files are converted to logical layout before verifying magic signatures, computing checksums, or reading/writing fields, and converted back to raw layout on write:

1. **Decode (`decode_to_logical`):**
   - If `eeprom_rev8 == true`, reverse every aligned 8-byte chunk in place (`reverse_eeprom_blocks_8`).
   - Apply each entry in `transforms[]` in forward order.
2. **Encode (`encode_from_logical`):**
   - Apply each entry in `transforms[]` in **reverse** order.
   - If `eeprom_rev8 == true`, reverse every aligned 8-byte chunk in place.

### `SaveTransform` Variants (`tag = "kind"`)

| `kind` (aliases) | Fields | Behavior |
| --- | --- | --- |
| `"xor_key_mask"` (`"xor-key-mask"`) | `key_offset: usize`, `key_width: usize`, `range_start: usize`, `range_end: usize`, `skip_key: bool` (default `false`) | Self-inverse XOR of `[range_start..range_end)` with `bytes[key_offset]`. When `skip_key` is `true`, leaves `[key_offset..key_offset + key_width)` untouched. |
| `"dynamic_rotate"` (`"dynamic-rotate"`) | `shift_offset: usize`, `shift_mask: u32`, `range_start: usize`, `range_end: usize` | Reads `u32_le` at `shift_offset`, computes `shift = (word & shift_mask) % (range_end - range_start)`, and circularly rotates `[range_start..range_end)` left on decode and right on encode. |

---

## Magic Signatures (`magic_signatures[]`)

| Field | Type | Required | Description |
| --- | --- | :---: | --- |
| `offset` | `usize` | ✅ | Logical byte offset where the signature starts. |
| `bytes` | `u8[]` | ✅ | Expected exact byte sequence. |
| `description` | `string` | ❌ | Human-readable label. |

`gbakit-save` always rejects all-`0x00` and all-`0xFF` blank save buffers (`is_blank_save_buffer` / `VALIDATOR_NON_BLANK`) even if `magic_signatures` is empty.

---

## Checksums (`checksums[]`)

### `ChecksumSpec` Fields

| Field | Type | Required | Description |
| --- | --- | :---: | --- |
| `name` | `string` | ✅ | Unique checksum label. |
| `algorithm` | `ChecksumAlgorithm` | ✅ | Algorithm identifier (55 supported variants listed below). |
| `covered_start` | `usize` | ✅ | Inclusive logical start offset of the primary covered range. |
| `covered_end` | `usize` | ✅ | Exclusive logical end offset of the primary covered range. |
| `stored_offset` | `usize` | ✅ | Logical byte offset where the checksum is stored (width is 1, 2, or 4 bytes depending on `algorithm`). |
| `seed` | `u32` | ❌ | Optional initial seed / additive constant. |
| `xor_out` | `u32` | ❌ | Optional final XOR mask. |
| `exclude_ranges` | `[usize, usize][]` | ❌ | Half-open `[start, end)` ranges within covered bytes masked to `0x00` during computation (the stored checksum field itself is always zero-masked if it overlaps). |
| `extra_ranges` | `[usize, usize][]` | ❌ | Additional half-open `[start, end)` slices concatenated in order after `[covered_start..covered_end)`. |
| `xor_key` | `u8[]` | ❌ | Repeating byte key for `sum32_le_xor_key`. |

### Supported Checksum Algorithms (55 Variants)

| Width | Algorithms (`snake_case`) |
| ---: | --- |
| **1 byte** (9) | `sum8`, `sum8_inv`, `sum8_neg`, `xor8`, `sum8_pos_xor`, `sum8_desc_weighted_bytes`, `sum8_stride16`, `options_xor_byte8`, `xor8_desc_rol_mod8` |
| **2 bytes** (28) | `sum16_le`, `sum16_be`, `sum16_le_inv`, `sum16_le_words`, `sum16_be_words`, `sum16_le_neg`, `sum16_be_neg`, `sum16_be_inv`, `xor16_le`, `sum_xor16_le`, `crc16_arc`, `crc16_kermit`, `crc16_x25`, `crc16_buypass`, `crc16_xmodem`, `crc16_nes_gba`, `crc16_nes_gba_v1`, `sum16_ones_comp_le`, `crc16_xmodem_swap16`, `sum16_le_words_mask15`, `sum16_xor16_le`, `sum16_desc_weighted_bytes`, `sum16_odd_word_doubled`, `crc16_msb_a001`, `sum16_le_header8_u8_body`, `crc16_ccitt_no_feedback_inv`, `sum16_le_shift_mod4`, `sum16_le_words_inv_step` |
| **4 bytes** (18) | `sum32_le`, `sum32_be`, `sum32_le_words`, `sum32_le_neg`, `xor32_le`, `rol32_add_le`, `crc32_ieee`, `sum32_le_stride4_bytes`, `sum32_le_of_u16_le`, `fletcher32_inc1_le`, `weighted_sum32_le_words`, `crc32_bzip2`, `crc32_ieee_swap16`, `adler32_le`, `sum32_le_xor_key`, `rol3_xor32_le`, `count_nonzero_u32_le` (alias `count_non_zero_u32_le`), `crc32_msb_488781ed_swap16` (alias `crc32_msb488781ed_swap16`) |

---

## Fields (`fields[]`) and Copy Groups (`copy_groups[]`)

### `FieldSpec`

| Field | Type | Required | Description |
| --- | --- | :---: | --- |
| `name` | `string` | ✅ | Unique field identifier. |
| `offset` | `usize` | ✅ | Logical byte offset. |
| `size` | `usize` | ✅ | Field byte width. |
| `type` | `FieldType` | ✅ | `"u8"`, `"u16_le"`, `"u32_le"`, `"i16_le"`, `"bitflags"`, `"ascii"`, `"bytes"`, `"bitfield_array"` (alias `"packed_bits"`). |
| `description` | `string` | ❌ | Human-readable description. |
| `bitfield_array` | `BitfieldArraySpec` | ❌ | Required when `type` is `"bitfield_array"`: `{ "bit_width": 1, "count": N, "labels": [...] }`. |
| `condition` | `FieldCondition` | ❌ | Conditional activation predicate: `{ "field": "<name>", "op": "eq"\|"ne"\|"gt"\|"gte"\|"lt"\|"lte"\|"bit_set"\|"bit_clear", "value": <json> }`. |
| `constraint` | `FieldConstraint` | ❌ | Domain constraint enforced on edits and validation (see below). |
| `confidence` | `FieldConfidence` | ❌ | `"confirmed"`, `"likely"`, `"guessed"`, or `"unknown"`. |
| `evidence` | `string` | ❌ | Reverse-engineering provenance note. |

### `FieldConstraint` Variants (`tag = "kind"`, `kebab-case`)

| `kind` | Parameters |
| --- | --- |
| `"unsigned-range"` | `minimum: u64`, `maximum: u64` |
| `"signed-range"` | `minimum: i64`, `maximum: i64` |
| `"enum"` | `values: u64[]`, optional `labels: Record<string, string>` |
| `"bitmask"` | `valid_mask: u64`, optional `flag_labels: Record<string, string>` |
| `"packed-bcd"` | `digits: u8`, optional `minimum: u64`, optional `maximum: u64` |
| `"ascii-charset"` | optional `allowed: string`, optional `max_len: usize` |

### `CopyGroup`

```json
{ "name": "slot_mirror", "fields": ["slot0_coins", "slot1_coins"] }
```

All fields listed in a `CopyGroup` must be non-overlapping and share identical logical meaning; editing one synchronizes its mirrors and recomputes all affected checksums.

---

## `formatkit-schema` Bridge and Protected Ranges (`editable: false`)

Every `SaveDefinition` compiles deterministically to a portable `formatkit.schema/1` document via `SaveDefinition::to_schema_doc()` (`gbakit save export-schema <GAME_CODE> -o out.schema.json`):

- **Outer guard:** `ExactSize { bytes: size_bytes }`.
- **Transforms:** `eeprom_rev8` maps to `TransformSpec::EepromRev8`; `XorKeyMask` and `DynamicRotate` map to `TransformSpec::Hook` (`gba.xor_key_mask` / `gba.dynamic_rotate`) handled by `GbaSchemaHooks`.
- **Inner guards:** `magic_signatures` map to `GuardSpec::Magic`.
- **Validator hook:** Attaches `gba.non_blank` (`VALIDATOR_NON_BLANK`) to reject all-`0x00` and all-`0xFF` buffers.
- **Protected-range `editable: false` rule:** Any `FieldSpec` whose byte span `[offset, offset + size)` overlaps any `magic_signatures` range or any `checksums` stored-field range `[stored_offset, stored_offset + width)` is automatically emitted with `ui.editable = false`. This prevents users and UI editors from corrupting magic headers or overwriting checksum bytes directly.
- **Checksums:** Standard algorithms map to native `formatkit-schema` checksums; GBA-specific algorithms, `exclude_ranges`, and `xor_key` map to `gba.<algorithm>` digest hooks via `GbaDigestProvider` so zero-masking is bit-identical.

---

## Authoring and Validating a New Save Definition

1. Author a JSON file conforming to [save-definition.schema.json](../schemas/save-definition.schema.json).
2. Verify it against a real or synthetic save image:
   ```sh
   gbakit save verify my_game.json my_game.sav
   gbakit save decode my_game.json my_game.sav
   ```
3. Export and validate through `formatkit-schema`:
   ```sh
   gbakit save export-schema my_game.json -o my_game.schema.json --json
   gbakit schema verify my_game.sav --schema my_game.schema.json --json
   ```
4. Test round-trip repair and field mutation:
   ```sh
   gbakit save fix my_game.json damaged.sav -o repaired.sav
   gbakit schema patch my_game.sav --schema my_game.schema.json --set coins=42 -o edited.sav --json
   gbakit save verify my_game.json edited.sav
   ```

## See Also

- [How to edit and repair GBA saves](../guides/how-to-edit-and-repair-saves.md)
- [CLI Reference](./cli-reference.md)
- [GBA Hardware Reference](./hardware.md)
