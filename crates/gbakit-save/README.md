# `gbakit-save`

Declarative Game Boy Advance battery-save engine (Schema v2) supporting SRAM, Flash 512K/1M, and EEPROM 512B/8K media, `eeprom_rev8`, reversible transforms, 55 checksum algorithms, verification/repair, and the `formatkit-schema` bridge.

## Key APIs

- `SaveDefinition`, `SaveMediaKind`, `SaveGeometry`, `SaveTransform`, `ChecksumAlgorithm`, `ChecksumSpec`, `FieldSpec`, `FieldConstraint`, `CopyGroup`, `SaveBuffer`
- `reverse_eeprom_blocks_8`, `is_blank_save_buffer`
- `SaveDefinition::to_schema_doc`, `verify_save_via_schema`, `decode_save_via_schema`, `patch_save_via_schema`, `GbaSchemaHooks`, `GbaDigestProvider`

## Safety & Dependencies

- `#![forbid(unsafe_code)]`
- Built on pinned `formatkit-core`, `formatkit-layout`, and `formatkit-schema`.

See the [root README](../../README.md) and [Save Definitions Reference](../../docs/reference/save-definitions.md).
