use gbakit_save::{
    decode_save_via_schema, fix_checksums_safe, probe_loose_save, verify_save,
    verify_save_via_schema, MatchConfidence, SaveDefinition,
};
use serde_json::json;

fn magic_and_checksum_def() -> SaveDefinition {
    SaveDefinition::from_json(
        &json!({
            "id": "synthetic_magic_and_sum8",
            "game_code": "CK42",
            "title": "Synthetic Magic + Sum8 Save",
            "media": "eeprom512",
            "size_bytes": 512,
            "magic_signatures": [
                { "offset": 0, "bytes": [0x43, 0x4b, 0x34, 0x32], "description": "CK42 header" }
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
            "fields": []
        })
        .to_string(),
    )
    .expect("valid definition")
}

#[test]
fn valid_magic_and_checksum_establishes_exact_recognition_precedence() {
    let exact_def = magic_and_checksum_def();
    let magic_only_def = SaveDefinition::from_json(
        &json!({
            "id": "synthetic_magic_only_peer",
            "game_code": "CK43",
            "title": "Synthetic Magic-Only Peer",
            "media": "eeprom512",
            "size_bytes": 512,
            "magic_signatures": [
                { "offset": 0, "bytes": [0x43, 0x4b, 0x34, 0x32], "description": "Shared CK42 header" }
            ],
            "checksums": [
                {
                    "name": "mismatch_xor8",
                    "algorithm": "xor8",
                    "covered_start": 0,
                    "covered_end": 511,
                    "stored_offset": 511,
                    "seed": 0xAA
                }
            ],
            "fields": []
        })
        .to_string(),
    )
    .expect("valid peer definition");

    let mut img = [0u8; 512];
    img[0..4].copy_from_slice(b"CK42");
    img[4] = 0x11;
    fix_checksums_safe(&exact_def, &mut img).unwrap();

    // Exact match must outrank MagicOnly peer.
    let defs = [magic_only_def, exact_def.clone()];
    let matches = probe_loose_save(&img, &defs);
    assert!(!matches.is_empty());
    assert_eq!(matches[0].def.id, exact_def.id);
    assert_eq!(matches[0].confidence, MatchConfidence::Exact);
    assert!(matches[0].magic_matched);
    assert!(matches[0].checksums_valid);

    if matches.len() > 1 {
        assert!(matches[0].confidence > matches[1].confidence);
    }
}

#[test]
fn corrupt_magic_or_corrupt_checksum_refuses_full_validation() {
    let def = magic_and_checksum_def();
    let mut img = [0u8; 512];
    img[0..4].copy_from_slice(b"CK42");
    img[4] = 0x22;
    fix_checksums_safe(&def, &mut img).unwrap();

    assert!(verify_save(&def, &img).unwrap().valid);
    assert!(verify_save_via_schema(&def, &img).unwrap().ok);

    // 1. Corrupt checksum byte -> magics valid, checksums invalid -> full verification fails.
    let mut bad_csum = img;
    bad_csum[511] ^= 0x01;
    let rep_csum = verify_save(&def, &bad_csum).unwrap();
    assert!(!rep_csum.valid);
    assert!(rep_csum.magics.iter().all(|m| m.valid));
    assert!(!rep_csum.checksums.iter().all(|c| c.valid));
    assert!(!verify_save_via_schema(&def, &bad_csum).unwrap().ok);

    // 2. Corrupt magic byte and manually re-sign checksum -> checksum valid, magic invalid -> fails.
    let mut bad_magic = img;
    bad_magic[0] = b'X';
    let sum: u8 = bad_magic[..511]
        .iter()
        .fold(0u8, |acc, &b| acc.wrapping_add(b));
    bad_magic[511] = sum;

    let rep_magic = verify_save(&def, &bad_magic).unwrap();
    assert!(!rep_magic.valid);
    assert!(!rep_magic.magics.iter().all(|m| m.valid));
    assert!(rep_magic.checksums.iter().all(|c| c.valid));
    let schema_rep = verify_save_via_schema(&def, &bad_magic).unwrap();
    assert!(!schema_rep.ok);
    assert!(!schema_rep.inner_guards_ok);
}

#[test]
fn blank_zero_and_ff_images_are_rejected_under_gba_non_blank() {
    let def = SaveDefinition::from_json(
        &json!({
            "id": "synthetic_sum8_no_magic",
            "game_code": "BLK1",
            "title": "Synthetic Magicless Sum8 Save",
            "media": "eeprom512",
            "size_bytes": 512,
            "magic_signatures": [],
            "checksums": [
                {
                    "name": "sum8_tail",
                    "algorithm": "sum8",
                    "covered_start": 0,
                    "covered_end": 511,
                    "stored_offset": 511
                }
            ],
            "fields": []
        })
        .to_string(),
    )
    .expect("valid definition");

    for fill in [0x00u8, 0xffu8] {
        let blank = [fill; 512];
        assert!(probe_loose_save(&blank, std::slice::from_ref(&def)).is_empty());
        assert!(!verify_save(&def, &blank).unwrap().valid);
        assert!(!verify_save_via_schema(&def, &blank).unwrap().ok);
        assert!(decode_save_via_schema(&def, &blank).is_err());
    }

    // Active non-blank save with valid checksum is accepted.
    let mut active = [0u8; 512];
    active[1] = 42;
    fix_checksums_safe(&def, &mut active).unwrap();
    assert!(verify_save(&def, &active).unwrap().valid);
    assert!(verify_save_via_schema(&def, &active).unwrap().ok);
    assert!(decode_save_via_schema(&def, &active).is_ok());
    assert_eq!(
        probe_loose_save(&active, std::slice::from_ref(&def)).len(),
        1
    );
}

#[test]
fn blank_buffers_of_all_canonical_sizes_produce_zero_corpus_matches() {
    let defs = gba_saves::all().expect("load embedded corpus");
    assert_eq!(defs.len(), 1451);

    for size in [512usize, 8_192, 32_768, 65_536, 131_072] {
        for fill in [0x00u8, 0xffu8] {
            let blank = vec![fill; size];
            let matches = probe_loose_save(&blank, &defs);
            assert!(
                matches.is_empty(),
                "blank 0x{fill:02X} buffer ({size} bytes) falsely matched {} definitions",
                matches.len()
            );
        }
    }
}

#[test]
fn wrong_size_images_are_refused() {
    let def = magic_and_checksum_def();
    let mut valid = vec![0u8; 512];
    valid[0..4].copy_from_slice(b"CK42");
    valid[4] = 0x11;
    fix_checksums_safe(&def, &mut valid).unwrap();

    // Truncated image (256 < 512): verify_save errors with Truncated, schema verify fails outer guard.
    let truncated = &valid[..256];
    assert!(verify_save(&def, truncated).is_err());
    let trunc_schema = verify_save_via_schema(&def, truncated).unwrap();
    assert!(!trunc_schema.ok);
    assert!(!trunc_schema.outer_guards_ok);

    // Oversized image (1024 > 512): size_matches is false and valid is false; schema outer guard fails.
    let mut oversized = valid.clone();
    oversized.resize(1024, 0xFF);
    let over_rep = verify_save(&def, &oversized).unwrap();
    assert!(!over_rep.size_matches);
    assert!(!over_rep.valid);
    let over_schema = verify_save_via_schema(&def, &oversized).unwrap();
    assert!(!over_schema.ok);
    assert!(!over_schema.outer_guards_ok);
}
