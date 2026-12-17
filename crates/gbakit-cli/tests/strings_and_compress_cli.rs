//! Integration tests for:
//! - `gbakit assets strings` + `.strings.json` bulk replacement in `assets replace` & `assets replace-batch`
//! - `gbakit compress list | decode | encode` across all 26 `compress.*` codecs + legacy `decode-*` compatibility

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

use gbakit::rom::{fix_header_checksum, AgbHeader};

static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let id = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let path = std::env::temp_dir().join(format!("gbakit_str_cmp_{tag}_{pid}_{id}"));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn gbakit_bin() -> &'static str {
    env!("CARGO_BIN_EXE_gbakit")
}

fn run(args: &[&str]) -> Output {
    Command::new(gbakit_bin())
        .args(args)
        .output()
        .expect("spawn gbakit")
}

fn run_ok_json(args: &[&str]) -> serde_json::Value {
    let out = run(args);
    assert!(
        out.status.success(),
        "gbakit {args:?} failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).expect("valid JSON stdout")
}

fn p(path: &Path) -> &str {
    path.to_str().expect("utf-8 path")
}

fn make_synthetic_rom(size: usize, free_start: usize) -> Vec<u8> {
    let mut rom = vec![0u8; size];
    rom[0xA0..0xAC].copy_from_slice(b"STRTESTGBA\0\0");
    rom[0xAC..0xB0].copy_from_slice(b"BSTE");
    rom[0xB0..0xB2].copy_from_slice(b"01");
    rom[0xB2] = 0x96;
    rom[free_start..].fill(0xFF);
    fix_header_checksum(&mut rom).expect("fix header checksum");
    rom
}

fn write_u32_le(buf: &mut [u8], off: usize, val: u32) {
    buf[off..off + 4].copy_from_slice(&val.to_le_bytes());
}

fn read_u32_le(buf: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
}

fn make_asset_map_json(rom_len: usize, entries: serde_json::Value) -> String {
    serde_json::to_string_pretty(&serde_json::json!({
        "schema": "formatkit.asset-map.v1",
        "schema_version": 1,
        "kit": "gbakit",
        "media": {
            "kind": "flat-rom",
            "total_bytes": rom_len,
            "fingerprint": {
                "rom_sha256": "0000000000000000000000000000000000000000000000000000000000000000"
            }
        },
        "entries": entries
    }))
    .expect("serialize asset map")
}

// =============================================================================
// Part A: `gbakit assets strings` + `.strings.json` in `replace` / `replace-batch`
// =============================================================================

#[test]
fn assets_strings_and_replace_in_place_and_relocate_round_trip() {
    let dir = TempDir::new("strings_replace");
    let rom_path = dir.path.join("test.gba");
    let map_path = dir.path.join("map.json");
    let strings_path = dir.path.join("dialog.strings.json");
    let out_in_place = dir.path.join("out_in_place.gba");
    let out_reloc = dir.path.join("out_reloc.gba");

    let mut rom = make_synthetic_rom(0x2_0000, 0x1_0000);
    let block_off = 0x1000usize;
    let ptr_off = 0x400usize;
    let block_bytes = b"HERO\0\0\0\0MAGE\0\0\0\0DRAGON\0\0";
    rom[block_off..block_off + block_bytes.len()].copy_from_slice(block_bytes);
    write_u32_le(&mut rom, ptr_off, 0x0800_0000 + block_off as u32);
    fix_header_checksum(&mut rom).expect("fix checksum");
    fs::write(&rom_path, &rom).expect("write rom");

    let map_json = make_asset_map_json(
        rom.len(),
        serde_json::json!([
            {
                "id": "dialog_block",
                "status": "mapped",
                "offset": block_off,
                "size": block_bytes.len(),
                "references": [
                    { "at": ptr_off, "width": 4, "endian": "le", "form": "absolute" }
                ]
            }
        ]),
    );
    fs::write(&map_path, &map_json).expect("write map");

    // 1. Extract delimited strings to .strings.json
    let receipt = run_ok_json(&[
        "--json",
        "assets",
        "strings",
        p(&rom_path),
        p(&map_path),
        "--id",
        "dialog_block",
        "-o",
        p(&strings_path),
    ]);
    assert_eq!(receipt["schema"], "gbakit.strings.v1");
    assert_eq!(receipt["entry_id"], "dialog_block");
    assert_eq!(receipt["table"], "ascii");
    assert_eq!(receipt["terminator"], "00");
    assert_eq!(receipt["string_count"], 3);

    let mut bundle: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&strings_path).expect("read strings.json"))
            .expect("parse strings.json");
    assert_eq!(bundle["strings"][0]["text"], "HERO");
    assert_eq!(bundle["strings"][0]["offset"], 0);
    assert_eq!(bundle["strings"][0]["rom_offset"], block_off);
    assert_eq!(bundle["strings"][0]["capacity"], 8);
    assert_eq!(bundle["strings"][1]["text"], "MAGE");
    assert_eq!(bundle["strings"][1]["offset"], 8);
    assert_eq!(bundle["strings"][1]["capacity"], 8);
    assert_eq!(bundle["strings"][2]["text"], "DRAGON");
    assert_eq!(bundle["strings"][2]["offset"], 16);
    assert_eq!(bundle["strings"][2]["capacity"], 8);

    // 2. Edit in-place (within 8-byte slots) and replace
    bundle["strings"][0]["text"] = serde_json::json!("KNIGHT");
    bundle["strings"][1]["text"] = serde_json::json!("WIZ");
    fs::write(
        &strings_path,
        serde_json::to_string_pretty(&bundle).expect("serialize bundle"),
    )
    .expect("write edited strings.json");

    let rep_json = run_ok_json(&[
        "--json",
        "assets",
        "replace",
        p(&rom_path),
        "--asset-map",
        p(&map_path),
        "--id",
        "dialog_block",
        "--input",
        p(&strings_path),
        "-o",
        p(&out_in_place),
    ]);
    assert_eq!(rep_json["relocated"], false);
    assert_eq!(rep_json["written_offset"], block_off);
    assert_eq!(rep_json["written_bytes"], block_bytes.len());

    let patched_rom = fs::read(&out_in_place).expect("read patched rom");
    assert_eq!(
        &patched_rom[block_off..block_off + 24],
        b"KNIGHT\0\0WIZ\0\0\0\0\0DRAGON\0\0"
    );
    let hdr = AgbHeader::parse(&patched_rom).expect("parse header");
    assert!(hdr.is_valid(), "0xBD header checksum must remain valid");

    // 3. Overflowing an in-place slot without packed mode must fail cleanly
    bundle["strings"][0]["text"] = serde_json::json!("OVERFLOWING_TITLE");
    fs::write(
        &strings_path,
        serde_json::to_string_pretty(&bundle).expect("serialize overflow bundle"),
    )
    .expect("write overflow bundle");
    let fail_out = run(&[
        "assets",
        "replace",
        p(&rom_path),
        "--asset-map",
        p(&map_path),
        "--id",
        "dialog_block",
        "--input",
        p(&strings_path),
        "-o",
        p(&out_reloc),
    ]);
    assert!(!fail_out.status.success(), "in-place overflow should fail");
    let stderr = String::from_utf8_lossy(&fail_out.stderr);
    assert!(
        stderr.contains("overflows slot capacity"),
        "expected slot capacity error, got: {stderr}"
    );

    // 4. Switch to packed mode + --allow-relocate -> relocates into 0xFF free space & patches pointer
    bundle["mode"] = serde_json::json!("packed");
    fs::write(
        &strings_path,
        serde_json::to_string_pretty(&bundle).expect("serialize packed bundle"),
    )
    .expect("write packed bundle");
    let reloc_json = run_ok_json(&[
        "--json",
        "assets",
        "replace",
        p(&rom_path),
        "--asset-map",
        p(&map_path),
        "--id",
        "dialog_block",
        "--input",
        p(&strings_path),
        "--allow-relocate",
        "-o",
        p(&out_reloc),
    ]);
    assert_eq!(reloc_json["relocated"], true);
    let new_off = reloc_json["written_offset"].as_u64().expect("u64") as usize;
    assert!(new_off >= 0x1_0000, "should relocate into free space >= 0x10000");

    let reloc_rom = fs::read(&out_reloc).expect("read relocated rom");
    assert_eq!(
        read_u32_le(&reloc_rom, ptr_off),
        0x0800_0000 + new_off as u32,
        "ROM pointer must be updated to relocated offset"
    );
    let hdr_reloc = AgbHeader::parse(&reloc_rom).expect("parse relocated header");
    assert!(hdr_reloc.is_valid(), "0xBD checksum must be valid after relocation");
    assert!(
        reloc_rom[new_off..new_off + 18].starts_with(b"OVERFLOWING_TITLE\0"),
        "relocated stream must contain new packed string"
    );
}

#[test]
fn assets_replace_batch_with_pokemon_charmap_strings_and_code_mod() {
    let dir = TempDir::new("strings_batch");
    let rom_path = dir.path.join("poke.gba");
    let map_path = dir.path.join("map.json");
    let strings_path = dir.path.join("poke.strings.json");
    let spec_path = dir.path.join("batch.json");
    let out_rom = dir.path.join("patched.gba");

    let cm = gbakit::text::Charmap::builtin("pokemon-gen3-en").expect("pokemon charmap");
    let mut block = Vec::new();
    for s in ["PIKACHU", "CHARIZARD"] {
        let mut enc = cm.encode(s).expect("encode");
        enc.push(0xFF);
        while enc.len() < 12 {
            enc.push(0xFF);
        }
        block.extend_from_slice(&enc);
    }

    let mut rom = make_synthetic_rom(0x2_0000, 0x1_0000);
    let block_off = 0x2000usize;
    rom[block_off..block_off + block.len()].copy_from_slice(&block);
    rom[0x800..0x802].copy_from_slice(&[0x12, 0x34]);
    fix_header_checksum(&mut rom).expect("fix checksum");
    fs::write(&rom_path, &rom).expect("write rom");

    let map_json = make_asset_map_json(
        rom.len(),
        serde_json::json!([
            {
                "id": "poke_names",
                "status": "mapped",
                "offset": block_off,
                "size": block.len()
            }
        ]),
    );
    fs::write(&map_path, &map_json).expect("write map");

    // Extract with --table pokemon-gen3-en (auto-detects 0xFF terminator)
    let receipt = run_ok_json(&[
        "--json",
        "assets",
        "strings",
        p(&rom_path),
        p(&map_path),
        "--id",
        "poke_names",
        "--table",
        "pokemon-gen3-en",
        "-o",
        p(&strings_path),
    ]);
    assert_eq!(receipt["terminator"], "FF");
    assert_eq!(receipt["string_count"], 2);

    let mut bundle: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&strings_path).expect("read strings"))
            .expect("parse strings");
    assert_eq!(bundle["strings"][0]["text"], "PIKACHU");
    assert_eq!(bundle["strings"][1]["text"], "CHARIZARD");

    // Edit record 0 only
    bundle["strings"][0]["text"] = serde_json::json!("RAICHU");
    fs::write(
        &strings_path,
        serde_json::to_string_pretty(&bundle).expect("serialize"),
    )
    .expect("write strings");

    // Apply via replace-batch alongside a raw code_mod
    let spec = serde_json::json!({
        "code_mods": [
            { "label": "patch_flag", "offset": "0x800", "bytes": "AB CD", "expected": "12 34" }
        ],
        "replacements": [
            { "id": "poke_names", "input": "poke.strings.json" }
        ]
    });
    fs::write(
        &spec_path,
        serde_json::to_string_pretty(&spec).expect("serialize spec"),
    )
    .expect("write spec");

    let batch_receipt = run_ok_json(&[
        "--json",
        "assets",
        "replace-batch",
        p(&rom_path),
        p(&map_path),
        "--spec",
        p(&spec_path),
        "-o",
        p(&out_rom),
    ]);
    assert_eq!(batch_receipt["code_mods_applied"].as_array().unwrap().len(), 1);
    assert_eq!(batch_receipt["entries"].as_array().unwrap().len(), 1);

    let patched = fs::read(&out_rom).expect("read patched");
    assert_eq!(&patched[0x800..0x802], &[0xAB, 0xCD]);
    assert!(AgbHeader::parse(&patched).expect("header").is_valid());

    // Re-extract via `assets strings` to stdout and verify round-trip
    let reextracted = run_ok_json(&[
        "assets",
        "strings",
        p(&out_rom),
        p(&map_path),
        "--id",
        "poke_names",
        "--table",
        "pokemon-gen3-en",
    ]);
    assert_eq!(reextracted["strings"][0]["text"], "RAICHU");
    assert_eq!(reextracted["strings"][1]["text"], "CHARIZARD");
}

// =============================================================================
// Part B: Full 26-Codec `gbakit compress list | decode | encode` + Legacy Compat
// =============================================================================

#[test]
fn compress_list_reports_all_85_codecs() {
    let payload = run_ok_json(&["--json", "compress", "list"]);
    assert_eq!(payload["count"], 85);
    let codecs = payload["codecs"].as_array().expect("codecs array");
    assert_eq!(codecs.len(), 85);

    let ids: Vec<&str> = codecs
        .iter()
        .map(|c| c["id"].as_str().expect("id str"))
        .collect();
    for expected in [
        "compress.bios-lz77",
        "compress.bios-lz11",
        "compress.bios-rle",
        "compress.bios-huffman",
        "compress.bios-diff",
        "compress.rle-excl",
        "compress.sgga",
        "compress.at4p",
        "compress.griptonite-m3",
        "compress.griptonite-huff",
        "compress.sting-lz16",
        "compress.a2m-lzss",
        "compress.bpe",
        "compress.natsume-le",
        "compress.ez00",
        "compress.nsp8",
        "compress.rnc2",
        "compress.humansoft-lz",
        "compress.winkysoft-lz",
        "compress.lha-lh5",
        "compress.artoon-pack",
        "compress.treasure-lz",
        "compress.crawfish-lznp",
        "compress.impa",
        "compress.rare-huff50",
        "compress.rare-ahuff",
        "compress.jorudan-lz",
        "compress.ecd-lzss",
        "compress.culture-brain-lz",
        "studio.vv-rle-tilemap",
        "audio.exient-dpcm4",
        "compress.eighting-4bpp",
        "compress.mindseye-lz",
        "compress.konami-mugenborg-lz",
        "compress.in2games-lzss",
        "compress.shinen-lzss",
        "compress.visual-impact-rnc2",
        "compress.helixe-bitmask-rle",
        "compress.razorback-pucrunch",
        "compress.mobius-lz12",
        "compress.silicon-dreams-rle",
        "compress.tose-70",
        "compress.hudson-80",
        "compress.majesco-nibble-rle",
        "compress.metro3d-rle",
        "compress.mobius-rle",
        "compress.eighting-lz",
        "compress.stellvia-f2",
        "compress.av-chas",
        "compress.spd1-rle",
        "compress.youkaidou-lzss",
        "compress.takara-dpcm",
        "compress.tonkinhouse-lz",
        "compress.konami-lzff",
        "compress.tdk-be24-lz",
        "compress.banpresto-fc-lz",
        "compress.shinen-lzsh",
        "compress.mobius-lz",
        "compress.refpack",
        "compress.raylight-pucrunch",
        "compress.griptonite-lzrle",
        "compress.raw-lh5",
        "compress.will-pack",
        "compress.ff6-lzss",
        "compress.tose-mdtp",
        "compress.artoon-be24-lzss",
        "compress.zlib-notrailer",
        "compress.namco-dict13",
        "compress.vanguard-lzss",
        "compress.srw-affine",
        "compress.konami-kce-lz",
        "compress.konami-kce-lz4",
        "compress.ns-lz",
        "compress.capcom-rmf-lz",
        "compress.griptonite-lzrle-v1",
        "compress.pocket-aplib",
        "compress.webfoot-lz",
        "compress.camelot-lz",
        "compress.pucrunch",
        "compress.alphadream-lz",
        "compress.visual-impact-lz87",
        "compress.gzip",
        "compress.zlib",
        "compress.rfx-rar20",
        "compress.eurocom-edl",
    ] {
        assert!(ids.contains(&expected), "missing codec {expected}");
    }

    for c in codecs {
        assert_eq!(c["decode"], true);
        assert!(c["encode"].is_boolean());
        assert!(!c["aliases"].as_array().unwrap().is_empty());
    }
}

#[test]
fn compress_encode_decode_round_trip_bios_and_studio_codecs() {
    let dir = TempDir::new("compress_rt");
    let raw_path = dir.path.join("sample.bin");
    // Even-length repetitive payload suitable for all BIOS (including diff16) and studio codecs
    let sample = b"FormatKit GBA 26-codec CLI round-trip payload 0123456789ABCDEF!!".repeat(4);
    assert_eq!(sample.len() % 2, 0);
    fs::write(&raw_path, &sample).expect("write sample");

    let codecs_to_test = [
        ("bios-lz77", "compress.bios-lz77"),
        ("bios-lz77-vram", "compress.bios-lz77"),
        ("bios-lz11", "compress.bios-lz11"),
        ("bios-rle", "compress.bios-rle"),
        ("bios-huff4", "compress.bios-huffman"),
        ("bios-huff8", "compress.bios-huffman"),
        ("bios-diff8", "compress.bios-diff"),
        ("bios-diff16", "compress.bios-diff"),
        ("rle-excl", "compress.rle-excl"),
        ("sgga", "compress.sgga"),
        ("at4p", "compress.at4p"),
        ("griptonite-m3", "compress.griptonite-m3"),
        ("griptonite-huff", "compress.griptonite-huff"),
        ("sting-lz16", "compress.sting-lz16"),
        ("a2m-lzss", "compress.a2m-lzss"),
        ("bpe", "compress.bpe"),
        ("natsume-le", "compress.natsume-le"),
        ("ez00", "compress.ez00"),
        ("nsp8", "compress.nsp8"),
        ("rnc2", "compress.rnc2"),
        ("humansoft-lz", "compress.humansoft-lz"),
        ("winkysoft-lz", "compress.winkysoft-lz"),
        ("lha-lh5", "compress.lha-lh5"),
        ("webfoot-lz", "compress.webfoot-lz"),
        ("camelot-lz", "compress.camelot-lz"),
        ("pucrunch", "compress.pucrunch"),
        ("alphadream-lz", "compress.alphadream-lz"),
        ("visual-impact-lz87", "compress.visual-impact-lz87"),
        ("gzip", "compress.gzip"),
        ("zlib", "compress.zlib"),
        ("eighting-4bpp", "compress.eighting-4bpp"),
        ("mindseye-lz", "compress.mindseye-lz"),
        ("konami-mugenborg-lz", "compress.konami-mugenborg-lz"),
        ("eighting-lz", "compress.eighting-lz"),
        ("stellvia-f2", "compress.stellvia-f2"),
        ("av-chas", "compress.av-chas"),
        ("av-chac", "compress.av-chas"),
        ("konami-lzff", "compress.konami-lzff"),
        ("tdk-be24-lz", "compress.tdk-be24-lz"),
        ("banpresto-fc-lz", "compress.banpresto-fc-lz"),
        ("shinen-lzsh", "compress.shinen-lzsh"),
        ("mobius-lz", "compress.mobius-lz"),
        ("refpack", "compress.refpack"),
        ("raylight-pucrunch", "compress.raylight-pucrunch"),
        ("griptonite-lzrle", "compress.griptonite-lzrle"),
        ("raw-lh5", "compress.raw-lh5"),
        ("will-pack", "compress.will-pack"),
        ("ff6-lzss", "compress.ff6-lzss"),
        ("tose-mdtp", "compress.tose-mdtp"),
        ("artoon-be24-lzss", "compress.artoon-be24-lzss"),
        ("zlib-notrailer", "compress.zlib-notrailer"),
    ];

    for (codec_arg, expected_canonical) in codecs_to_test {
        let enc_path = dir.path.join(format!("{codec_arg}.cmp"));
        let dec_path = dir.path.join(format!("{codec_arg}.dec"));

        let enc_json = run_ok_json(&[
            "--json",
            "compress",
            "encode",
            "--codec",
            codec_arg,
            p(&raw_path),
            "-o",
            p(&enc_path),
        ]);
        assert_eq!(enc_json["codec"], expected_canonical);
        assert_eq!(enc_json["input_bytes"], sample.len());
        let enc_bytes = fs::read(&enc_path).expect("read encoded");
        assert_eq!(enc_json["output_bytes"], enc_bytes.len());

        let dec_json = run_ok_json(&[
            "--json",
            "compress",
            "decode",
            "--codec",
            expected_canonical,
            p(&enc_path),
            "-o",
            p(&dec_path),
        ]);
        assert_eq!(dec_json["codec"], expected_canonical);
        assert_eq!(dec_json["input_bytes"], enc_bytes.len());
        assert!(dec_json["compressed_len"].as_u64().unwrap() > 0);
        assert_eq!(dec_json["output_bytes"], sample.len());

        let dec_bytes = fs::read(&dec_path).expect("read decoded");
        assert_eq!(
            dec_bytes, sample,
            "round-trip mismatch for codec {codec_arg} ({expected_canonical})"
        );
    }

    // Verify --offset decoding from an embedded stream inside a larger container
    let rnc2_cmp = fs::read(dir.path.join("rnc2.cmp")).expect("read rnc2.cmp");
    let container_path = dir.path.join("container.bin");
    let mut container = vec![0xAAu8; 0x40];
    container.extend_from_slice(&rnc2_cmp);
    container.extend_from_slice(&[0x55u8; 0x20]);
    fs::write(&container_path, &container).expect("write container");

    let off_dec_path = dir.path.join("rnc2_from_offset.bin");
    let off_json = run_ok_json(&[
        "--json",
        "compress",
        "decode",
        "--codec",
        "rnc2",
        p(&container_path),
        "--offset",
        "0x40",
        "-o",
        p(&off_dec_path),
    ]);
    assert_eq!(off_json["offset"], 0x40);
    assert_eq!(off_json["compressed_len"], rnc2_cmp.len());
    assert_eq!(fs::read(&off_dec_path).expect("read"), sample);
}

#[test]
fn compress_force_guard_and_legacy_decode_lz77_compat() {
    let dir = TempDir::new("compress_guard_legacy");
    let raw_path = dir.path.join("in.bin");
    let cmp_path = dir.path.join("out.lz77");
    let dec_path = dir.path.join("out.dec");

    let sample = b"Legacy decode-lz77 compatibility check! ".repeat(4);
    fs::write(&raw_path, &sample).expect("write raw");

    // Encode once
    let _ = run_ok_json(&[
        "--json",
        "compress",
        "encode",
        "--codec",
        "bios-lz77",
        p(&raw_path),
        "-o",
        p(&cmp_path),
    ]);

    // Encoding again without --force must fail
    let fail_enc = run(&[
        "compress",
        "encode",
        "--codec",
        "bios-lz77",
        p(&raw_path),
        "-o",
        p(&cmp_path),
    ]);
    assert!(!fail_enc.status.success(), "overwrite without --force must fail");

    // Encoding again with --force succeeds
    let _ = run_ok_json(&[
        "--json",
        "compress",
        "encode",
        "--codec",
        "bios-lz77",
        p(&raw_path),
        "-o",
        p(&cmp_path),
        "--force",
    ]);

    // Decode once, then verify overwrite guard on decode
    let _ = run_ok_json(&[
        "--json",
        "compress",
        "decode",
        "--codec",
        "bios-lz77",
        p(&cmp_path),
        "-o",
        p(&dec_path),
    ]);
    let fail_dec = run(&[
        "compress",
        "decode",
        "--codec",
        "bios-lz77",
        p(&cmp_path),
        "-o",
        p(&dec_path),
    ]);
    assert!(!fail_dec.status.success(), "decode overwrite without --force must fail");

    // Legacy `gbakit compress decode-lz77 <FILE> <OFFSET> <OUT>` compatibility
    let lz_bytes = fs::read(&cmp_path).expect("read lz77");
    let container_path = dir.path.join("rom_stub.bin");
    let mut container = vec![0u8; 0x20];
    container.extend_from_slice(&lz_bytes);
    fs::write(&container_path, &container).expect("write stub");

    let legacy_out_path = dir.path.join("legacy.dec");
    let legacy_json = run_ok_json(&[
        "compress",
        "decode-lz77",
        p(&container_path),
        "0x20",
        p(&legacy_out_path),
    ]);
    assert_eq!(legacy_json["codec"], "decode-lz77");
    assert_eq!(legacy_json["offset"], "0x20");
    assert_eq!(legacy_json["decoded_bytes"], sample.len());
    assert_eq!(fs::read(&legacy_out_path).expect("read legacy dec"), sample);
}
