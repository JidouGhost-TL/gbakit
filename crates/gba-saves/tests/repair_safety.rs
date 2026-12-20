use formatkit_schema::{FieldEdit, Value as SchemaValue};
use gbakit_save::{
    decode_save, decode_save_via_schema, fix_checksums, fix_checksums_safe, is_blank_save_buffer,
    patch_save_via_schema, probe_loose_save, set_field, verify_save, verify_save_via_schema,
    FieldConstraint, FieldType, FieldValue, SaveDefinition,
};
use serde_json::json;

fn declarative_sum8_def() -> SaveDefinition {
    SaveDefinition::from_json(
        &json!({
            "id": "synthetic_sum8_guard",
            "game_code": "TST1",
            "title": "Synthetic Sum8 Guard Save",
            "media": "eeprom512",
            "size_bytes": 512,
            "magic_signatures": [
                { "offset": 0, "bytes": [7], "description": "Header magic byte" }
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
    .expect("valid synthetic sum8 definition")
}

#[test]
fn declarative_decode_verify_and_safe_repair_round_trip() {
    let def = declarative_sum8_def();
    let mut image = [0u8; 512];
    image[0] = 7;

    assert!(!verify_save(&def, &image).unwrap().valid);
    assert!(!verify_save_via_schema(&def, &image).unwrap().ok);

    fix_checksums_safe(&def, &mut image).unwrap();
    let mut expected = [0u8; 512];
    expected[0] = 7;
    expected[511] = 7;
    assert_eq!(image, expected);

    assert!(decode_save(&def, &image).unwrap().verification.valid);
    assert!(verify_save(&def, &image).unwrap().valid);
    assert!(verify_save_via_schema(&def, &image).unwrap().ok);
}

#[test]
fn repair_refuses_missing_magic_guard_transactionally() {
    let def = declarative_sum8_def();
    let mut image = [3u8; 512];
    let before = image;

    assert!(fix_checksums_safe(&def, &mut image).is_err());
    assert_eq!(
        image, before,
        "fix_checksums_safe must not mutate bytes when required magic signature is missing"
    );
    assert!(!verify_save(&def, &image).unwrap().valid);
    assert!(probe_loose_save(&image, std::slice::from_ref(&def)).is_empty());
}

#[test]
fn repair_unsupported_definition_refuses_fix_transactionally() {
    let def = SaveDefinition::from_json(
        &json!({
            "id": "synthetic_checksum_free",
            "game_code": "TST2",
            "title": "Synthetic Checksum-Free Save",
            "media": "eeprom512",
            "size_bytes": 512,
            "magic_signatures": [
                { "offset": 0, "bytes": [0xa5], "description": "Header magic byte" }
            ],
            "checksums": [],
            "fields": []
        })
        .to_string(),
    )
    .expect("valid checksum-free definition");

    let mut image = [0u8; 512];
    image[0] = 0xa5;
    let before = image;

    let err = fix_checksums_safe(&def, &mut image).unwrap_err();
    assert!(
        err.to_string().contains("no repair operation"),
        "unexpected error: {err}"
    );
    assert_eq!(
        image, before,
        "checksum-free definition must leave buffer unchanged on fix_checksums_safe"
    );
}

#[test]
fn blank_image_cannot_be_repaired_into_valid_save() {
    let def = SaveDefinition::from_json(
        &json!({
            "id": "synthetic_magicless_xor8",
            "game_code": "TST3",
            "title": "Synthetic Magicless XOR8 Save",
            "media": "eeprom512",
            "size_bytes": 512,
            "magic_signatures": [],
            "checksums": [
                {
                    "name": "xor8_tail",
                    "algorithm": "xor8",
                    "covered_start": 0,
                    "covered_end": 511,
                    "stored_offset": 511,
                    "seed": 33
                }
            ],
            "fields": []
        })
        .to_string(),
    )
    .expect("valid magicless xor8 definition");

    assert!(is_blank_save_buffer(&[]));
    for fill in [0x00u8, 0xffu8] {
        let mut blank = [fill; 512];
        assert!(is_blank_save_buffer(&blank));
        let before = blank;

        assert!(fix_checksums_safe(&def, &mut blank).is_err());
        assert_eq!(
            blank, before,
            "blank 0x{fill:02X} buffer must remain bit-for-bit untouched"
        );
        assert!(!verify_save(&def, &blank).unwrap().valid);
        assert!(!verify_save_via_schema(&def, &blank).unwrap().ok);
        assert!(probe_loose_save(&blank, std::slice::from_ref(&def)).is_empty());
    }
}

#[test]
fn out_of_range_edit_does_not_mutate_bytes_transactionally() {
    let def = declarative_sum8_def();
    let mut img = [0u8; 512];
    img[0] = 7;
    fix_checksums_safe(&def, &mut img).unwrap();
    let before = img;

    // Out-of-range edit via set_field must fail without mutating `img`.
    assert!(set_field(&def, &mut img, "setting", FieldValue::U8(10), true).is_err());
    assert_eq!(img, before);

    // Out-of-range edit via patch_save_via_schema must fail cleanly.
    assert!(patch_save_via_schema(&def, &img, &[FieldEdit::new("setting", SchemaValue::UInt(10))])
        .is_err());

    // Valid edit succeeds and re-signs checksums.
    set_field(&def, &mut img, "setting", FieldValue::U8(5), true).unwrap();
    assert_eq!(img[1], 5);
    assert!(verify_save(&def, &img).unwrap().valid);
    assert!(verify_save_via_schema(&def, &img).unwrap().ok);
}

#[test]
fn multi_checksum_verify_exposes_each_check_flag() {
    let def = SaveDefinition::from_json(
        &json!({
            "id": "synthetic_multi_csum",
            "game_code": "TST4",
            "title": "Synthetic Multi-Checksum Save",
            "media": "eeprom512",
            "size_bytes": 512,
            "magic_signatures": [
                { "offset": 0, "bytes": [0x42], "description": "Header magic" }
            ],
            "checksums": [
                {
                    "name": "hdr_sum8",
                    "algorithm": "sum8",
                    "covered_start": 0,
                    "covered_end": 15,
                    "stored_offset": 15
                },
                {
                    "name": "body_xor8",
                    "algorithm": "xor8",
                    "covered_start": 16,
                    "covered_end": 511,
                    "stored_offset": 511,
                    "seed": 0x55
                }
            ],
            "fields": []
        })
        .to_string(),
    )
    .expect("valid multi-checksum definition");

    let mut img = [0u8; 512];
    img[0] = 0x42;
    img[20] = 0x99;
    fix_checksums_safe(&def, &mut img).unwrap();

    let gba_ok = verify_save(&def, &img).unwrap();
    assert!(gba_ok.valid);
    assert_eq!(gba_ok.checksums.len(), 2);
    assert!(gba_ok.checksums[0].valid);
    assert!(gba_ok.checksums[1].valid);

    let schema_ok = verify_save_via_schema(&def, &img).unwrap();
    assert!(schema_ok.ok);
    assert!(schema_ok.checksums[0].ok);
    assert!(schema_ok.checksums[1].ok);

    // Flip a byte in the body range only: header stays valid, body fails.
    img[20] ^= 0x01;
    let gba_bad = verify_save(&def, &img).unwrap();
    assert!(!gba_bad.valid);
    assert!(gba_bad.checksums[0].valid);
    assert!(!gba_bad.checksums[1].valid);

    let schema_bad = verify_save_via_schema(&def, &img).unwrap();
    assert!(!schema_bad.ok);
    assert!(schema_bad.checksums[0].ok);
    assert!(!schema_bad.checksums[1].ok);
}

#[test]
fn copy_group_mirror_sync_preserved_on_repair_and_patch() {
    let def = gba_saves::find("A2UJ")
        .expect("lookup A2UJ")
        .expect("A2UJ definition must exist");
    assert!(!def.copy_groups.is_empty());

    let mut raw: Vec<u8> = (0..def.size_bytes)
        .map(|i| ((i.wrapping_mul(37).wrapping_add(13)) & 0xFF) as u8)
        .collect();
    for field in &def.fields {
        let end = field.offset + field.size;
        match &field.constraint {
            Some(FieldConstraint::UnsignedRange { minimum, .. }) => match field.field_type {
                FieldType::U8 => raw[field.offset] = *minimum as u8,
                FieldType::U16Le => {
                    raw[field.offset..end].copy_from_slice(&(*minimum as u16).to_le_bytes());
                }
                FieldType::U32Le => {
                    raw[field.offset..end].copy_from_slice(&(*minimum as u32).to_le_bytes());
                }
                _ => {}
            },
            Some(FieldConstraint::SignedRange { minimum, .. }) => {
                if field.field_type == FieldType::I16Le {
                    raw[field.offset..end].copy_from_slice(&(*minimum as i16).to_le_bytes());
                }
            }
            Some(FieldConstraint::Enum { values, .. }) => {
                if let Some(&v) = values.first() {
                    match field.field_type {
                        FieldType::U8 => raw[field.offset] = v as u8,
                        FieldType::U16Le => {
                            raw[field.offset..end].copy_from_slice(&(v as u16).to_le_bytes());
                        }
                        FieldType::U32Le => {
                            raw[field.offset..end].copy_from_slice(&(v as u32).to_le_bytes());
                        }
                        _ => {}
                    }
                }
            }
            Some(FieldConstraint::PackedBcd { .. }) => raw[field.offset..end].fill(0x00),
            _ => {}
        }
    }
    for sig in &def.magic_signatures {
        raw[sig.offset..sig.offset + sig.bytes.len()].copy_from_slice(&sig.bytes);
    }
    def.encode_from_logical(&mut raw);
    fix_checksums(&def, &mut raw).expect("initial fix_checksums");
    assert!(verify_save(&def, &raw).unwrap().valid);

    let patched = patch_save_via_schema(
        &def,
        &raw,
        &[FieldEdit::new(
            "mother2_slot0_status_primary",
            SchemaValue::UInt(77),
        )],
    )
    .expect("patch_save_via_schema must sync mirror slot");

    let decoded = decode_save_via_schema(&def, &patched).expect("decode patched");
    let obj = decoded.value.as_object().expect("object root");
    assert_eq!(
        obj.get("mother2_slot0_status_primary"),
        Some(&SchemaValue::UInt(77))
    );
    assert_eq!(
        obj.get("mother2_slot0_status_mirror"),
        Some(&SchemaValue::UInt(77))
    );
    assert!(verify_save(&def, &patched).unwrap().valid);
    assert!(verify_save_via_schema(&def, &patched).unwrap().ok);
}

fn build_synthetic_logical_save(def: &SaveDefinition) -> Vec<u8> {
    let mut raw: Vec<u8> = (0..def.size_bytes)
        .map(|i| ((i.wrapping_mul(37).wrapping_add(13)) & 0xFF) as u8)
        .collect();
    for field in &def.fields {
        let end = field.offset + field.size;
        match &field.constraint {
            Some(FieldConstraint::UnsignedRange { minimum, .. }) => match field.field_type {
                FieldType::U8 => raw[field.offset] = *minimum as u8,
                FieldType::U16Le => {
                    raw[field.offset..end].copy_from_slice(&(*minimum as u16).to_le_bytes());
                }
                FieldType::U32Le => {
                    raw[field.offset..end].copy_from_slice(&(*minimum as u32).to_le_bytes());
                }
                _ => {}
            },
            Some(FieldConstraint::SignedRange { minimum, .. }) => {
                if field.field_type == FieldType::I16Le {
                    raw[field.offset..end].copy_from_slice(&(*minimum as i16).to_le_bytes());
                }
            }
            Some(FieldConstraint::Enum { values, .. }) => {
                if let Some(&v) = values.first() {
                    match field.field_type {
                        FieldType::U8 => raw[field.offset] = v as u8,
                        FieldType::U16Le => {
                            raw[field.offset..end].copy_from_slice(&(v as u16).to_le_bytes());
                        }
                        FieldType::U32Le => {
                            raw[field.offset..end].copy_from_slice(&(v as u32).to_le_bytes());
                        }
                        _ => {}
                    }
                }
            }
            Some(FieldConstraint::PackedBcd { .. }) => raw[field.offset..end].fill(0x00),
            _ => {}
        }
    }
    for sig in &def.magic_signatures {
        raw[sig.offset..sig.offset + sig.bytes.len()].copy_from_slice(&sig.bytes);
    }
    def.encode_from_logical(&mut raw);
    raw
}

#[test]
fn corpus_wide_fix_checksums_safe_is_idempotent() {
    let defs = gba_saves::all().expect("load all embedded save definitions");
    assert_eq!(defs.len(), 1451);

    let mut repaired_count = 0usize;
    let mut checksum_free_count = 0usize;

    for def in &defs {
        let mut buf1 = build_synthetic_logical_save(def);

        if def.checksums.is_empty() {
            let before = buf1.clone();
            let err = fix_checksums_safe(def, &mut buf1)
                .expect_err("checksum-free def must refuse fix_checksums_safe");
            assert!(
                err.to_string().contains("no repair operation"),
                "unexpected error for checksum-free {}: {err}",
                def.id
            );
            assert_eq!(
                buf1, before,
                "checksum-free {} must not mutate buffer on fix_checksums_safe",
                def.id
            );
            checksum_free_count += 1;
            continue;
        }

        fix_checksums_safe(def, &mut buf1)
            .unwrap_or_else(|e| panic!("first fix_checksums_safe failed for {}: {e}", def.id));
        let report1 = verify_save(def, &buf1)
            .unwrap_or_else(|e| panic!("verify_save after first fix failed for {}: {e}", def.id));
        assert!(
            report1.valid,
            "save invalid after first fix_checksums_safe for {}: {:?}",
            def.id, report1
        );

        let mut buf2 = buf1.clone();
        fix_checksums_safe(def, &mut buf2)
            .unwrap_or_else(|e| panic!("second fix_checksums_safe failed for {}: {e}", def.id));
        assert_eq!(
            buf2, buf1,
            "fix_checksums_safe is not idempotent for {} (fix(fix(buf)) != fix(buf))",
            def.id
        );

        repaired_count += 1;
    }

    assert_eq!(repaired_count + checksum_free_count, 1451);
    assert!(
        repaired_count > 0,
        "expected repaired definitions across the 1,451 corpus"
    );
}
