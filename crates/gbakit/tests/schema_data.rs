//! End-to-end integration tests for `gba.data.schema` (`formatkit.schema/1`)
//! covering `RecordTable`, `PointerTable`, `SparseFields`, `Lut`, `Segmented`
//! with framing, `asset_map` verification/export, edit-list & tree-diff patching
//! with untouched-byte conservation, and negative rejection cases.

#![deny(unsafe_code)]

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use formatkit_schema::{SchemaError, SchemaHooks};
use gbakit::asset_map::{
    export_assets_with_map, sha256_hex, verify_asset_map, AssetMap, ASSET_MAP_KIT,
    ASSET_MAP_SCHEMA, ASSET_MAP_SCHEMA_VERSION,
};
use gbakit::rom::{compute_header_complement, FIXED_VALUE};
use gbakit::schema_data::{
    decode_schema_json, parse_schema_from_params, patch_schema_json, verify_schema_data,
    verify_schema_data_with_hooks, FORMAT_ID_DATA_SCHEMA,
};
use serde_json::{json, Value};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "gbakit_schema_data_{}_{}_{}",
            tag,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn build_synthetic_rom() -> Vec<u8> {
    let mut rom = vec![0xFFu8; 4096];
    rom[0..4].copy_from_slice(&0xEA00_002Eu32.to_le_bytes());
    rom[0x04] = 0x24;
    rom[0xA0..0xAC].copy_from_slice(b"SCHEMATEST  ");
    rom[0xAC..0xB0].copy_from_slice(b"ASCE");
    rom[0xB0..0xB2].copy_from_slice(b"01");
    rom[0xB2] = FIXED_VALUE;
    rom[0xBD] = compute_header_complement(&rom[0xA0..0xBD]);
    rom
}

fn build_asset_map(rom: &[u8], entries: Vec<Value>) -> AssetMap {
    let doc = json!({
        "schema": ASSET_MAP_SCHEMA,
        "schema_version": ASSET_MAP_SCHEMA_VERSION,
        "kit": ASSET_MAP_KIT,
        "media": {
            "kind": "flat-rom",
            "fingerprint": { "rom_sha256": sha256_hex(rom) },
            "total_bytes": rom.len()
        },
        "entries": entries
    });
    serde_json::from_value(doc).expect("valid AssetMap JSON")
}

#[test]
fn gba_data_schema_record_table_verify_extract_replace_and_conservation() {
    let mut rom = build_synthetic_rom();
    // 3 records x 6 bytes = 18 bytes at 0x0200:
    //   offset 0: id (u8)
    //   offset 1: unclaimed pad byte (0xAA, 0xBB, 0xCC) -> must be conserved!
    //   offset 2: atk (u16 le)
    //   offset 4: cost (u16 le)
    let table_off = 0x0200usize;
    let raw_table: [u8; 18] = [
        1,
        0xAA,
        10,
        0,
        100,
        0,
        2,
        0xBB,
        25,
        0,
        250,
        0,
        3,
        0xCC,
        40,
        0,
        (500u16 & 0xFF) as u8,
        (500u16 >> 8) as u8,
    ];
    rom[table_off..table_off + raw_table.len()].copy_from_slice(&raw_table);

    let schema = json!({
        "schema_version": "formatkit.schema/1",
        "id": "synthetic.gba.item_table",
        "endian": "little",
        "coverage": "sparse",
        "body": {
            "kind": "record_table",
            "stride": 6,
            "count": { "kind": "fixed", "count": 3 },
            "fields": [
                { "name": "id", "offset": 0, "field_type": { "kind": "u8" }, "bounds": { "min": 1, "max": 100 } },
                { "name": "atk", "offset": 2, "field_type": { "kind": "u16" }, "bounds": { "min": 0, "max": 999 } },
                { "name": "cost", "offset": 4, "field_type": { "kind": "u16" } }
            ]
        }
    });

    // 1. Direct verify + decode
    let rep = verify_schema_data(&schema, &raw_table).expect("verify_schema_data");
    assert!(rep.ok);
    let (schema_id, decoded, claimed_bytes) =
        decode_schema_json(&schema, &raw_table).expect("decode_schema_json");
    assert_eq!(schema_id, "synthetic.gba.item_table");
    assert_eq!(claimed_bytes, 15); // 3 rows * (1 + 2 + 2)
    assert_eq!(decoded["rows"][0]["id"], 1);
    assert_eq!(decoded["rows"][0]["atk"], 10);
    assert_eq!(decoded["rows"][2]["cost"], 500);

    // 2. Verify & export through AssetMap
    let map = build_asset_map(
        &rom,
        vec![json!({
            "id": "items",
            "offset": table_off,
            "size": raw_table.len(),
            "status": "mapped",
            "format_id": FORMAT_ID_DATA_SCHEMA,
            "mapping": {
                "kind": "exe-indexed",
                "params": { "schema": schema }
            }
        })],
    );
    let vrep = verify_asset_map(&rom, &map);
    assert!(vrep.valid, "verify errors: {:?}", vrep.errors);
    assert_eq!(vrep.entries_decoded, 1);

    let tmp = TempDir::new("record_table");
    let exp = export_assets_with_map(&rom, &map, &tmp.0, false).expect("export");
    assert_eq!(exp.exported_entries, 1);
    let exported_json: Value =
        serde_json::from_str(&fs::read_to_string(tmp.0.join("items.json")).unwrap()).unwrap();
    assert_eq!(exported_json["schema_id"], "synthetic.gba.item_table");
    assert_eq!(exported_json["claimed_bytes"], 15);
    assert_eq!(exported_json["value"]["rows"][0]["atk"], 10);

    // 3a. Patch via explicit edit list -> conserves unclaimed bytes
    let patched1 = patch_schema_json(
        &schema,
        &raw_table,
        &json!([
            { "path": "rows[0].atk", "value": 99 },
            { "path": "rows[2].cost", "value": 777 }
        ]),
    )
    .expect("patch edit list");
    assert_eq!(patched1[1], 0xAA);
    assert_eq!(patched1[7], 0xBB);
    assert_eq!(patched1[13], 0xCC);
    let (_, decoded1, _) = decode_schema_json(&schema, &patched1).unwrap();
    assert_eq!(decoded1["rows"][0]["atk"], 99);
    assert_eq!(decoded1["rows"][1]["atk"], 25);
    assert_eq!(decoded1["rows"][2]["cost"], 777);

    // 3b. Patch via edited full decoded JSON tree (diff mode) -> conserves unclaimed bytes
    let mut edited_tree = decoded1.clone();
    edited_tree["rows"][1]["atk"] = json!(88);
    let patched2 = patch_schema_json(&schema, &patched1, &edited_tree).expect("patch tree diff");
    assert_eq!(patched2[1], 0xAA);
    assert_eq!(patched2[7], 0xBB);
    assert_eq!(patched2[13], 0xCC);
    let (_, decoded2, _) = decode_schema_json(&schema, &patched2).unwrap();
    assert_eq!(decoded2["rows"][1]["atk"], 88);

    // 3c. Patch via edited extract envelope (`{ schema_id, claimed_bytes, value }`)
    let mut edited_env = exported_json.clone();
    edited_env["value"]["rows"][0]["id"] = json!(42);
    let patched3 = patch_schema_json(&schema, &raw_table, &edited_env).expect("patch envelope");
    assert_eq!(patched3[1], 0xAA);
    assert_eq!(patched3[7], 0xBB);
    assert_eq!(patched3[13], 0xCC);
    let (_, decoded3, _) = decode_schema_json(&schema, &patched3).unwrap();
    assert_eq!(decoded3["rows"][0]["id"], 42);
    assert_eq!(decoded3["rows"][0]["atk"], 10);
}

#[test]
fn gba_data_schema_pointer_table_verify_extract_and_replace() {
    let mut rom = build_synthetic_rom();
    let pt_off = 0x0300usize;
    let mut table = vec![0u8; 16];
    table[0..2].copy_from_slice(&4u16.to_le_bytes());
    table[2..4].copy_from_slice(&8u16.to_le_bytes());
    table[4..8].copy_from_slice(b"CAT\0");
    table[8..12].copy_from_slice(b"DOG\0");
    rom[pt_off..pt_off + table.len()].copy_from_slice(&table);

    let schema = json!({
        "schema_version": "formatkit.schema/1",
        "id": "synthetic.gba.str_ptrs",
        "endian": "little",
        "coverage": "sparse",
        "body": {
            "kind": "pointer_table",
            "index": {
                "table_offset": 0,
                "entry_stride": 2,
                "pointer_width": "u16",
                "count": { "kind": "fixed", "count": 2 },
                "encoding": { "kind": "file_relative" }
            },
            "target": {
                "kind": "terminated_string",
                "terminator": [0],
                "encoding": { "kind": "ascii" }
            },
            "write_policy": {
                "kind": "rebuild_pool",
                "pool_base": 4,
                "pad_byte": 0
            }
        }
    });

    assert!(verify_schema_data(&schema, &table).unwrap().ok);
    let (_, decoded, _) = decode_schema_json(&schema, &table).unwrap();
    assert_eq!(decoded["entries"][0]["text"], "CAT");
    assert_eq!(decoded["entries"][1]["text"], "DOG");

    let patched = patch_schema_json(
        &schema,
        &table,
        &json!([{ "path": "entries[0]", "value": "TIGER" }]),
    )
    .expect("patch pointer table");
    assert!(verify_schema_data(&schema, &patched).unwrap().ok);
    let (_, decoded2, _) = decode_schema_json(&schema, &patched).unwrap();
    assert_eq!(decoded2["entries"][0]["text"], "TIGER");
    assert_eq!(decoded2["entries"][1]["text"], "DOG");
}

#[test]
fn gba_data_schema_sparse_fields_and_segmented_framing() {
    let mut rom = build_synthetic_rom();
    let off = 0x0400usize;
    // Framing: 2-byte header [0xDE, 0xAD], 10-byte segmented body, 2-byte trailer [0xCA, 0xFE].
    let mut blob = Vec::new();
    blob.extend_from_slice(&[0xDE, 0xAD]);
    blob.extend_from_slice(&7u16.to_le_bytes()); // meta.version
    for v in [1u16, 2, 3, 4] {
        blob.extend_from_slice(&v.to_le_bytes()); // weights.lut
    }
    blob.extend_from_slice(&[0xCA, 0xFE]);
    rom[off..off + blob.len()].copy_from_slice(&blob);

    let schema = json!({
        "schema_version": "formatkit.schema/1",
        "id": "synthetic.gba.segmented_cfg",
        "endian": "little",
        "coverage": "exact",
        "body": {
            "kind": "segmented",
            "segments": [
                {
                    "name": "meta",
                    "offset": 0,
                    "length": 2,
                    "body": {
                        "kind": "sparse_fields",
                        "fields": [
                            { "name": "version", "offset": 0, "field_type": { "kind": "u16" } }
                        ]
                    }
                },
                {
                    "name": "weights",
                    "offset": 2,
                    "length": 8,
                    "body": {
                        "kind": "lut",
                        "elem": "u16",
                        "count": { "kind": "fixed", "count": 4 }
                    }
                }
            ]
        }
    });

    let map = build_asset_map(
        &rom,
        vec![json!({
            "id": "cfg",
            "offset": off,
            "size": blob.len(),
            "status": "mapped",
            "format_id": FORMAT_ID_DATA_SCHEMA,
            "mapping": {
                "kind": "exe-indexed",
                "params": {
                    "schema": schema,
                    "header_bytes": 2,
                    "trailer_bytes": 2
                }
            }
        })],
    );
    let rep = verify_asset_map(&rom, &map);
    assert!(rep.valid, "errors: {:?}", rep.errors);

    // Partial JSON tree diff on SparseFields + LUT
    let body = &blob[2..blob.len() - 2];
    let patched = patch_schema_json(
        &schema,
        body,
        &json!({
            "meta": { "version": 9 },
            "weights": { "lut": [1, 2, 3, 99] }
        }),
    )
    .expect("patch partial segmented tree");
    let (_, decoded, _) = decode_schema_json(&schema, &patched).unwrap();
    assert_eq!(decoded["meta"]["version"], 9);
    assert_eq!(decoded["weights"]["lut"], json!([1, 2, 3, 99]));
}

#[test]
fn gba_data_schema_rejects_unknown_fields_missing_schema_bounds_and_non_bit_exact_noop() {
    let mut rom = build_synthetic_rom();
    rom[0x0500..0x0504].copy_from_slice(&[200, 0, 10, 0]);

    // 1. parse_schema_from_params rejects missing `schema` key
    let err = parse_schema_from_params(&json!({})).unwrap_err();
    assert!(err.to_string().contains("mapping.params.schema"));

    // 2. Missing mapping.params.schema fails asset_map verify
    let map_missing = build_asset_map(
        &rom,
        vec![json!({
            "id": "no_schema",
            "offset": 0x0500,
            "size": 4,
            "status": "mapped",
            "format_id": FORMAT_ID_DATA_SCHEMA,
            "mapping": { "kind": "exe-indexed" }
        })],
    );
    let rep_missing = verify_asset_map(&rom, &map_missing);
    assert!(!rep_missing.valid);
    assert!(rep_missing.errors[0].contains("mapping.params.schema"));

    // 3. Strict deny_unknown_fields rejects unknown keys in schema
    let bad_schema = json!({
        "schema_version": "formatkit.schema/1",
        "id": "synthetic.bad",
        "endian": "little",
        "unknown_extra_key": true,
        "body": {
            "kind": "lut",
            "elem": "u16",
            "count": { "kind": "fixed", "count": 2 }
        }
    });
    let err_unk = parse_schema_from_params(&json!({ "schema": bad_schema })).unwrap_err();
    assert!(err_unk.to_string().contains("unknown field"));

    let map_bad = build_asset_map(
        &rom,
        vec![json!({
            "id": "bad_schema",
            "offset": 0x0500,
            "size": 4,
            "status": "mapped",
            "format_id": FORMAT_ID_DATA_SCHEMA,
            "mapping": { "kind": "exe-indexed", "params": { "schema": bad_schema } }
        })],
    );
    let rep_bad = verify_asset_map(&rom, &map_bad);
    assert!(!rep_bad.valid);
    assert!(rep_bad.errors[0].contains("unknown field"));

    // 4. Failed verify (out-of-bounds value) rejected
    let bounded_schema = json!({
        "schema_version": "formatkit.schema/1",
        "id": "synthetic.bounded",
        "endian": "little",
        "body": {
            "kind": "record_table",
            "stride": 2,
            "count": { "kind": "fixed", "count": 2 },
            "fields": [
                { "name": "val", "offset": 0, "field_type": { "kind": "u16" }, "bounds": { "min": 0, "max": 50 } }
            ]
        }
    });
    let err_oob = verify_schema_data(&bounded_schema, &rom[0x0500..0x0504]).unwrap_err();
    assert!(err_oob.to_string().contains("bounds"));

    // 5. Non-bit-exact no-op patch rejected (step 4 of 4-step gate)
    struct MutatingReverseHook;
    impl SchemaHooks for MutatingReverseHook {
        fn transform_forward(
            &self,
            name: &str,
            bytes: &[u8],
            _params: &BTreeMap<String, String>,
        ) -> std::result::Result<Vec<u8>, SchemaError> {
            if name == "non_invertible_test" {
                Ok(bytes.to_vec())
            } else {
                Err(SchemaError::HookMissing {
                    kind: "transform",
                    name: name.to_owned(),
                })
            }
        }

        fn transform_reverse(
            &self,
            name: &str,
            bytes: &[u8],
            _params: &BTreeMap<String, String>,
        ) -> std::result::Result<Vec<u8>, SchemaError> {
            if name == "non_invertible_test" {
                let mut out = bytes.to_vec();
                if let Some(last) = out.last_mut() {
                    *last ^= 0xFF;
                }
                Ok(out)
            } else {
                Err(SchemaError::HookMissing {
                    kind: "transform",
                    name: name.to_owned(),
                })
            }
        }
    }

    let transform_schema = json!({
        "schema_version": "formatkit.schema/1",
        "id": "synthetic.non_bit_exact",
        "endian": "little",
        "transforms": [
            { "kind": "hook", "name": "non_invertible_test" }
        ],
        "body": {
            "kind": "sparse_fields",
            "fields": [
                { "name": "val", "offset": 0, "field_type": { "kind": "u16" } }
            ]
        }
    });
    let err_noop = verify_schema_data_with_hooks(
        &transform_schema,
        &[1, 0, 2, 0],
        &MutatingReverseHook,
    )
    .unwrap_err();
    assert!(
        err_noop.to_string().contains("not bit-exact"),
        "unexpected error: {err_noop}"
    );
}
