use std::collections::HashSet;

use formatkit_schema::{FieldEdit, SchemaDoc, Value};
use gba_save::{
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

    // Encode to raw on-disk layout, then run gba_save::fix_checksums on raw.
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
            gba_save::SaveTransform::XorKeyMask {
                key_offset,
                key_width,
                ..
            } => protected.push((key_offset, key_offset + key_width)),
            gba_save::SaveTransform::DynamicRotate { shift_offset, .. } => {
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
        //    gba_save::verify_save and formatkit_schema::verify.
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
            "[{}] synthetic fixed save failed gba_save checksums: {gba_rep:?}",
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
            "[{}] synthetic fixed save failed gba_save magic_signatures: {gba_rep:?}",
            def.id
        );
        assert!(
            gba_rep.valid,
            "[{}] synthetic fixed save failed gba_save::verify_save: {gba_rep:?}",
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
        //    conservation and checksum re-signing) and confirm gba_save::verify_save PASSES.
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
            "[{}] gba_save::verify_save FAILED on schema-patched output: {post_gba:?}",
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
        .transform_forward(gba_save::TRANSFORM_XOR_KEY_MASK, &buf, &bad_xor)
        .is_err());

    // Empty range xor_key_mask
    let mut empty_xor = bad_xor.clone();
    empty_xor.insert("skip_key".into(), "true".into());
    empty_xor.insert("range_start".into(), "8".into());
    empty_xor.insert("range_end".into(), "8".into());
    assert!(hooks
        .transform_forward(gba_save::TRANSFORM_XOR_KEY_MASK, &buf, &empty_xor)
        .is_err());

    // Non-invertible dynamic_rotate: shift word overlaps rotated range
    let mut bad_rot = BTreeMap::new();
    bad_rot.insert("shift_offset".into(), "4".into());
    bad_rot.insert("shift_mask".into(), "0xFF".into());
    bad_rot.insert("range_start".into(), "0".into());
    bad_rot.insert("range_end".into(), "16".into());
    assert!(hooks
        .transform_forward(gba_save::TRANSFORM_DYNAMIC_ROTATE, &buf, &bad_rot)
        .is_err());

    // Out-of-bounds dynamic_rotate
    let mut oob_rot = BTreeMap::new();
    oob_rot.insert("shift_offset".into(), "0".into());
    oob_rot.insert("shift_mask".into(), "0xFF".into());
    oob_rot.insert("range_start".into(), "4".into());
    oob_rot.insert("range_end".into(), "64".into());
    assert!(hooks
        .transform_reverse(gba_save::TRANSFORM_DYNAMIC_ROTATE, &buf, &oob_rot)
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
    let patched = gba_save::patch_save_via_schema(
        &def,
        &raw,
        &[FieldEdit::new(
            "mother2_slot0_status_primary",
            Value::UInt(42),
        )],
    )
    .expect("patch_save_via_schema must succeed");

    // Verify mirror slot was automatically synchronized to 42 and all checksums re-signed.
    let decoded = gba_save::decode_save_via_schema(&def, &patched).expect("decode patched");
    let obj = decoded.value.as_object().expect("object root");
    assert_eq!(obj.get("mother2_slot0_status_primary"), Some(&Value::UInt(42)));
    assert_eq!(obj.get("mother2_slot0_status_mirror"), Some(&Value::UInt(42)));

    assert!(verify_save(&def, &patched).expect("post-patch verify_save").valid);
    assert!(
        gba_save::verify_save_via_schema(&def, &patched)
            .expect("post-patch verify_save_via_schema")
            .ok
    );
}
