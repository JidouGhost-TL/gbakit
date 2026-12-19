#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use formatkit_patch::ips::{ApplyOptions as IpsApplyOptions, Patch as IpsPatch};
use gbakit::asset_map::{
    sha256_hex, AssetEntry, AssetMap, AssetMapping, AssetStatus, MappingKind, MediaDescriptor,
    MediaFingerprint, MediaKind, StringOrVec, ASSET_MAP_KIT, ASSET_MAP_SCHEMA,
    ASSET_MAP_SCHEMA_VERSION,
};
use gbakit::gfx::{
    decode_image_rgba, decode_palette, decode_tile_4bpp, encode_tile_4bpp,
    render_bg_text_4bpp_rgba, rgb8_to_bgr555, ObjAttr, ObjColorMode, ObjMode, ObjShape,
    RawPngEncoder, ScrEntry, GBA_IO_SIZE, GBA_OAM_SIZE, GBA_OBJ_VRAM_OFFSET, GBA_PRAM_SIZE,
    GBA_SCREEN_HEIGHT, GBA_SCREEN_WIDTH, GBA_VRAM_SIZE,
};
use gbakit::patches::BpsPatch;
use gbakit::rom::compute_header_complement;
use serde_json::Value;

fn gbakit_bin() -> &'static str {
    env!("CARGO_BIN_EXE_gbakit")
}

fn run_cli(args: &[&str]) -> Output {
    Command::new(gbakit_bin())
        .args(args)
        .output()
        .expect("spawn gbakit")
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "gbakit_tl_cli_{}_{}_{}",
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

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn make_synthetic_rom(size: usize) -> Vec<u8> {
    let mut rom = vec![0u8; size];
    rom[0..4].copy_from_slice(&0xEA00_002Eu32.to_le_bytes());
    rom[0x04] = 0x24;
    rom[0xA0..0xAC].copy_from_slice(b"TLPRIMTEST  ");
    rom[0xAC..0xB0].copy_from_slice(b"ATLE");
    rom[0xB0..0xB2].copy_from_slice(b"01");
    rom[0xB2] = 0x96;
    rom[0xBD] = compute_header_complement(&rom[0xA0..0xBD]);
    rom
}

fn make_tilemap_rom_and_map() -> (Vec<u8>, AssetMap) {
    let mut rom = make_synthetic_rom(0x2000);

    // Palette at 0x200: 0=black, 1=red, 2=green, 3=blue.
    let pal_off = 0x200usize;
    let colors = [
        rgb8_to_bgr555(0, 0, 0),
        rgb8_to_bgr555(255, 0, 0),
        rgb8_to_bgr555(0, 255, 0),
        rgb8_to_bgr555(0, 0, 255),
    ];
    for (i, c) in colors.iter().enumerate() {
        rom[pal_off + i * 2..pal_off + i * 2 + 2].copy_from_slice(&c.to_le_bytes());
    }

    // Tileset at 0x300: 4 tiles (0=black, 1=red, 2=free, 3=free).
    let ts_off = 0x300usize;
    let t0 = encode_tile_4bpp(&[0u8; 64]).unwrap();
    let t1 = encode_tile_4bpp(&[1u8; 64]).unwrap();
    rom[ts_off..ts_off + 32].copy_from_slice(&t0);
    rom[ts_off + 32..ts_off + 64].copy_from_slice(&t1);

    // Tilemap 2x2 at 0x400: cells (0,0)=1, (1,0)=1, (0,1)=0, (1,1)=1.
    let tm_off = 0x400usize;
    let scr = [
        ScrEntry { tile_index: 1, h_flip: false, v_flip: false, palette_bank: 0 },
        ScrEntry { tile_index: 1, h_flip: false, v_flip: false, palette_bank: 0 },
        ScrEntry { tile_index: 0, h_flip: false, v_flip: false, palette_bank: 0 },
        ScrEntry { tile_index: 1, h_flip: false, v_flip: false, palette_bank: 0 },
    ];
    for (i, e) in scr.iter().enumerate() {
        rom[tm_off + i * 2..tm_off + i * 2 + 2].copy_from_slice(&e.to_u16().to_le_bytes());
    }

    let mut tm_params = BTreeMap::new();
    tm_params.insert("width".into(), gbakit::asset_map::AssetMapValue::UInt(2));
    tm_params.insert("height".into(), gbakit::asset_map::AssetMapValue::UInt(2));
    let mut tm_rels = BTreeMap::new();
    tm_rels.insert("tiles".into(), StringOrVec::One("tiles_0".into()));
    tm_rels.insert("palette".into(), StringOrVec::One("pal_0".into()));

    let mut ts_params = BTreeMap::new();
    ts_params.insert("bpp".into(), gbakit::asset_map::AssetMapValue::UInt(4));
    ts_params.insert(
        "free_tiles".into(),
        gbakit::asset_map::AssetMapValue::from_json(&serde_json::json!([{ "first": 2, "count": 2 }])),
    );

    let map = AssetMap {
        schema: ASSET_MAP_SCHEMA.into(),
        schema_version: ASSET_MAP_SCHEMA_VERSION,
        kit: ASSET_MAP_KIT.into(),
        media: MediaDescriptor {
            kind: MediaKind::FlatRom,
            fingerprint: MediaFingerprint {
                rom_sha256: Some(sha256_hex(&rom)),
                ..Default::default()
            },
            total_bytes: Some(rom.len() as u64),
            file_count: None,
        },
        free_space: Vec::new(),
        shared: None,
        entries: vec![
            AssetEntry {
                id: "pal_0".into(),
                path: None,
                offset: Some(pal_off as u64),
                lba: None,
                size: 32,
                reserved_capacity: None,
                sha256: None,
                status: AssetStatus::Mapped,
                format_id: Some("gfx.gba-palette".into()),
                entropy: None,
                code_refs: None,
                references: Vec::new(),
                mapping: None,
                verified: None,
            },
            AssetEntry {
                id: "tiles_0".into(),
                path: None,
                offset: Some(ts_off as u64),
                lba: None,
                size: 128,
                reserved_capacity: None,
                sha256: None,
                status: AssetStatus::Mapped,
                format_id: Some("gfx.gba-tiles-4bpp".into()),
                entropy: None,
                code_refs: None,
                references: Vec::new(),
                mapping: Some(AssetMapping {
                    kind: MappingKind::RawImage,
                    schema_ref: None,
                    params: Some(ts_params),
                    paired_with: None,
                    relations: BTreeMap::new(),
                    inner_format: None,
                    codec: None,
                    opaque_class: None,
                    evidence: None,
                    notes: None,
                }),
                verified: None,
            },
            AssetEntry {
                id: "map_0".into(),
                path: None,
                offset: Some(tm_off as u64),
                lba: None,
                size: 8,
                reserved_capacity: None,
                sha256: None,
                status: AssetStatus::Mapped,
                format_id: Some("gfx.gba-tilemap".into()),
                entropy: None,
                code_refs: None,
                references: Vec::new(),
                mapping: Some(AssetMapping {
                    kind: MappingKind::RawImage,
                    schema_ref: None,
                    params: Some(tm_params),
                    paired_with: None,
                    relations: tm_rels,
                    inner_format: None,
                    codec: None,
                    opaque_class: None,
                    evidence: None,
                    notes: None,
                }),
                verified: None,
            },
        ],
    };
    (rom, map)
}

#[test]
fn cli_checksum_verify_and_fix() {
    let dir = TempDir::new("checksum");
    let mut rom = make_synthetic_rom(512);
    let expected_chk = rom[0xBD];
    rom[0xBD] = expected_chk.wrapping_add(1); // Corrupt 0xBD.

    let rom_path = dir.path().join("bad.gba");
    fs::write(&rom_path, &rom).unwrap();

    // 1. Read-only mode reports invalid checksum.
    let out = run_cli(&["checksum", rom_path.to_str().unwrap(), "--json"]);
    assert_eq!(out.status.code(), Some(0));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["valid"], false);
    assert_eq!(v["fixed"], false);
    assert_eq!(v["checksum_header"], expected_chk.wrapping_add(1));
    assert_eq!(v["checksum_computed"], expected_chk);

    // 2. --fix without --output or --force is refused.
    let refused = run_cli(&["checksum", rom_path.to_str().unwrap(), "--fix"]);
    assert_ne!(refused.status.code(), Some(0));

    // 3. --fix --output writes repaired ROM.
    let fixed_path = dir.path().join("fixed.gba");
    let out_fix = run_cli(&[
        "checksum",
        rom_path.to_str().unwrap(),
        "--fix",
        "--output",
        fixed_path.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(out_fix.status.code(), Some(0));
    let vf: Value = serde_json::from_slice(&out_fix.stdout).unwrap();
    assert_eq!(vf["was_valid"], false);
    assert_eq!(vf["valid"], true);
    assert_eq!(vf["fixed"], true);
    assert_eq!(vf["checksum_after"], expected_chk);
    let fixed_bytes = fs::read(&fixed_path).unwrap();
    assert_eq!(fixed_bytes[0xBD], expected_chk);

    // 4. --fix --force repairs in-place.
    let out_inplace = run_cli(&[
        "checksum",
        rom_path.to_str().unwrap(),
        "--fix",
        "--force",
        "--json",
    ]);
    assert_eq!(out_inplace.status.code(), Some(0));
    let repaired_inplace = fs::read(&rom_path).unwrap();
    assert_eq!(repaired_inplace[0xBD], expected_chk);
}

#[test]
fn cli_tile_usage_and_replace_batch_with_allocate_code_mods_ips_and_map_out() {
    let dir = TempDir::new("batch_alloc");
    let (mut rom, map) = make_tilemap_rom_and_map();
    rom[0x500..0x504].copy_from_slice(&[0x10, 0x20, 0x30, 0x40]);

    let rom_path = dir.path().join("base.gba");
    let map_path = dir.path().join("map.json");
    fs::write(&rom_path, &rom).unwrap();
    fs::write(&map_path, serde_json::to_string_pretty(&map).unwrap()).unwrap();

    // 1. `gbakit assets tile-usage`
    let tu = run_cli(&[
        "assets",
        "tile-usage",
        rom_path.to_str().unwrap(),
        map_path.to_str().unwrap(),
        "--id",
        "map_0",
        "--json",
    ]);
    assert_eq!(tu.status.code(), Some(0));
    let tu_json: Value = serde_json::from_slice(&tu.stdout).unwrap();
    assert_eq!(tu_json["total_cells"], 4);
    assert_eq!(tu_json["distinct_tiles"], 2);
    assert_eq!(tu_json["shared_count"], 1);
    assert_eq!(tu_json["unique_count"], 1);
    assert_eq!(tu_json["shared_tiles"][0]["tile"], 1);
    assert_eq!(tu_json["shared_tiles"][0]["count"], 3);

    // 2. Render tilemap PNG and edit cell (1, 0) from red -> blue so shared tile 1 diverges.
    let pal = decode_palette(&rom[0x200..0x220]).unwrap();
    let mut rgba = render_bg_text_4bpp_rgba(
        &rom[0x300..0x380],
        &rom[0x400..0x408],
        &pal,
        2,
        2,
        false,
    )
    .unwrap();
    for y in 0..8 {
        for x in 8..16 {
            let at = (y * 16 + x) * 4;
            rgba[at..at + 4].copy_from_slice(&[0, 0, 255, 255]);
        }
    }
    let edited_png = RawPngEncoder::encode_rgba8(16, 16, &rgba).unwrap();
    let png_path = dir.path().join("edited_map.png");
    fs::write(&png_path, &edited_png).unwrap();

    // Create a BPS patch modifying 0x700..0x704 against base ROM.
    let mut bps_target = rom.clone();
    bps_target[0x700..0x704].copy_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF]);
    let bps_bytes = BpsPatch::create(&rom, &bps_target, None);
    let bps_path = dir.path().join("extra.bps");
    fs::write(&bps_path, &bps_bytes).unwrap();

    // Write wrapped batch spec combining raw code mod + BPS patch + tilemap PNG replacement.
    let spec_path = dir.path().join("edits.json");
    let spec_json = serde_json::json!({
        "order": "replacements-first",
        "code_mods": [
            {
                "label": "thumb_hook",
                "offset": "0x500",
                "bytes": "AA BB CC DD",
                "expected": "10 20 30 40"
            },
            {
                "label": "extra_bps",
                "patch": "extra.bps"
            }
        ],
        "replacements": [
            { "id": "map_0", "from": "edited_map.png" }
        ]
    });
    fs::write(&spec_path, serde_json::to_string_pretty(&spec_json).unwrap()).unwrap();

    let patched_path = dir.path().join("patched.gba");
    let ips_path = dir.path().join("out.ips");
    let map_out_path = dir.path().join("map_out.json");

    // 3. Without --allocate, batch fails cleanly.
    let fail_no_alloc = run_cli(&[
        "assets",
        "replace-batch",
        rom_path.to_str().unwrap(),
        map_path.to_str().unwrap(),
        "--spec",
        spec_path.to_str().unwrap(),
        "-o",
        patched_path.to_str().unwrap(),
    ]);
    assert_ne!(fail_no_alloc.status.code(), Some(0));

    // 4. With --allocate, batch succeeds and emits patched ROM, IPS, updated map, and JSON receipt.
    let ok = run_cli(&[
        "assets",
        "replace-batch",
        rom_path.to_str().unwrap(),
        map_path.to_str().unwrap(),
        "--spec",
        spec_path.to_str().unwrap(),
        "-o",
        patched_path.to_str().unwrap(),
        "--ips",
        ips_path.to_str().unwrap(),
        "--map-out",
        map_out_path.to_str().unwrap(),
        "--allocate",
        "--json",
    ]);
    assert_eq!(
        ok.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&ok.stderr)
    );
    let receipt: Value = serde_json::from_slice(&ok.stdout).unwrap();
    assert_eq!(receipt["allocate"], true);
    assert_eq!(receipt["entries"].as_array().unwrap().len(), 1);
    assert_eq!(receipt["code_mods_applied"].as_array().unwrap().len(), 2);

    let patched = fs::read(&patched_path).unwrap();
    assert_eq!(&patched[0x500..0x504], &[0xAA, 0xBB, 0xCC, 0xDD]);
    assert_eq!(&patched[0x700..0x704], &[0xDE, 0xAD, 0xBE, 0xEF]);
    let scr1 = ScrEntry::from_u16(u16::from_le_bytes([patched[0x402], patched[0x403]]));
    assert_eq!(scr1.tile_index, 2);
    assert_eq!(decode_tile_4bpp(&patched[0x340..0x360]).unwrap(), [3u8; 64]);
    assert_eq!(patched[0xBD], compute_header_complement(&patched[0xA0..0xBD]));

    // Verify IPS patch reproduces the exact patched ROM from base ROM.
    let ips_raw = fs::read(&ips_path).unwrap();
    let ips_patch = IpsPatch::parse(&ips_raw).unwrap();
    let from_ips = ips_patch
        .apply(&rom, IpsApplyOptions::default(), 64 * 1024 * 1024)
        .unwrap();
    assert_eq!(from_ips, patched);

    // Verify updated map reflects new rom_sha256 and remaining free_tiles.
    let updated_map: AssetMap =
        serde_json::from_str(&fs::read_to_string(&map_out_path).unwrap()).unwrap();
    assert_eq!(
        updated_map.media.fingerprint.rom_sha256.as_deref(),
        Some(sha256_hex(&patched).as_str())
    );
}

#[test]
fn cli_ppu_split_emits_transparent_layers_and_metadata() {
    let dir = TempDir::new("ppu_split");
    let mut vram = vec![0u8; GBA_VRAM_SIZE];
    let mut pram = vec![0u8; GBA_PRAM_SIZE];
    let mut oam = vec![0u8; GBA_OAM_SIZE];
    let mut io = vec![0u8; GBA_IO_SIZE];

    // Backdrop = black, BG color 1 = green, OBJ color 1 = red.
    pram[2..4].copy_from_slice(&rgb8_to_bgr555(0, 255, 0).to_le_bytes());
    pram[514..516].copy_from_slice(&rgb8_to_bgr555(255, 0, 0).to_le_bytes());

    let solid1 = encode_tile_4bpp(&[1u8; 64]).unwrap();
    vram[32..64].copy_from_slice(&solid1); // BG tile 1
    let scr0 = ScrEntry {
        tile_index: 1,
        h_flip: false,
        v_flip: false,
        palette_bank: 0,
    }
    .to_u16();
    vram[8 * 0x0800..8 * 0x0800 + 2].copy_from_slice(&scr0.to_le_bytes());

    // OBJ tile 0 at 0x10000.
    vram[GBA_OBJ_VRAM_OFFSET..GBA_OBJ_VRAM_OFFSET + 32].copy_from_slice(&solid1);
    let sprite = ObjAttr {
        y: 0,
        affine: false,
        double_size_or_disable: false,
        mode: ObjMode::Normal,
        mosaic: false,
        color_mode: ObjColorMode::Bpp4,
        shape: ObjShape::Square,
        x: 16,
        affine_param: 0,
        h_flip: false,
        v_flip: false,
        size: 0,
        tile_index: 0,
        priority: 0,
        palette_bank: 0,
    };
    let sw = sprite.to_attrs();
    oam[0..2].copy_from_slice(&sw[0].to_le_bytes());
    oam[2..4].copy_from_slice(&sw[1].to_le_bytes());
    oam[4..6].copy_from_slice(&sw[2].to_le_bytes());
    for i in 1..128 {
        oam[i * 8..i * 8 + 2].copy_from_slice(&0x0200u16.to_le_bytes());
    }

    // DISPCNT: Mode 0, 1D OBJ, BG0 + OBJ enabled.
    io[0x00..0x02].copy_from_slice(&0x1140u16.to_le_bytes());
    // BG0CNT: priority 0, CBB 0, 4bpp, SBB 8, 32x32.
    io[0x08..0x0A].copy_from_slice(&0x0800u16.to_le_bytes());

    let vram_path = dir.path().join("vram.bin");
    let pram_path = dir.path().join("pram.bin");
    let oam_path = dir.path().join("oam.bin");
    let io_path = dir.path().join("io.bin");
    let out_dir = dir.path().join("layers");
    fs::write(&vram_path, &vram).unwrap();
    fs::write(&pram_path, &pram).unwrap();
    fs::write(&oam_path, &oam).unwrap();
    fs::write(&io_path, &io).unwrap();

    let out = run_cli(&[
        "ppu",
        "split",
        "--vram",
        vram_path.to_str().unwrap(),
        "--pram",
        pram_path.to_str().unwrap(),
        "--oam",
        oam_path.to_str().unwrap(),
        "--io",
        io_path.to_str().unwrap(),
        "-o",
        out_dir.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let meta: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(meta["mode"], 0);
    assert_eq!(meta["bg0_enabled"], true);
    assert_eq!(meta["obj_enabled"], true);
    assert_eq!(meta["sprite_count"], 1);

    for name in ["composite.png", "bg0.png", "bg1.png", "bg2.png", "bg3.png", "obj.png"] {
        let png_bytes = fs::read(out_dir.join(name)).unwrap();
        let img = decode_image_rgba(&png_bytes).unwrap();
        assert_eq!(img.width as usize, GBA_SCREEN_WIDTH);
        assert_eq!(img.height as usize, GBA_SCREEN_HEIGHT);
    }

    let bg0_img = decode_image_rgba(&fs::read(out_dir.join("bg0.png")).unwrap()).unwrap();
    assert_eq!(&bg0_img.rgba[0..4], &[0, 255, 0, 255]); // (0,0) green
    assert_eq!(&bg0_img.rgba[16 * 4..17 * 4], &[0, 0, 0, 0]); // (16,0) transparent

    let obj_img = decode_image_rgba(&fs::read(out_dir.join("obj.png")).unwrap()).unwrap();
    assert_eq!(&obj_img.rgba[0..4], &[0, 0, 0, 0]); // (0,0) transparent
    assert_eq!(&obj_img.rgba[16 * 4..17 * 4], &[255, 0, 0, 255]); // (16,0) red sprite
}
