//! CI validation suite for all bundled flagship GBA RPG `gba.data.schema`
//! (`formatkit.schema/1`) packs under `schemas/data/*.schema.json`.
//!
//! Validates every bundled schema strictly without requiring retail ROMs:
//! - strict `formatkit_schema::SchemaDoc` deserialization (`deny_unknown_fields`)
//! - metadata, ROM identity `outer_guards`, non-overlapping field offsets within `stride`
//! - synthetic ROM construction satisfying all outer guards and field bounds
//! - 4-step `verify_schema_data` (parse, verify, decode, bit-exact no-op patch)
//! - full-tree no-op patch and 1-field mutation round-trip with unclaimed-byte conservation.

#![deny(unsafe_code)]

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use formatkit_core::Endian;
use formatkit_schema::{BodySpec, CountSpec, CoverageMode, FieldSpec, FieldType, GuardSpec, SchemaDoc};
use gbakit::schema_data::{
    decode_schema_json, parse_schema_value, patch_schema_json, verify_schema_data,
};
use serde_json::{json, Value};

fn field_width(ft: &FieldType) -> usize {
    match ft {
        FieldType::U8 | FieldType::I8 | FieldType::Bool => 1,
        FieldType::U16 | FieldType::I16 => 2,
        FieldType::U32 | FieldType::I32 | FieldType::F32 => 4,
        FieldType::U64 | FieldType::I64 | FieldType::F64 => 8,
        FieldType::Bytes { len }
        | FieldType::OpaqueBytes { len }
        | FieldType::FixedString { len, .. }
        | FieldType::TerminatedString { max_len: len, .. } => *len,
        other => panic!("unexpected field type in flagship data schema: {other:?}"),
    }
}

fn write_valid_field(buf: &mut [u8], field: &FieldSpec, alt: bool) {
    let min_val = field
        .bounds
        .as_ref()
        .and_then(|b| b.min)
        .unwrap_or(0.0);
    let max_val = field
        .bounds
        .as_ref()
        .and_then(|b| b.max)
        .unwrap_or(100.0);
    let base = min_val.ceil() as i64;
    let hi = max_val.floor() as i64;
    let val = if alt && base < hi { base + 1 } else { base };

    let off = field.offset;
    match &field.field_type {
        FieldType::U8 | FieldType::Bool => {
            buf[off] = val as u8;
        }
        FieldType::I8 => {
            buf[off] = (val as i8) as u8;
        }
        FieldType::U16 => {
            buf[off..off + 2].copy_from_slice(&(val as u16).to_le_bytes());
        }
        FieldType::I16 => {
            buf[off..off + 2].copy_from_slice(&(val as i16).to_le_bytes());
        }
        FieldType::U32 => {
            buf[off..off + 4].copy_from_slice(&(val as u32).to_le_bytes());
        }
        FieldType::I32 => {
            buf[off..off + 4].copy_from_slice(&(val as i32).to_le_bytes());
        }
        FieldType::Bytes { len } | FieldType::OpaqueBytes { len } => {
            buf[off..off + *len].fill(if alt { 0x22 } else { 0x11 });
        }
        other => panic!("unsupported field type for synthetic ROM fill: {other:?}"),
    }
}

fn build_synthetic_rom_for_schema(doc: &SchemaDoc) -> (Vec<u8>, usize, usize, usize) {
    let mut exact_size: Option<usize> = None;
    let mut has_game_code_guard = false;
    let mut has_version_guard = false;

    for g in &doc.outer_guards {
        match g {
            GuardSpec::ExactSize { bytes } => exact_size = Some(*bytes),
            GuardSpec::Magic { offset, bytes } if *offset == 0xAC && bytes.len() == 4 => {
                has_game_code_guard = true;
            }
            GuardSpec::Magic { offset, bytes } if *offset == 0xBC && bytes.len() == 1 => {
                has_version_guard = true;
            }
            _ => {}
        }
    }

    let rom_size = exact_size.expect("schema must declare outer_guards exact_size");
    assert!(
        has_game_code_guard,
        "schema `{}` must guard 4-byte GBA game code at 0xAC",
        doc.id
    );
    assert!(
        has_version_guard,
        "schema `{}` must guard 1-byte GBA ROM revision at 0xBC",
        doc.id
    );

    let (header_bytes, stride, count, fields) = match &doc.body {
        BodySpec::RecordTable {
            header_bytes,
            trailer_bytes,
            stride,
            count: CountSpec::Fixed { count },
            fields,
            ..
        } => {
            assert_eq!(*trailer_bytes, 0, "schema `{}` trailer_bytes", doc.id);
            (*header_bytes, *stride, *count, fields)
        }
        other => panic!(
            "schema `{}` expected fixed-count RecordTable, got {other:?}",
            doc.id
        ),
    };

    assert!(header_bytes >= 0xC0, "table offset inside GBA header");
    assert!(stride > 0, "stride must be nonzero");
    assert!(count > 0, "count must be nonzero");
    let table_end = header_bytes
        .checked_add(stride.checked_mul(count).expect("table size overflow"))
        .expect("table end overflow");
    assert!(
        table_end <= rom_size,
        "schema `{}` table 0x{header_bytes:X}..0x{table_end:X} exceeds ROM size 0x{rom_size:X}",
        doc.id
    );

    // Validate unique field names and non-overlapping byte ranges within each row.
    let mut names = BTreeSet::new();
    let mut claimed = vec![false; stride];
    for field in fields {
        assert!(!field.name.is_empty(), "empty field name in `{}`", doc.id);
        assert!(
            names.insert(field.name.as_str()),
            "duplicate field `{}` in `{}`",
            field.name,
            doc.id
        );
        let w = field_width(&field.field_type);
        assert!(
            field.offset + w <= stride,
            "field `{}` (offset {}, width {}) exceeds stride {} in `{}`",
            field.name,
            field.offset,
            w,
            stride,
            doc.id
        );
        for slot in &mut claimed[field.offset..field.offset + w] {
            assert!(
                !*slot,
                "overlapping field `{}` at byte inside row in `{}`",
                field.name,
                doc.id
            );
            *slot = true;
        }
    }

    // Build synthetic ROM with sentinel 0xA5 in all unclaimed bytes.
    let mut rom = vec![0xA5u8; rom_size];
    for g in &doc.outer_guards {
        if let GuardSpec::Magic { offset, bytes } = g {
            rom[*offset..*offset + bytes.len()].copy_from_slice(bytes);
        }
    }
    for row in 0..count {
        let row_start = header_bytes + row * stride;
        let row_slice = &mut rom[row_start..row_start + stride];
        for field in fields {
            write_valid_field(row_slice, field, false);
        }
    }

    (rom, header_bytes, stride, count)
}

#[test]
fn all_bundled_flagship_data_schemas_validate_and_roundtrip() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../schemas/data");
    assert!(
        dir.is_dir(),
        "missing bundled flagship schemas directory: {}",
        dir.display()
    );

    let mut schema_files: Vec<PathBuf> = fs::read_dir(&dir)
        .expect("read schemas/data")
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.ends_with(".schema.json"))
        })
        .collect();
    schema_files.sort();

    assert!(
        schema_files.len() >= 10,
        "expected at least 10 bundled flagship schemas, found {}",
        schema_files.len()
    );

    let mut seen_ids = BTreeSet::new();

    for path in &schema_files {
        let text = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
        let raw_json: Value = serde_json::from_str(&text)
            .unwrap_or_else(|e| panic!("parse JSON {}: {e}", path.display()));
        let doc = parse_schema_value(&raw_json)
            .unwrap_or_else(|e| panic!("strict SchemaDoc parse {}: {e}", path.display()));

        assert_eq!(doc.schema_version, "formatkit.schema/1");
        assert_eq!(doc.endian, Endian::Little);
        assert_eq!(doc.coverage, CoverageMode::Sparse);
        assert!(
            seen_ids.insert(doc.id.clone()),
            "duplicate schema id `{}`",
            doc.id
        );
        assert!(
            doc.metadata.description.as_deref().is_some_and(|s| !s.is_empty()),
            "schema `{}` missing description",
            doc.id
        );
        assert_eq!(
            doc.metadata.confidence.as_deref(),
            Some("confirmed"),
            "schema `{}` must have confirmed confidence",
            doc.id
        );
        assert!(
            doc.metadata.tags.iter().any(|t| t == "gba.data.schema"),
            "schema `{}` must include `gba.data.schema` tag",
            doc.id
        );

        let (synth_rom, header_bytes, stride, count) = build_synthetic_rom_for_schema(&doc);

        // 1. 4-step verification (parse + verify + decode + bit-exact no-op patch)
        let report = verify_schema_data(&raw_json, &synth_rom)
            .unwrap_or_else(|e| panic!("verify_schema_data failed for `{}`: {e}", doc.id));
        assert!(report.ok);
        assert!(report.outer_guards_ok);
        assert!(report.coverage_ok);
        assert!(report.issues.is_empty());

        // 2. Decode and check row count
        let (schema_id, decoded, claimed_bytes) = decode_schema_json(&raw_json, &synth_rom)
            .unwrap_or_else(|e| panic!("decode_schema_json failed for `{}`: {e}", doc.id));
        assert_eq!(schema_id, doc.id);
        assert!(claimed_bytes > 0);
        let rows = decoded["rows"]
            .as_array()
            .expect("decoded RecordTable must have `rows` array");
        assert_eq!(rows.len(), count);

        // 3. Full-tree no-op patch must be bit-exact
        let noop = patch_schema_json(&raw_json, &synth_rom, &decoded)
            .unwrap_or_else(|e| panic!("no-op patch failed for `{}`: {e}", doc.id));
        assert_eq!(
            noop, synth_rom,
            "no-op patch was not bit-exact for `{}`",
            doc.id
        );

        // 4. Single-field mutation on rows[0] modifies only targeted bytes
        let first_field = match &doc.body {
            BodySpec::RecordTable { fields, .. } => &fields[0],
            _ => unreachable!(),
        };
        let mut alt_row = vec![0u8; stride];
        write_valid_field(&mut alt_row, first_field, true);
        let orig_val = &rows[0][&first_field.name];
        let new_num = match orig_val.as_i64() {
            Some(v) => v + 1,
            None => orig_val.as_u64().expect("numeric first field") as i64 + 1,
        };
        let patched = patch_schema_json(
            &raw_json,
            &synth_rom,
            &json!([{
                "path": format!("rows[0].{}", first_field.name),
                "value": new_num
            }]),
        )
        .unwrap_or_else(|e| panic!("mutation patch failed for `{}`: {e}", doc.id));

        let width = field_width(&first_field.field_type);
        let target_start = header_bytes + first_field.offset;
        let target_end = target_start + width;
        let changed: Vec<usize> = synth_rom
            .iter()
            .zip(patched.iter())
            .enumerate()
            .filter_map(|(i, (a, b))| (a != b).then_some(i))
            .collect();
        assert!(
            !changed.is_empty() && changed.iter().all(|&i| i >= target_start && i < target_end),
            "schema `{}` mutation touched unexpected offsets: {:?} (expected within 0x{:X}..0x{:X})",
            doc.id,
            changed,
            target_start,
            target_end
        );

        let (_, redecoded, _) = decode_schema_json(&raw_json, &patched).unwrap();
        assert_eq!(redecoded["rows"][0][&first_field.name], json!(new_num));
        if count > 1 {
            assert_eq!(redecoded["rows"][1], rows[1]);
        }
    }
}
