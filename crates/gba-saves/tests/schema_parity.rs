use std::collections::HashSet;

use formatkit_schema::{FieldEdit, SchemaDoc, Value};
use gbakit_save::{
    fix_checksums, verify_save, FieldConstraint, FieldType, GbaSchemaHooks, SaveDefinition,
};

fn build_synthetic_valid_save(def: &SaveDefinition) -> Vec<u8> {
    // Deterministic non-zero logical buffer so transforms, checksums, and
    // endianness differences are exercised rather than masked by all-zeros.
    let mut logical: Vec<u8> = (0..def.size_bytes)
        .map(|i| ((i.wrapping_mul(37).wrapping_add(13)) & 0xFF) as u8)
        .collect();

    // Populate fields with values satisfying declared constraints so
    // formatkit_schema::verify() passes bounds/allowed_values checks too.
    for field in &def.fields {
        let end = field.offset + field.size;
        match &field.constraint {
            Some(FieldConstraint::UnsignedRange { minimum, .. }) => match field.field_type {
                FieldType::U8 => logical[field.offset] = *minimum as u8,
                FieldType::U16Le => {
                    logical[field.offset..end].copy_from_slice(&(*minimum as u16).to_le_bytes());
                }
                FieldType::U32Le => {
                    logical[field.offset..end].copy_from_slice(&(*minimum as u32).to_le_bytes());
                }
                _ => {}
            },
            Some(FieldConstraint::SignedRange { minimum, .. }) => {
                if field.field_type == FieldType::I16Le {
                    logical[field.offset..end].copy_from_slice(&(*minimum as i16).to_le_bytes());
                }
            }
            Some(FieldConstraint::Enum { values, .. }) => {
                if let Some(&v) = values.first() {
                    match field.field_type {
                        FieldType::U8 => logical[field.offset] = v as u8,
                        FieldType::U16Le => {
                            logical[field.offset..end].copy_from_slice(&(v as u16).to_le_bytes());
                        }
                        FieldType::U32Le => {
                            logical[field.offset..end].copy_from_slice(&(v as u32).to_le_bytes());
                        }
                        _ => {}
                    }
                }
            }
            Some(FieldConstraint::PackedBcd { .. }) => {
                logical[field.offset..end].fill(0x00);
            }
            _ => {}
        }
    }

    // Write magic signatures in logical space.
    for sig in &def.magic_signatures {
        logical[sig.offset..sig.offset + sig.bytes.len()].copy_from_slice(&sig.bytes);
    }

    // Encode to raw on-disk layout, then run gbakit_save::fix_checksums on raw.
    let mut raw = logical;
    def.encode_from_logical(&mut raw);
    fix_checksums(def, &mut raw).expect("fix_checksums must succeed on synthetic save");
    raw
}

fn pick_safe_scalar_edit(def: &SaveDefinition, raw: &[u8]) -> Option<FieldEdit> {
    // Collect byte ranges that must not be mutated by a test field edit:
    // magic signatures, stored checksums, transform key/shift words, and
    // conditional-dependency target fields.
    let mut protected: Vec<(usize, usize)> = Vec::new();
    for sig in &def.magic_signatures {
        protected.push((sig.offset, sig.offset + sig.bytes.len()));
    }
    for cs in &def.checksums {
        protected.push((cs.stored_offset, cs.stored_offset + cs.algorithm.width()));
    }
    for t in &def.transforms {
        match *t {
            gbakit_save::SaveTransform::XorKeyMask {
                key_offset,
                key_width,
                ..
            } => protected.push((key_offset, key_offset + key_width)),
            gbakit_save::SaveTransform::DynamicRotate { shift_offset, .. } => {
                protected.push((shift_offset, shift_offset + 4))
            }
        }
    }
    let mut cond_sources: HashSet<&str> = HashSet::new();
    for f in &def.fields {
        if let Some(c) = &f.condition {
            cond_sources.insert(c.field.as_str());
        }
    }
    let mut copy_group_members: HashSet<&str> = HashSet::new();
    for cg in &def.copy_groups {
        for name in &cg.fields {
            copy_group_members.insert(name.as_str());
        }
    }

    let mut logical = raw.to_vec();
    def.decode_to_logical(&mut logical);

    for f in &def.fields {
        if f.condition.is_some()
            || cond_sources.contains(f.name.as_str())
            || copy_group_members.contains(f.name.as_str())
        {
            continue;
        }
        let f_start = f.offset;
        let f_end = f.offset + f.size;
        if protected.iter().any(|&(ps, pe)| f_start < pe && f_end > ps) {
            continue;
        }
        // Also avoid fields that overlap any other field with bounds/allowed_values.
        let overlaps_other_field = def.fields.iter().any(|other| {
            other.name != f.name
                && f_start < other.offset + other.size
                && f_end > other.offset
        });
        if overlaps_other_field {
            continue;
        }
        let new_val = match f.field_type {
            FieldType::U8 => {
                let cur = logical[f.offset];
                let candidate = match &f.constraint {
                    Some(FieldConstraint::UnsignedRange { minimum, maximum }) => {
                        if u64::from(cur) < *maximum {
                            cur + 1
                        } else if u64::from(cur) > *minimum {
                            cur - 1
                        } else {
                            continue;
                        }
                    }
                    Some(FieldConstraint::Enum { values, .. }) => {
                        let Some(&other) = values.iter().find(|&&v| v != u64::from(cur)) else {
                            continue;
                        };
                        other as u8
                    }
                    None => cur.wrapping_add(1),
                    _ => continue,
                };
                Value::UInt(u64::from(candidate))
            }
            FieldType::U16Le => {
                let cur = u16::from_le_bytes([logical[f.offset], logical[f.offset + 1]]);
                let candidate = match &f.constraint {
                    Some(FieldConstraint::UnsignedRange { minimum, maximum }) => {
                        if u64::from(cur) < *maximum {
                            cur + 1
                        } else if u64::from(cur) > *minimum {
                            cur - 1
                        } else {
                            continue;
                        }
                    }
                    Some(FieldConstraint::Enum { values, .. }) => {
                        let Some(&other) = values.iter().find(|&&v| v != u64::from(cur)) else {
                            continue;
                        };
                        other as u16
                    }
                    None => cur.wrapping_add(1),
                    _ => continue,
                };
                Value::UInt(u64::from(candidate))
            }
            FieldType::U32Le => {
                let cur = u32::from_le_bytes([
                    logical[f.offset],
                    logical[f.offset + 1],
                    logical[f.offset + 2],
                    logical[f.offset + 3],
                ]);
                let candidate = match &f.constraint {
                    Some(FieldConstraint::UnsignedRange { minimum, maximum }) => {
                        if u64::from(cur) < *maximum {
                            cur + 1
                        } else if u64::from(cur) > *minimum {
                            cur - 1
                        } else {
                            continue;
                        }
                    }
                    Some(FieldConstraint::Enum { values, .. }) => {
                        let Some(&other) = values.iter().find(|&&v| v != u64::from(cur)) else {
                            continue;
                        };
                        other as u32
                    }
                    None => cur.wrapping_add(1),
                    _ => continue,
                };
                Value::UInt(u64::from(candidate))
            }
            _ => continue,
        };
        return Some(FieldEdit::new(f.name.clone(), new_val));
    }
    None
}

#[test]
fn corpus_1451_schema_bit_for_bit_parity() {
    let defs = gba_saves::all().expect("all embedded save definitions must load");
    assert_eq!(defs.len(), 1451, "expected 1,451 embedded save definitions");

    let hooks = GbaSchemaHooks::new();
    let mut edited_count = 0usize;
    let mut resigned_only_count = 0usize;

    for def in &defs {
        // 1. Convert SaveDefinition -> SchemaDoc and JSON round-trip.
        let schema = def
            .to_schema_doc()
            .unwrap_or_else(|e| panic!("[{}] to_schema_doc failed: {e}", def.id));
        let json = schema
            .to_json()
            .unwrap_or_else(|e| panic!("[{}] SchemaDoc::to_json failed: {e}", def.id));
        let reparsed = SchemaDoc::from_json(&json)
            .unwrap_or_else(|e| panic!("[{}] SchemaDoc::from_json failed: {e}", def.id));
        assert_eq!(
            schema, reparsed,
            "[{}] SchemaDoc JSON round-trip mismatch",
            def.id
        );

        // 2. Build a synthetic fixed save and verify 100% parity between
        //    gbakit_save::verify_save and formatkit_schema::verify.
        let raw = build_synthetic_valid_save(def);
        let gba_rep = verify_save(def, &raw)
            .unwrap_or_else(|e| panic!("[{}] verify_save failed: {e}", def.id));
        let gba_magics_ok = gba_rep.magics.iter().all(|m| m.valid);
        let gba_checksums_ok = gba_rep.checksums.iter().all(|c| c.valid);
        assert!(
            gba_rep.size_matches,
            "[{}] synthetic save size mismatch",
            def.id
        );
        assert!(
            gba_checksums_ok,
            "[{}] synthetic fixed save failed gbakit_save checksums: {gba_rep:?}",
            def.id
        );

        let schema_rep = formatkit_schema::verify(&schema, &raw, &hooks);
        assert_eq!(
            schema_rep.outer_guards_ok, gba_rep.size_matches,
            "[{}] outer_guards_ok parity mismatch: {:?}",
            def.id, schema_rep.issues
        );
        assert_eq!(
            schema_rep.inner_guards_ok, gba_magics_ok,
            "[{}] inner_guards_ok parity mismatch: {:?}",
            def.id, schema_rep.issues
        );
        assert!(
            gba_magics_ok,
            "[{}] synthetic fixed save failed gbakit_save magic_signatures: {gba_rep:?}",
            def.id
        );
        assert!(
            gba_rep.valid,
            "[{}] synthetic fixed save failed gbakit_save::verify_save: {gba_rep:?}",
            def.id
        );
        assert_eq!(
            schema_rep.checksums.len(),
            gba_rep.checksums.len(),
            "[{}] checksum count mismatch",
            def.id
        );
        for (sc, gc) in schema_rep.checksums.iter().zip(gba_rep.checksums.iter()) {
            assert_eq!(sc.name, gc.name, "[{}] checksum name mismatch", def.id);
            assert!(
                sc.ok && gc.valid,
                "[{}] checksum `{}` parity mismatch: schema={sc:?}, gba={gc:?}",
                def.id,
                sc.name
            );
            assert_eq!(
                sc.expected, sc.actual,
                "[{}] checksum `{}` stored != computed",
                def.id, sc.name
            );
        }
        assert!(
            schema_rep.ok,
            "[{}] formatkit_schema::verify failed on synthetic valid save: {:?}",
            def.id, schema_rep.issues
        );

        // 3. Patch via formatkit_schema::patch (enforcing CoverageMode::Sparse
        //    conservation and checksum re-signing) and confirm gbakit_save::verify_save PASSES.
        let edits: Vec<FieldEdit> = match pick_safe_scalar_edit(def, &raw) {
            Some(edit) => {
                edited_count += 1;
                vec![edit]
            }
            None => {
                resigned_only_count += 1;
                Vec::new()
            }
        };

        let patched = formatkit_schema::patch(&schema, &raw, &edits, &hooks)
            .unwrap_or_else(|e| panic!("[{}] formatkit_schema::patch failed: {e}", def.id));
        let post_gba = verify_save(def, &patched)
            .unwrap_or_else(|e| panic!("[{}] post-patch verify_save failed: {e}", def.id));
        assert!(
            post_gba.valid,
            "[{}] gbakit_save::verify_save FAILED on schema-patched output: {post_gba:?}",
            def.id
        );
        let post_schema = formatkit_schema::verify(&schema, &patched, &hooks);
        assert!(
            post_schema.ok,
            "[{}] formatkit_schema::verify FAILED on schema-patched output: {:?}",
            def.id, post_schema.issues
        );

        // 4. Negative parity: if the definition has at least one checksum with
        //    a non-empty covered range outside stored_offset, flipping a stored
        //    checksum byte must cause BOTH engines to report failure.
        if let Some(cs) = def.checksums.first() {
            let mut corrupted = patched.clone();
            def.decode_to_logical(&mut corrupted);
            corrupted[cs.stored_offset] ^= 0xFF;
            def.encode_from_logical(&mut corrupted);
            let bad_gba = verify_save(def, &corrupted)
                .unwrap_or_else(|e| panic!("[{}] corrupted verify_save errored: {e}", def.id));
            let bad_schema = formatkit_schema::verify(&schema, &corrupted, &hooks);
            assert!(
                !bad_gba.valid && !bad_schema.ok,
                "[{}] expected both engines to fail on corrupted checksum byte",
                def.id
            );
        }
    }

    assert!(
        edited_count >= 900,
        "expected >= 900 definitions to exercise a live field edit, got {edited_count} (resigned_only={resigned_only_count})"
    );
}

#[test]
fn gba_schema_hooks_reject_invalid_transform_bounds_and_non_invertible_params() {
    use formatkit_schema::SchemaHooks;
    use std::collections::BTreeMap;

    let hooks = GbaSchemaHooks::new();
    let buf = vec![0x11u8; 32];

    // Non-invertible xor_key_mask: skip_key=false with key_offset inside range
    let mut bad_xor = BTreeMap::new();
    bad_xor.insert("key_offset".into(), "4".into());
    bad_xor.insert("key_width".into(), "4".into());
    bad_xor.insert("range_start".into(), "0".into());
    bad_xor.insert("range_end".into(), "16".into());
    bad_xor.insert("skip_key".into(), "false".into());
    assert!(hooks
        .transform_forward(gbakit_save::TRANSFORM_XOR_KEY_MASK, &buf, &bad_xor)
        .is_err());

    // Empty range xor_key_mask
    let mut empty_xor = bad_xor.clone();
    empty_xor.insert("skip_key".into(), "true".into());
    empty_xor.insert("range_start".into(), "8".into());
    empty_xor.insert("range_end".into(), "8".into());
    assert!(hooks
        .transform_forward(gbakit_save::TRANSFORM_XOR_KEY_MASK, &buf, &empty_xor)
        .is_err());

    // Non-invertible dynamic_rotate: shift word overlaps rotated range
    let mut bad_rot = BTreeMap::new();
    bad_rot.insert("shift_offset".into(), "4".into());
    bad_rot.insert("shift_mask".into(), "0xFF".into());
    bad_rot.insert("range_start".into(), "0".into());
    bad_rot.insert("range_end".into(), "16".into());
    assert!(hooks
        .transform_forward(gbakit_save::TRANSFORM_DYNAMIC_ROTATE, &buf, &bad_rot)
        .is_err());

    // Out-of-bounds dynamic_rotate
    let mut oob_rot = BTreeMap::new();
    oob_rot.insert("shift_offset".into(), "0".into());
    oob_rot.insert("shift_mask".into(), "0xFF".into());
    oob_rot.insert("range_start".into(), "4".into());
    oob_rot.insert("range_end".into(), "64".into());
    assert!(hooks
        .transform_reverse(gbakit_save::TRANSFORM_DYNAMIC_ROTATE, &buf, &oob_rot)
        .is_err());
}

#[test]
fn copy_group_mirror_sync_via_schema_patch() {
    let def = gba_saves::find("A2UJ")
        .expect("lookup A2UJ")
        .expect("A2UJ save definition must exist");
    assert!(
        !def.copy_groups.is_empty(),
        "A2UJ must declare mirror copy_groups"
    );

    let raw = build_synthetic_valid_save(&def);
    assert!(verify_save(&def, &raw).expect("verify").valid);

    // Edit ONLY the primary field in the `mother2_slot0_status` copy_group.
    let patched = gbakit_save::patch_save_via_schema(
        &def,
        &raw,
        &[FieldEdit::new(
            "mother2_slot0_status_primary",
            Value::UInt(42),
        )],
    )
    .expect("patch_save_via_schema must succeed");

    // Verify mirror slot was automatically synchronized to 42 and all checksums re-signed.
    let decoded = gbakit_save::decode_save_via_schema(&def, &patched).expect("decode patched");
    let obj = decoded.value.as_object().expect("object root");
    assert_eq!(obj.get("mother2_slot0_status_primary"), Some(&Value::UInt(42)));
    assert_eq!(obj.get("mother2_slot0_status_mirror"), Some(&Value::UInt(42)));

    assert!(verify_save(&def, &patched).expect("post-patch verify_save").valid);
    assert!(
        gbakit_save::verify_save_via_schema(&def, &patched)
            .expect("post-patch verify_save_via_schema")
            .ok
    );
}

#[test]
fn flagship_enriched_schemas_export_roundtrip_and_safe_repair() {
    // Each tuple: (id, min_fields, editable_scalar_field, new_u64_value)
    let cases: &[(&str, usize, &str, u64)] = &[
        ("bpee", 13, "play_time_hours", 123),
        ("bpge", 14, "play_time_hours", 234),
        ("axve", 14, "play_time_minutes", 45),
        ("axpe", 14, "play_time_seconds", 30),
        ("agse", 11, "sector0_save_counter", 77),
        ("amte", 13, "header_language", 2),
        ("bmxe", 11, "slot0_difficulty", 2),
        ("a2ce", 12, "slot0_play_time_frames", 18000),
        ("b3se", 16, "language_id", 3),
        ("b4ze", 13, "slot0_header_version", 2),
        ("amze", 10, "slot1_flags", 5),
        ("bm5e", 8, "sector0_save_counter", 9),
        ("bzpe", 13, "pl_endless_level", 12),
        // Wave 2 flagship enrichment (+23 titles, 36 total)
        ("aame", 21, "slot0_level", 42),
        ("ache", 21, "slot_0_summary_play_time_frames", 3600),
        ("b8ke", 7, "kirby_lives", 5),
        ("azle", 14, "rupees", 250),
        ("u3ie", 8, "system_region_timezone", 3),
        ("amae", 31, "mario_bros_max_phase", 12),
        ("aa2e", 18, "global_high_score", 4200),
        ("a3ae", 16, "global_high_score", 42000),
        ("ax4e", 19, "global_ereader_level0_status", 42),
        ("a88e", 18, "slot1_coins", 420),
        ("asoe", 23, "chao_garden_rings", 420),
        ("agfe", 17, "sector0_save_counter", 42),
        ("avse", 20, "slot0_play_time_frames", 42),
        ("bz4e", 17, "header_config_word0", 42),
        ("bz5e", 16, "slot0_payload_word0", 42),
        ("bz6e", 15, "slot1_main_header_word", 42),
        ("afxe", 19, "unit0_level", 42),
        ("ae7e", 21, "slot1_turn_number", 15),
        ("be8e", 23, "slot1_party_gold", 50000),
        ("atoe", 18, "play_time_hours", 12),
        ("awre", 25, "profile_rank_points", 120),
        ("ae2e", 18, "megaman_max_hp", 500),
        ("a6be", 20, "bugfrags_count", 123),
    ];

    for &(id, min_fields, field_name, new_val) in cases {
        let def = gba_saves::find(id)
            .unwrap_or_else(|e| panic!("[{id}] find failed: {e}"))
            .unwrap_or_else(|| panic!("[{id}] definition missing"));
        assert!(
            def.fields.len() >= min_fields,
            "[{id}] expected at least {min_fields} fields, got {}",
            def.fields.len()
        );

        // 1. Export to formatkit-schema JSON and round-trip.
        let schema = def
            .to_schema_doc()
            .unwrap_or_else(|e| panic!("[{id}] to_schema_doc failed: {e}"));
        let json = schema
            .to_json()
            .unwrap_or_else(|e| panic!("[{id}] to_json failed: {e}"));
        let reparsed = SchemaDoc::from_json(&json)
            .unwrap_or_else(|e| panic!("[{id}] from_json failed: {e}"));
        assert_eq!(schema, reparsed, "[{id}] SchemaDoc JSON round-trip mismatch");

        // Verify the target field is exported in the schema document.
        let exported_names: HashSet<&str> = match &schema.body {
            formatkit_schema::BodySpec::SparseFields { fields } => {
                fields.iter().map(|f| f.name.as_str()).collect()
            }
            other => panic!("[{id}] expected SparseFields body, got {other:?}"),
        };
        assert!(
            exported_names.contains(field_name),
            "[{id}] exported schema missing field `{field_name}`"
        );

        // 2. Build a synthetic valid save and perform a typed field edit via both
        //    gbakit_save::set_field and formatkit_schema::patch_save_via_schema.
        let raw = build_synthetic_valid_save(&def);
        let field_spec = def
            .fields
            .iter()
            .find(|f| f.name == field_name)
            .unwrap_or_else(|| panic!("[{id}] field `{field_name}` not found"));

        let fval = match field_spec.field_type {
            FieldType::U8 => gbakit_save::FieldValue::U8(new_val as u8),
            FieldType::U16Le => gbakit_save::FieldValue::U16(new_val as u16),
            FieldType::U32Le => gbakit_save::FieldValue::U32(new_val as u32),
            other => panic!("[{id}] unexpected test field type {other:?}"),
        };

        let mut direct_buf = raw.clone();
        gbakit_save::set_field(&def, &mut direct_buf, field_name, fval, !def.checksums.is_empty())
            .unwrap_or_else(|e| panic!("[{id}] set_field({field_name}) failed: {e}"));

        let schema_buf = gbakit_save::patch_save_via_schema(
            &def,
            &raw,
            &[FieldEdit::new(field_name, Value::UInt(new_val))],
        )
        .unwrap_or_else(|e| panic!("[{id}] patch_save_via_schema({field_name}) failed: {e}"));

        assert_eq!(
            direct_buf, schema_buf,
            "[{id}] set_field vs patch_save_via_schema byte mismatch"
        );

        // Decode back via schema and confirm the edited value.
        let decoded = gbakit_save::decode_save_via_schema(&def, &schema_buf)
            .unwrap_or_else(|e| panic!("[{id}] decode_save_via_schema failed: {e}"));
        let obj = decoded.value.as_object().expect("decoded object root");
        assert_eq!(
            obj.get(field_name),
            Some(&Value::UInt(new_val)),
            "[{id}] decoded value mismatch for `{field_name}`"
        );

        // 3. For definitions with checksums, corrupt a checksum byte and verify
        //    fix_checksums_safe repairs it cleanly.
        if !def.checksums.is_empty() {
            let mut corrupted = schema_buf.clone();
            let cs_off = def.checksums[0].stored_offset;
            let raw_off = if def.eeprom_rev8 {
                (cs_off & !7) | (7 - (cs_off & 7))
            } else {
                cs_off
            };
            corrupted[raw_off] ^= 0xFF;
            assert!(
                !verify_save(&def, &corrupted).unwrap().valid,
                "[{id}] corrupted checksum unexpectedly verified valid"
            );
            gbakit_save::fix_checksums_safe(&def, &mut corrupted)
                .unwrap_or_else(|e| panic!("[{id}] fix_checksums_safe failed: {e}"));
            assert!(
                verify_save(&def, &corrupted).unwrap().valid,
                "[{id}] post-repair verify_save failed"
            );
            assert!(
                gbakit_save::verify_save_via_schema(&def, &corrupted)
                    .unwrap()
                    .ok,
                "[{id}] post-repair verify_save_via_schema failed"
            );
        }
    }
}

#[test]
fn corpus_1451_zero_editable_fields_overlap_magic_or_checksums() {
    let defs = gba_saves::all().expect("all embedded save definitions must load");
    assert_eq!(defs.len(), 1451, "expected 1,451 embedded save definitions");

    for def in &defs {
        let mut protected: Vec<(usize, usize, String)> = Vec::new();
        for (i, sig) in def.magic_signatures.iter().enumerate() {
            protected.push((
                sig.offset,
                sig.offset + sig.bytes.len(),
                format!("magic_signatures[{i}]"),
            ));
        }
        for cs in &def.checksums {
            protected.push((
                cs.stored_offset,
                cs.stored_offset + cs.algorithm.width(),
                format!("checksum({})", cs.name),
            ));
        }
        if protected.is_empty() {
            continue;
        }

        let schema = def
            .to_schema_doc()
            .unwrap_or_else(|e| panic!("[{}] to_schema_doc failed: {e}", def.id));
        let fields = match &schema.body {
            formatkit_schema::BodySpec::SparseFields { fields } => fields,
            other => panic!("[{}] expected SparseFields body, got {other:?}", def.id),
        };

        assert_eq!(
            def.fields.len(),
            fields.len(),
            "[{}] schema field count mismatch",
            def.id
        );
        for (raw_field, schema_field) in def.fields.iter().zip(fields.iter()) {
            let f_start = raw_field.offset;
            let f_end = raw_field.offset + raw_field.size;
            let is_editable = schema_field.ui.as_ref().is_none_or(|ui| ui.editable);
            if !is_editable {
                continue;
            }
            for (ps, pe, label) in &protected {
                assert!(
                    !(f_start < *pe && f_end > *ps),
                    "[{}] editable field `{}` (0x{f_start:X}..0x{f_end:X}) overlaps {label} (0x{ps:X}..0x{pe:X})",
                    def.id,
                    raw_field.name,
                );
            }
        }
    }
}
