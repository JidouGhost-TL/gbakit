use formatkit_schema::{FieldEdit, SchemaDoc, SchemaHooks, Value as SchemaValue};
use gbakit_save::{
    decode_save, decode_save_via_schema, fix_checksums, fix_checksums_safe, patch_save_via_schema,
    probe_loose_save, set_field, verify_save, verify_save_via_schema, FieldValue, GbaSchemaHooks,
    SaveDefinition, MAX_SAVE_SIZE,
};
use serde_json::json;

fn constrained_sum8_def() -> SaveDefinition {
    SaveDefinition::from_json(
        &json!({
            "id": "synthetic_review_engine",
            "game_code": "REV1",
            "title": "Synthetic Review Engine Save",
            "media": "eeprom512",
            "size_bytes": 512,
            "magic_signatures": [
                { "offset": 0, "bytes": [0xa5], "description": "Header magic" }
            ],
            "checksums": [
                {
                    "name": "sum8_tail",
                    "algorithm": "sum8",
                    "covered_start": 0,
                    "covered_end": 511,
                    "stored_offset": 511
                }
            ],
            "fields": [
                {
                    "name": "setting",
                    "offset": 1,
                    "size": 1,
                    "type": "u8",
                    "constraint": { "kind": "unsigned-range", "minimum": 0, "maximum": 9 }
                }
            ]
        })
        .to_string(),
    )
    .expect("valid constrained definition")
}

#[test]
fn oversized_save_images_return_errors_without_panicking() {
    let def = constrained_sum8_def();
    let mut huge = vec![0x33u8; MAX_SAVE_SIZE + 1];

    let r_verify = std::panic::catch_unwind(|| verify_save(&def, &huge));
    assert!(r_verify.is_ok(), "verify_save must not panic on > 1 MiB input");
    assert!(r_verify.unwrap().is_err());

    let r_decode = std::panic::catch_unwind(|| decode_save(&def, &huge));
    assert!(r_decode.is_ok(), "decode_save must not panic on > 1 MiB input");
    assert!(r_decode.unwrap().is_err());

    assert!(fix_checksums(&def, &mut huge).is_err());
    assert!(fix_checksums_safe(&def, &mut huge).is_err());
    assert!(set_field(&def, &mut huge, "setting", FieldValue::U8(1), true).is_err());
    assert!(probe_loose_save(&huge, std::slice::from_ref(&def)).is_empty());

    assert!(verify_save_via_schema(&def, &huge).is_err());
    assert!(decode_save_via_schema(&def, &huge).is_err());
    assert!(
        patch_save_via_schema(&def, &huge, &[FieldEdit::new("setting", SchemaValue::UInt(1))])
            .is_err()
    );
}

#[test]
fn malformed_json_and_schema_docs_return_errors_without_panicking() {
    // 1. Malformed SaveDefinition JSON strings must never panic.
    let bad_save_jsons = [
        "",
        "{",
        "null",
        "[]",
        r#"{"id":"bad","game_code":"XXXX","title":"Bad","media":"eeprom512","size_bytes":0,"magic_signatures":[],"checksums":[],"fields":[]}"#,
        r#"{"id":"bad","game_code":"XXXX","title":"Bad","media":"eeprom512","size_bytes":2000000,"magic_signatures":[],"checksums":[],"fields":[]}"#,
        r#"{"id":"bad","game_code":"XXXX","title":"Bad","media":"eeprom512","size_bytes":512,"magic_signatures":[],"checksums":[{"name":"c","algorithm":"unknown_algo_xyz","covered_start":0,"covered_end":511,"stored_offset":511}],"fields":[]}"#,
        r#"{"id":"bad","game_code":"XXXX","title":"Bad","media":"eeprom512","size_bytes":512,"magic_signatures":[],"checksums":[],"fields":[{"name":"oob","offset":2000000,"size":1,"type":"u8"}]}"#,
    ];

    for raw in bad_save_jsons {
        let res = std::panic::catch_unwind(|| SaveDefinition::from_json(raw));
        assert!(res.is_ok(), "SaveDefinition::from_json panicked on {raw:?}");
        assert!(
            res.unwrap().is_err(),
            "SaveDefinition::from_json should reject {raw:?}"
        );
    }

    // 2. Malformed SchemaDoc JSON & unknown digest / validator hooks must never panic.
    let bad_schema_jsons = ["", "{", "null", r#"{"schema_version":"unknown/99"}"#];
    for raw in bad_schema_jsons {
        let res = std::panic::catch_unwind(|| SchemaDoc::from_json(raw));
        assert!(res.is_ok(), "SchemaDoc::from_json panicked on {raw:?}");
        assert!(res.unwrap().is_err());
    }

    // Unknown digest algorithm inside a structurally valid SchemaDoc must fail cleanly, not panic.
    let def = constrained_sum8_def();
    let mut doc = def.to_schema_doc().unwrap();
    doc.checksums[0].algorithm = formatkit_schema::ChecksumAlgorithm::Digest {
        algorithm: "gba.unknown_algo_xyz".into(),
        salt: None,
        salt_suffix: None,
        key: None,
    };
    let hooks = GbaSchemaHooks::new();
    let mut img = [0u8; 512];
    img[0] = 0xa5;
    let res = std::panic::catch_unwind(|| formatkit_schema::verify(&doc, &img, &hooks));
    assert!(res.is_ok(), "formatkit_schema::verify panicked on unknown digest");
    assert!(!res.unwrap().ok);

    // Unknown validator hook must fail cleanly without panicking.
    let mut doc_bad_val = def.to_schema_doc().unwrap();
    doc_bad_val.metadata.validator_hook = Some("gba.nonexistent_validator".into());
    fix_checksums_safe(&def, &mut img).unwrap();
    let res_val = std::panic::catch_unwind(|| formatkit_schema::verify(&doc_bad_val, &img, &hooks));
    assert!(res_val.is_ok(), "unknown validator hook panicked");
    assert!(!res_val.unwrap().ok);

    // Calling GbaSchemaHooks::validate directly on unknown hook returns HookMissing.
    let decoded = decode_save_via_schema(&def, &img).unwrap();
    assert!(hooks.validate("gba.nonexistent_validator", &decoded).is_err());
}

#[test]
fn conflicting_edits_and_constraint_violations_do_not_mutate_bytes() {
    let def = constrained_sum8_def();
    let mut img = [0u8; 512];
    img[0] = 0xa5;
    fix_checksums_safe(&def, &mut img).unwrap();
    let before = img;

    // Out-of-range edit via gbakit_save::set_field fails without mutating bytes.
    assert!(set_field(&def, &mut img, "setting", FieldValue::U8(10), true).is_err());
    assert_eq!(img, before);

    // Unknown field edit via gbakit_save::set_field fails without mutating bytes.
    assert!(set_field(&def, &mut img, "does_not_exist", FieldValue::U8(1), true).is_err());
    assert_eq!(img, before);

    // Out-of-range edit via formatkit_schema::patch / patch_save_via_schema fails cleanly.
    let schema = def.to_schema_doc().unwrap();
    let hooks = GbaSchemaHooks::new();
    assert!(formatkit_schema::patch(
        &schema,
        &img,
        &[FieldEdit::new("setting", SchemaValue::UInt(10))],
        &hooks
    )
    .is_err());
    assert!(patch_save_via_schema(
        &def,
        &img,
        &[FieldEdit::new("setting", SchemaValue::UInt(10))]
    )
    .is_err());

    // Valid edit via formatkit_schema::patch updates field and re-signs checksums.
    let patched = patch_save_via_schema(
        &def,
        &img,
        &[FieldEdit::new("setting", SchemaValue::UInt(7))],
    )
    .expect("valid schema patch must succeed");
    assert_eq!(patched[1], 7);
    assert!(verify_save(&def, &patched).unwrap().valid);
    assert!(verify_save_via_schema(&def, &patched).unwrap().ok);
}
