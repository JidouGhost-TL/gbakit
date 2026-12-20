#![deny(unsafe_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use gba_ereader::dotcode::{bin_to_raw, build_bin};
use gba_ereader::vpk0::vpk0_compress_with_method;
use gbakit::patches::{BpsPatch, UpsPatch};
use gbakit::rom::{compute_header_complement, pack_archive, ArchiveFormat};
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
            "gbakit_cli_contract_{}_{}_{}",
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

fn make_synthetic_rom() -> Vec<u8> {
    let mut rom = vec![0u8; 512];
    rom[0..4].copy_from_slice(&0xEA00_002Eu32.to_le_bytes());
    rom[0x04] = 0x24; // non-zero logo region marker
    rom[0xA0..0xAC].copy_from_slice(b"CONTRACTROM ");
    rom[0xAC..0xB0].copy_from_slice(b"ACTE");
    rom[0xB0..0xB2].copy_from_slice(b"01");
    rom[0xB2] = 0x96;
    rom[0xBD] = compute_header_complement(&rom[0xA0..0xBD]);
    rom
}

#[test]
fn version_human_and_build_identity_json() {
    let human = run_cli(&["--version"]);
    assert_eq!(human.status.code(), Some(0));
    let stdout = String::from_utf8(human.stdout).unwrap();
    assert_eq!(
        stdout.trim(),
        format!("gbakit {}", env!("CARGO_PKG_VERSION"))
    );

    let short = run_cli(&["-V"]);
    assert_eq!(short.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(short.stdout).unwrap().trim(),
        format!("gbakit {}", env!("CARGO_PKG_VERSION"))
    );

    let out = run_cli(&["--version", "--json"]);
    assert_eq!(out.status.code(), Some(0));
    let v: Value = serde_json::from_slice(&out.stdout).expect("valid build-identity json");
    assert_eq!(v["schema"], "formatkit.build-identity.v1");
    assert_eq!(v["tool"], "gbakit");
    assert_eq!(v["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(v["formatkit_version"], "0.2.5");
    assert!(v["git_commit"].is_string() || v["git_commit"].is_null());
    assert!(v["git_dirty"].is_boolean());
    assert!(v["target"].as_str().is_some_and(|s| !s.is_empty()));
    assert!(v["profile"].as_str().is_some_and(|s| !s.is_empty()));
}

#[test]
fn capabilities_schema_and_zero_drift() {
    let text_out = run_cli(&["capabilities"]);
    assert_eq!(text_out.status.code(), Some(0));
    assert!(String::from_utf8(text_out.stdout)
        .unwrap()
        .contains("formatkit.capabilities.v1"));

    let out = run_cli(&["capabilities", "--json"]);
    assert_eq!(out.status.code(), Some(0));
    let actual_text = String::from_utf8(out.stdout).unwrap();
    let v: Value = serde_json::from_str(&actual_text).expect("valid capabilities json");

    assert_eq!(v["schema"], "formatkit.capabilities.v1");
    assert_eq!(v["tool"], "gbakit");
    assert_eq!(v["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(v["formatkit_version"], "0.2.5");

    let allowed = ["parse", "decode", "reproduce", "edit", "author"];
    let formats = v["formats"].as_array().expect("formats array");
    assert!(!formats.is_empty());
    for fmt in formats {
        assert!(fmt["id"].as_str().is_some_and(|s| !s.is_empty()));
        assert!(fmt["category"].as_str().is_some_and(|s| !s.is_empty()));
        let tier = fmt["tier"].as_u64().expect("tier u64");
        assert!((1..=3).contains(&tier), "tier out of range: {tier}");
        let caps = fmt["capabilities"].as_array().expect("capabilities array");
        assert!(!caps.is_empty());
        for cap in caps {
            let cap_str = cap.as_str().expect("capability string");
            assert!(
                allowed.contains(&cap_str),
                "invalid capability {cap_str:?} in {}",
                fmt["id"]
            );
        }
    }

    // Zero-drift check against repo-root capabilities.json and CAPABILITIES.md
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let committed_json_path = repo_root.join("capabilities.json");
    let committed_json =
        fs::read_to_string(&committed_json_path).expect("read repo-root capabilities.json");
    assert_eq!(
        committed_json.replace("\r\n", "\n").trim(),
        actual_text.replace("\r\n", "\n").trim(),
        "capabilities.json drifted from `gbakit capabilities --json`"
    );

    let committed_md_path = repo_root.join("CAPABILITIES.md");
    let committed_md =
        fs::read_to_string(&committed_md_path).expect("read repo-root CAPABILITIES.md");
    for fmt in formats {
        let id = fmt["id"].as_str().unwrap();
        assert!(
            committed_md.contains(id),
            "CAPABILITIES.md missing format id `{id}`"
        );
    }
}

#[test]
fn detect_identifies_formats_without_trusting_extensions() {
    let dir = TempDir::new("detect");

    // 1. GBA ROM saved with misleading .dat extension
    let rom_path = dir.path().join("mystery_rom.dat");
    fs::write(&rom_path, make_synthetic_rom()).unwrap();
    let out = run_cli(&["detect", rom_path.to_str().unwrap(), "--json"]);
    assert_eq!(out.status.code(), Some(0));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["detected"], true);
    assert_eq!(v["primary"]["id"], "rom.agb");
    assert_eq!(v["primary"]["confidence"], "high");

    // 2. IPS / BPS / UPS patches with .bin extension
    let src = b"OriginalBytesForPatchDetection00112233";
    let mut dst = src.to_vec();
    dst[4..8].copy_from_slice(b"MOD!");

    let ips_path = dir.path().join("p1.bin");
    fs::write(&ips_path, b"PATCH\x00\x00\x04\x00\x04MOD!EOF").unwrap();
    let v: Value =
        serde_json::from_slice(&run_cli(&["detect", ips_path.to_str().unwrap(), "--json"]).stdout)
            .unwrap();
    assert_eq!(v["primary"]["id"], "patch.ips");

    let bps_path = dir.path().join("p2.bin");
    let bps_bytes = BpsPatch::create(src, &dst, None);
    fs::write(&bps_path, bps_bytes).unwrap();
    let v: Value =
        serde_json::from_slice(&run_cli(&["detect", bps_path.to_str().unwrap(), "--json"]).stdout)
            .unwrap();
    assert_eq!(v["primary"]["id"], "patch.bps");

    let ups_path = dir.path().join("p3.bin");
    let ups_bytes = UpsPatch::create(src, &dst);
    fs::write(&ups_path, ups_bytes).unwrap();
    let v: Value =
        serde_json::from_slice(&run_cli(&["detect", ups_path.to_str().unwrap(), "--json"]).stdout)
            .unwrap();
    assert_eq!(v["primary"]["id"], "patch.ups");

    // 3. PACK archive
    let pack_bytes = pack_archive(
        ArchiveFormat::Pack,
        &[("entry0.bin", b"hello archive".as_slice())],
    )
    .unwrap();
    let pack_path = dir.path().join("archive.unknown");
    fs::write(&pack_path, pack_bytes).unwrap();
    let v: Value =
        serde_json::from_slice(&run_cli(&["detect", pack_path.to_str().unwrap(), "--json"]).stdout)
            .unwrap();
    assert_eq!(v["primary"]["id"], "archive.pack");

    // 4. Mobiclip MOC5 & VXGB
    let moc_path = dir.path().join("clip1.unknown");
    let mut moc_bytes = vec![0u8; 64];
    moc_bytes[0..4].copy_from_slice(b"MOC5");
    fs::write(&moc_path, moc_bytes).unwrap();
    let v: Value =
        serde_json::from_slice(&run_cli(&["detect", moc_path.to_str().unwrap(), "--json"]).stdout)
            .unwrap();
    assert_eq!(v["primary"]["id"], "video.mobiclip-v1");

    let vxgb_path = dir.path().join("clip2.unknown");
    let mut vxgb_bytes = vec![0u8; 64];
    vxgb_bytes[0..4].copy_from_slice(b"VXGB");
    fs::write(&vxgb_path, vxgb_bytes).unwrap();
    let v: Value =
        serde_json::from_slice(&run_cli(&["detect", vxgb_path.to_str().unwrap(), "--json"]).stdout)
            .unwrap();
    assert_eq!(v["primary"]["id"], "video.mobiclip-v2");

    // 5. e-Reader VPK0 and raw DotCode strip
    let vpk_bytes = vpk0_compress_with_method(b"cleanroom ereader vpk0 payload", 0).unwrap();
    let vpk_path = dir.path().join("payload.unknown");
    fs::write(&vpk_path, &vpk_bytes).unwrap();
    let v: Value =
        serde_json::from_slice(&run_cli(&["detect", vpk_path.to_str().unwrap(), "--json"]).stdout)
            .unwrap();
    assert_eq!(v["primary"]["id"], "ereader.vpk0");

    let bin = build_bin(0x01, 0x00, 0, 1, &vpk_bytes).unwrap();
    let raw = bin_to_raw(&bin).unwrap();
    let raw_path = dir.path().join("strip.unknown");
    fs::write(&raw_path, raw).unwrap();
    let v: Value =
        serde_json::from_slice(&run_cli(&["detect", raw_path.to_str().unwrap(), "--json"]).stdout)
            .unwrap();
    assert_eq!(v["primary"]["id"], "ereader.dotcode-raw");

    // 6. GBA Save (known magic + valid checksum)
    let def = gbakit::saves::find("a4fe").unwrap().unwrap();
    let mut sav = vec![0u8; def.size_bytes];
    sav[0..4].copy_from_slice(b"INTI");
    gbakit::save::fix_checksums(&def, &mut sav).unwrap();
    let sav_path = dir.path().join("savefile.unknown");
    fs::write(&sav_path, sav).unwrap();
    let v: Value =
        serde_json::from_slice(&run_cli(&["detect", sav_path.to_str().unwrap(), "--json"]).stdout)
            .unwrap();
    assert_eq!(v["primary"]["id"], "save.gba");
    assert_eq!(v["primary"]["confidence"], "high");

    // 7. Unknown blob
    let unk_path = dir.path().join("random.gba");
    fs::write(&unk_path, b"not a gba rom or save").unwrap();
    let v: Value =
        serde_json::from_slice(&run_cli(&["detect", unk_path.to_str().unwrap(), "--json"]).stdout)
            .unwrap();
    assert_eq!(v["detected"], false);
    assert!(v["primary"].is_null());
}

#[test]
fn exit_codes_and_json_error_envelopes() {
    // Exit 0 on --help
    let help = run_cli(&["--help"]);
    assert_eq!(help.status.code(), Some(0));

    // Exit 1 on I/O failure with --json: stdout empty, stderr structured JSON
    let io_fail = run_cli(&["detect", "/nonexistent/gbakit_missing_file.bin", "--json"]);
    assert_eq!(io_fail.status.code(), Some(1));
    assert!(
        io_fail.stdout.is_empty(),
        "stdout must stay clean on --json error"
    );
    let err_v: Value = serde_json::from_slice(&io_fail.stderr).expect("valid json error on stderr");
    assert_eq!(err_v["ok"], false);
    assert_eq!(err_v["error"]["code"], "io_error");
    assert_eq!(err_v["error"]["exit_code"], 1);
    assert!(err_v["error"]["message"]
        .as_str()
        .is_some_and(|s| !s.is_empty()));

    // Exit 2 on clap CLI usage error with --json
    let usage_fail = run_cli(&["--definitely-invalid-flag", "--json"]);
    assert_eq!(usage_fail.status.code(), Some(2));
    assert!(usage_fail.stdout.is_empty());
    let err_v: Value =
        serde_json::from_slice(&usage_fail.stderr).expect("valid json usage error on stderr");
    assert_eq!(err_v["ok"], false);
    assert_eq!(err_v["error"]["code"], "cli_usage");
    assert_eq!(err_v["error"]["exit_code"], 2);

    // Exit 2 on legacy subcommand usage error with --json
    let sub_usage = run_cli(&["patch", "--json"]);
    assert_eq!(sub_usage.status.code(), Some(2));
    assert!(sub_usage.stdout.is_empty());
    let err_v: Value =
        serde_json::from_slice(&sub_usage.stderr).expect("valid json subcommand usage error");
    assert_eq!(err_v["ok"], false);
    assert_eq!(err_v["error"]["code"], "cli_usage");
    assert_eq!(err_v["error"]["exit_code"], 2);
}

#[test]
fn asset_map_generate_merge_verify_markdown_and_export_cli() {
    let dir = TempDir::new("asset_map_e2e");

    // Build synthetic GBA ROM with header, pointer table, palette, LZ77 stream, PACK archive, raw 4bpp tile, trailing 0xFF
    let mut rom = vec![0u8; 4096];
    rom[0..4].copy_from_slice(&0xEA00_002Eu32.to_le_bytes());
    rom[0xA0..0xAC].copy_from_slice(b"MAPCLITEST  ");
    rom[0xAC..0xB0].copy_from_slice(b"AMCE");
    rom[0xB0..0xB2].copy_from_slice(b"01");
    rom[0xB2] = 0x96;
    rom[0xBD] = compute_header_complement(&rom[0xA0..0xBD]);

    // Pointer table at 0x100 -> palette at 0x200, LZ77 at 0x300
    rom[0x100..0x104].copy_from_slice(&(0x0800_0200u32).to_le_bytes());
    rom[0x104..0x108].copy_from_slice(&(0x0800_0300u32).to_le_bytes());

    // 16-color BGR555 palette at 0x200
    for i in 0..16 {
        let c = gbakit::gfx::rgb8_to_bgr555((i * 16) as u8, ((15 - i) * 16) as u8, 0x40);
        rom[0x200 + i * 2..0x200 + i * 2 + 2].copy_from_slice(&c.to_le_bytes());
    }

    // BIOS LZ77 at 0x300
    let lz = gbakit::compress::encode_lz77(&vec![0x5Au8; 256]).unwrap();
    rom[0x300..0x300 + lz.len()].copy_from_slice(&lz);

    // PACK archive at 0x500
    let pack = pack_archive(
        ArchiveFormat::Pack,
        &[
            ("m0", b"member-zero".as_slice()),
            ("m1", b"member-one".as_slice()),
        ],
    )
    .unwrap();
    rom[0x500..0x500 + pack.len()].copy_from_slice(&pack);

    // Raw 4bpp tile at 0x700 (to be mapped manually)
    for i in 0..32 {
        rom[0x700 + i] = ((i % 16) as u8) | ((((i + 3) % 16) as u8) << 4);
    }

    // Trailing 0xFF padding
    rom[0xC00..0x1000].fill(0xFF);

    let rom_path = dir.path().join("test.gba");
    fs::write(&rom_path, &rom).unwrap();
    let map_path = dir.path().join("map.json");

    // 1. map generate --with-code-refs -o map.json
    let gen = run_cli(&[
        "map",
        "generate",
        rom_path.to_str().unwrap(),
        "--with-code-refs",
        "-o",
        map_path.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(
        gen.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&gen.stderr)
    );
    let mut map_v: Value =
        serde_json::from_str(&fs::read_to_string(&map_path).unwrap()).expect("valid map json");
    assert_eq!(map_v["schema"], "formatkit.asset-map.v1");
    assert_eq!(map_v["schema_version"], 1);
    assert_eq!(map_v["kit"], "gbakit");
    assert_eq!(map_v["media"]["kind"], "flat-rom");
    assert_eq!(map_v["media"]["total_bytes"], 4096);

    // Overwrite guard on map generate -o without --force -> exit 2
    let gen_refused = run_cli(&[
        "map",
        "generate",
        rom_path.to_str().unwrap(),
        "-o",
        map_path.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(gen_refused.status.code(), Some(2));

    // 2. Inject a manual `mapped` raw-image entry paired with the detected palette, then --merge
    let pal_id = map_v["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["offset"] == 0x200)
        .expect("palette entry at 0x200")["id"]
        .as_str()
        .unwrap()
        .to_string();

    map_v["entries"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "id": "manual_sprite_tile",
            "offset": 0x700,
            "size": 32,
            "status": "mapped",
            "mapping": {
                "kind": "raw-image",
                "params": { "bpp": 4, "tiles_per_row": 1 },
                "paired_with": pal_id,
                "evidence": "synthetic contract test"
            }
        }));
    let curated_path = dir.path().join("curated.json");
    fs::write(&curated_path, serde_json::to_string_pretty(&map_v).unwrap()).unwrap();

    let merged_path = dir.path().join("merged.json");
    let merge_out = run_cli(&[
        "map",
        "generate",
        rom_path.to_str().unwrap(),
        "--merge",
        curated_path.to_str().unwrap(),
        "-o",
        merged_path.to_str().unwrap(),
    ]);
    assert_eq!(merge_out.status.code(), Some(0));
    let merged_v: Value = serde_json::from_str(&fs::read_to_string(&merged_path).unwrap()).unwrap();
    assert!(merged_v["entries"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["id"] == "manual_sprite_tile" && e["status"] == "mapped"));

    // 3. map verify --json
    let ver = run_cli(&[
        "map",
        "verify",
        rom_path.to_str().unwrap(),
        merged_path.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(
        ver.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&ver.stderr)
    );
    let ver_v: Value = serde_json::from_slice(&ver.stdout).unwrap();
    assert_eq!(ver_v["valid"], true);
    assert_eq!(ver_v["accounted_bytes"], 4096);
    assert_eq!(ver_v["mapped_bytes"], 32);

    // 4. map markdown --rom
    let md_path = dir.path().join("map.md");
    let md_out = run_cli(&[
        "map",
        "markdown",
        merged_path.to_str().unwrap(),
        "--rom",
        rom_path.to_str().unwrap(),
        "-o",
        md_path.to_str().unwrap(),
    ]);
    assert_eq!(md_out.status.code(), Some(0));
    let md_text = fs::read_to_string(&md_path).unwrap();
    assert!(md_text.contains("manual_sprite_tile"));
    assert!(md_text.contains("## Verification"));

    // 5. assets export --asset-map + --force guard
    let export_dir = dir.path().join("exported");
    let exp = run_cli(&[
        "assets",
        "export",
        rom_path.to_str().unwrap(),
        "--asset-map",
        merged_path.to_str().unwrap(),
        "-o",
        export_dir.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(
        exp.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&exp.stderr)
    );
    assert!(export_dir.join("manual_sprite_tile.png").is_file());
    assert!(export_dir.join("export-manifest.json").is_file());

    // Without --force on non-empty directory -> exit 2
    let exp_refused = run_cli(&[
        "assets",
        "export",
        rom_path.to_str().unwrap(),
        "--asset-map",
        merged_path.to_str().unwrap(),
        "-o",
        export_dir.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(exp_refused.status.code(), Some(2));
    assert!(exp_refused.stdout.is_empty());

    // With --force -> exit 0
    let exp_forced = run_cli(&[
        "assets",
        "export",
        rom_path.to_str().unwrap(),
        "--asset-map",
        merged_path.to_str().unwrap(),
        "-o",
        export_dir.to_str().unwrap(),
        "--force",
    ]);
    assert_eq!(exp_forced.status.code(), Some(0));
}

#[test]
fn rom_expand_cli_size_next_pow2_exact_and_json() {
    let dir = TempDir::new("rom_expand");
    let orig = make_synthetic_rom();
    let in_path = dir.path().join("orig.gba");
    fs::write(&in_path, &orig).unwrap();

    // 1. --size 8m (human-readable output)
    let out_8m = dir.path().join("expanded_8m.gba");
    let res_8m = run_cli(&[
        "rom",
        "expand",
        in_path.to_str().unwrap(),
        "--size",
        "8m",
        "-o",
        out_8m.to_str().unwrap(),
    ]);
    assert_eq!(
        res_8m.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&res_8m.stderr)
    );
    let stdout_8m = String::from_utf8(res_8m.stdout).unwrap();
    assert!(stdout_8m.contains("8388608 bytes (8 MiB)"));
    assert!(stdout_8m.contains("0x00000200..0x00800000"));
    assert!(stdout_8m.contains("0xFF"));
    let expanded_8m = fs::read(&out_8m).unwrap();
    assert_eq!(expanded_8m.len(), 8 * 1024 * 1024);
    assert_eq!(&expanded_8m[..orig.len()], &orig[..]);
    assert!(expanded_8m[orig.len()..].iter().all(|&b| b == 0xFF));

    // 2. --next-pow2 + --json (8 MiB -> 16 MiB)
    let out_16m = dir.path().join("expanded_16m.gba");
    let res_next = run_cli(&[
        "rom",
        "expand",
        out_8m.to_str().unwrap(),
        "--next-pow2",
        "-o",
        out_16m.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(
        res_next.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&res_next.stderr)
    );
    let v: Value = serde_json::from_slice(&res_next.stdout).expect("valid rom expand json");
    assert_eq!(v["original_size"], 8 * 1024 * 1024);
    assert_eq!(v["expanded_size"], 16 * 1024 * 1024);
    assert_eq!(v["added_bytes"], 8 * 1024 * 1024);
    assert_eq!(v["free_space_start"], "0x00800000");
    assert_eq!(v["free_space_end"], "0x01000000");
    assert_eq!(v["free_space_bus_start"], "0x08800000");
    assert_eq!(v["free_space_bus_end"], "0x09000000");
    assert_eq!(v["fill_byte"], "0xFF");
    assert_eq!(v["game_code"], "ACTE");
    assert!(v["warnings"].as_array().unwrap().is_empty());

    // 3. --exact + --fill 0x00 + --json
    let out_exact = dir.path().join("expanded_exact.gba");
    let res_exact = run_cli(&[
        "rom",
        "expand",
        in_path.to_str().unwrap(),
        "--size",
        "0x1000",
        "--exact",
        "--fill",
        "0x00",
        "-o",
        out_exact.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(res_exact.status.code(), Some(0));
    let exact_bytes = fs::read(&out_exact).unwrap();
    assert_eq!(exact_bytes.len(), 0x1000);
    assert_eq!(&exact_bytes[..orig.len()], &orig[..]);
    assert!(exact_bytes[orig.len()..].iter().all(|&b| b == 0x00));

    // 4. Conflicting --size and --next-pow2 -> exit 2 JSON usage error
    let conflict = run_cli(&[
        "rom",
        "expand",
        in_path.to_str().unwrap(),
        "--size",
        "4m",
        "--next-pow2",
        "-o",
        out_exact.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(conflict.status.code(), Some(2));
    assert!(conflict.stdout.is_empty());
    let err_v: Value = serde_json::from_slice(&conflict.stderr).unwrap();
    assert_eq!(err_v["ok"], false);
    assert_eq!(err_v["error"]["code"], "cli_usage");
}

fn make_synthetic_classic_nes_rom(include_checks: bool) -> Vec<u8> {
    let mut rom = vec![0xFFu8; 0x10000];
    rom[0..4].copy_from_slice(&0xEA00_0031u32.to_le_bytes()); // b 0x080000CC
    rom[0x04] = 0x24;
    rom[0xA0..0xAC].copy_from_slice(b"CLASSIC NES ");
    rom[0xAC..0xB0].copy_from_slice(b"FP7E");
    rom[0xB0..0xB2].copy_from_slice(b"01");
    rom[0xB2] = 0x96;
    rom[0xBD] = compute_header_complement(&rom[0xA0..0xBD]);

    // Boot stub at 0xCC: add r5, pc, #0x3C -> pool at 0x110; pop {r0, pc} at 0xF4
    rom[0xCC..0xD0].copy_from_slice(&0xE28F_503Cu32.to_le_bytes());
    rom[0xF4..0xF8].copy_from_slice(&0xE8BD_8001u32.to_le_bytes());

    let mut s2 = vec![0u8; 0x400];
    if include_checks {
        const PAT1: [u8; 40] = [
            0x00, 0x06, 0xA0, 0xE1, 0x02, 0x13, 0xA0, 0xE3, 0x20, 0x26, 0xD1, 0xE7, 0x03, 0x16,
            0x81, 0xE2, 0x20, 0xE6, 0xD1, 0xE7, 0x0E, 0x20, 0x32, 0xE0, 0x02, 0x0B, 0x8D, 0xE2,
            0x08, 0x10, 0x80, 0xE2, 0x04, 0x40, 0xB0, 0xE8, 0x04, 0x40, 0xA1, 0x08,
        ];
        const PAT2: [u8; 16] = [
            0xE0, 0x26, 0x36, 0x05, 0x00, 0x24, 0x34, 0x70, 0x74, 0x70, 0x30, 0x78, 0x00, 0x28,
            0x13, 0xD1,
        ];
        const PAT3: [u8; 12] = [
            0x00, 0x04, 0x00, 0x28, 0x07, 0xD1, 0x40, 0x46, 0x31, 0x1C, 0x08, 0x22,
        ];
        const PAT3_TAIL: [u8; 4] = [0x00, 0x04, 0x05, 0x0C];
        const PAT4: [u8; 16] = [
            0x00, 0x10, 0xA0, 0xE3, 0x08, 0xE0, 0x8F, 0xE2, 0x10, 0x00, 0x1F, 0xE5, 0x00, 0x00,
            0x8E, 0xE5,
        ];
        s2[0x40..0x40 + PAT1.len()].copy_from_slice(&PAT1);
        s2[0x100..0x100 + PAT2.len()].copy_from_slice(&PAT2);
        s2[0x180..0x180 + PAT3.len()].copy_from_slice(&PAT3);
        s2[0x180 + 30..0x180 + 34].copy_from_slice(&PAT3_TAIL);
        s2[0x240..0x240 + PAT4.len()].copy_from_slice(&PAT4);
    }
    let s2_comp = gbakit::compress::encode_yaz0_raw(&s2);

    let mut s1 = vec![0u8; 276];
    s1[0x48..0x4C].copy_from_slice(&0x4014u32.to_le_bytes());
    s1[0x4C..0x50].copy_from_slice(&0x0600_0000u32.to_le_bytes());
    s1[0x50..0x54].copy_from_slice(&(0x0600_0000u32 + s2.len() as u32).to_le_bytes());
    let s1_comp = gbakit::compress::encode_lz77(&s1).unwrap();

    let s1_off = 0x200usize;
    let s2_off = 0x400usize;
    rom[s1_off..s1_off + s1_comp.len()].copy_from_slice(&s1_comp);
    rom[s2_off..s2_off + s2_comp.len()].copy_from_slice(&s2_comp);
    rom[0x110..0x114].copy_from_slice(&(0x0800_0000u32 + s1_off as u32).to_le_bytes());
    rom[0x11C..0x120].copy_from_slice(&(0x0800_0000u32 + s2_off as u32).to_le_bytes());
    rom
}

#[test]
fn patch_classic_nes_unlock_cli_roundtrip_and_flags() {
    let dir = TempDir::new("cnes_unlock");
    let prot_path = dir.path().join("prot.gba");
    let unprot_path = dir.path().join("unprot.gba");
    let out_rom = dir.path().join("unlocked.gba");
    let out_ips = dir.path().join("unlocked.ips");
    let applied_rom = dir.path().join("applied.gba");
    let out_mirror = dir.path().join("mirror_only.gba");
    let out_unprot = dir.path().join("unprot_out.gba");

    let prot_bytes = make_synthetic_classic_nes_rom(true);
    let unprot_bytes = make_synthetic_classic_nes_rom(false);
    fs::write(&prot_path, &prot_bytes).unwrap();
    fs::write(&unprot_path, &unprot_bytes).unwrap();

    // 1. Direct ROM unlock
    let res_rom = run_cli(&[
        "patch",
        "classic-nes-unlock",
        prot_path.to_str().unwrap(),
        "-o",
        out_rom.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(
        res_rom.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&res_rom.stderr)
    );
    let v_rom: Value = serde_json::from_slice(&res_rom.stdout).unwrap();
    assert_eq!(v_rom["protected"], true);
    assert_eq!(v_rom["output_kind"], "rom");
    assert_eq!(v_rom["checks_patched"].as_array().unwrap().len(), 4);

    // 2. IPS generation (auto-detected by .ips extension) + `patch apply` roundtrip
    let res_ips = run_cli(&[
        "patch",
        "classic-nes-unlock",
        prot_path.to_str().unwrap(),
        "-o",
        out_ips.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(res_ips.status.code(), Some(0));
    let v_ips: Value = serde_json::from_slice(&res_ips.stdout).unwrap();
    assert_eq!(v_ips["output_kind"], "ips");

    let res_apply = run_cli(&[
        "patch",
        "apply",
        out_ips.to_str().unwrap(),
        prot_path.to_str().unwrap(),
        applied_rom.to_str().unwrap(),
    ]);
    assert_eq!(res_apply.status.code(), Some(0));
    assert_eq!(fs::read(&applied_rom).unwrap(), fs::read(&out_rom).unwrap());

    // 3. --mirror-only patches only Check 1
    let res_mirror = run_cli(&[
        "patch",
        "classic-nes-unlock",
        prot_path.to_str().unwrap(),
        "-o",
        out_mirror.to_str().unwrap(),
        "--mirror-only",
        "--json",
    ]);
    assert_eq!(res_mirror.status.code(), Some(0));
    let v_mirror: Value = serde_json::from_slice(&res_mirror.stdout).unwrap();
    assert_eq!(v_mirror["checks_patched"], serde_json::json!(["check1_rom_mirror"]));

    // 4. Unprotected ROM returns unchanged with protected=false
    let res_unprot = run_cli(&[
        "patch",
        "classic-nes-unlock",
        unprot_path.to_str().unwrap(),
        "-o",
        out_unprot.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(res_unprot.status.code(), Some(0));
    let v_unprot: Value = serde_json::from_slice(&res_unprot.stdout).unwrap();
    assert_eq!(v_unprot["protected"], false);
    assert_eq!(v_unprot["checks_patched"], serde_json::json!([]));
    assert_eq!(fs::read(&out_unprot).unwrap(), unprot_bytes);
}

#[test]
fn save_export_schema_and_schema_decode_verify_patch_roundtrip() {
    let dir = TempDir::new("schema_roundtrip");

    // Pick a real embedded GBA save definition that has at least one checksum
    // and an unconstrained u16/u32/u8 field we can safely edit.
    let def = gbakit::saves::all()
        .expect("load embedded save defs")
        .into_iter()
        .find(|d| {
            !d.checksums.is_empty()
                && d.fields.iter().any(|f| {
                    matches!(f.field_type, gbakit::save::FieldType::U16Le)
                        && f.constraint.is_none()
                        && f.condition.is_none()
                        && !d.magic_signatures.iter().any(|m| {
                            f.offset < m.offset + m.bytes.len() && f.offset + f.size > m.offset
                        })
                        && !d.checksums.iter().any(|c| {
                            f.offset < c.stored_offset + c.algorithm.width()
                                && f.offset + f.size > c.stored_offset
                        })
                        && !d.copy_groups.iter().any(|cg| cg.fields.contains(&f.name))
                })
        })
        .expect("find suitable embedded save def");

    let target_field = def
        .fields
        .iter()
        .find(|f| {
            matches!(f.field_type, gbakit::save::FieldType::U16Le)
                && f.constraint.is_none()
                && f.condition.is_none()
                && !def.magic_signatures.iter().any(|m| {
                    f.offset < m.offset + m.bytes.len() && f.offset + f.size > m.offset
                })
                && !def.checksums.iter().any(|c| {
                    f.offset < c.stored_offset + c.algorithm.width()
                        && f.offset + f.size > c.stored_offset
                })
                && !def.copy_groups.iter().any(|cg| cg.fields.contains(&f.name))
        })
        .expect("target u16_le field");

    // 1. Export embedded save definition via `gbakit save export-schema <game_code> -o ... --json`
    let schema_path = dir.path().join("save.schema.json");
    let exp = run_cli(&[
        "save",
        "export-schema",
        &def.game_code,
        "-o",
        schema_path.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(
        exp.status.code(),
        Some(0),
        "save export-schema failed: {}",
        String::from_utf8_lossy(&exp.stderr)
    );
    let exp_v: Value = serde_json::from_slice(&exp.stdout).expect("export-schema JSON");
    assert_eq!(exp_v["ok"], true);
    assert_eq!(exp_v["schema_version"], "formatkit.schema/1");
    assert_eq!(exp_v["game_code"], def.game_code);

    // Build a valid synthetic save image for `def`
    let mut logical = vec![0u8; def.size_bytes];
    for sig in &def.magic_signatures {
        logical[sig.offset..sig.offset + sig.bytes.len()].copy_from_slice(&sig.bytes);
    }
    logical[target_field.offset..target_field.offset + 2].copy_from_slice(&1234u16.to_le_bytes());
    let mut raw = logical;
    def.encode_from_logical(&mut raw);
    gbakit::save::fix_checksums(&def, &mut raw).expect("fix_checksums");
    let sav_path = dir.path().join("input.sav");
    fs::write(&sav_path, &raw).unwrap();

    // 2. `gbakit schema verify` PASSES on valid save
    let ver = run_cli(&[
        "schema",
        "verify",
        sav_path.to_str().unwrap(),
        "--schema",
        schema_path.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(
        ver.status.code(),
        Some(0),
        "schema verify failed: {}",
        String::from_utf8_lossy(&ver.stderr)
    );
    let ver_v: Value = serde_json::from_slice(&ver.stdout).expect("verify JSON");
    assert_eq!(ver_v["ok"], true);
    assert_eq!(ver_v["outer_guards_ok"], true);
    assert_eq!(ver_v["inner_guards_ok"], true);

    // 3. `gbakit schema verify` FAILS on corrupted checksum
    let mut corrupted = raw.clone();
    def.decode_to_logical(&mut corrupted);
    corrupted[def.checksums[0].stored_offset] ^= 0xFF;
    def.encode_from_logical(&mut corrupted);
    let bad_path = dir.path().join("corrupted.sav");
    fs::write(&bad_path, &corrupted).unwrap();
    let bad_ver = run_cli(&[
        "schema",
        "verify",
        bad_path.to_str().unwrap(),
        "--schema",
        schema_path.to_str().unwrap(),
        "--json",
    ]);
    assert_ne!(bad_ver.status.code(), Some(0));
    let bad_v: Value = serde_json::from_slice(&bad_ver.stdout).expect("bad verify JSON");
    assert_eq!(bad_v["ok"], false);

    // 4. `gbakit schema decode --csv`
    let csv_out = dir.path().join("decoded.csv");
    let dec = run_cli(&[
        "schema",
        "decode",
        sav_path.to_str().unwrap(),
        "--schema",
        schema_path.to_str().unwrap(),
        "--csv",
        csv_out.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(
        dec.status.code(),
        Some(0),
        "schema decode failed: {}",
        String::from_utf8_lossy(&dec.stderr)
    );
    let dec_v: Value = serde_json::from_slice(&dec.stdout).expect("decode JSON");
    assert_eq!(dec_v["ok"], true);
    assert_eq!(dec_v["value"][&target_field.name], 1234);
    assert!(csv_out.exists());

    // 5. `gbakit schema patch --set <field>=5678 -o <patched_set.sav> --json`
    let patched_set = dir.path().join("patched_set.sav");
    let set_arg = format!("{}=5678", target_field.name);
    let pat_set = run_cli(&[
        "schema",
        "patch",
        sav_path.to_str().unwrap(),
        "--schema",
        schema_path.to_str().unwrap(),
        "--set",
        &set_arg,
        "-o",
        patched_set.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(
        pat_set.status.code(),
        Some(0),
        "schema patch --set failed: {}",
        String::from_utf8_lossy(&pat_set.stderr)
    );
    let pat_set_v: Value = serde_json::from_slice(&pat_set.stdout).expect("patch --set JSON");
    assert_eq!(pat_set_v["ok"], true);
    assert_eq!(pat_set_v["edits_applied"], 1);
    let patched_bytes = fs::read(&patched_set).unwrap();
    assert!(gbakit::save::verify_save(&def, &patched_bytes)
        .expect("verify_save on patched_set")
        .valid);

    // Confirm decoded value is 5678
    let dec2 = run_cli(&[
        "schema",
        "decode",
        patched_set.to_str().unwrap(),
        "--schema",
        schema_path.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(dec2.status.code(), Some(0));
    let dec2_v: Value = serde_json::from_slice(&dec2.stdout).unwrap();
    assert_eq!(dec2_v["value"][&target_field.name], 5678);

    // 6. `gbakit schema patch --csv <edits.csv> -o <patched_csv.sav> --json`
    let edits_csv = dir.path().join("edits.csv");
    fs::write(&edits_csv, format!("path,value\n{},9012\n", target_field.name)).unwrap();
    let patched_csv = dir.path().join("patched_csv.sav");
    let pat_csv = run_cli(&[
        "schema",
        "patch",
        sav_path.to_str().unwrap(),
        "--schema",
        schema_path.to_str().unwrap(),
        "--csv",
        edits_csv.to_str().unwrap(),
        "-o",
        patched_csv.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(
        pat_csv.status.code(),
        Some(0),
        "schema patch --csv failed: {}",
        String::from_utf8_lossy(&pat_csv.stderr)
    );
    let patched_csv_bytes = fs::read(&patched_csv).unwrap();
    assert!(gbakit::save::verify_save(&def, &patched_csv_bytes)
        .expect("verify_save on patched_csv")
        .valid);
    let dec3 = run_cli(&[
        "schema",
        "decode",
        patched_csv.to_str().unwrap(),
        "--schema",
        schema_path.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(dec3.status.code(), Some(0));
    let dec3_v: Value = serde_json::from_slice(&dec3.stdout).unwrap();
    assert_eq!(dec3_v["value"][&target_field.name], 9012);
}

#[test]
fn schema_patch_supports_bytes_hex_numeric_strings_and_csv_roundtrip() {
    let dir = TempDir::new("schema_bytes_and_strings");

    // Minimal sparse schema with Bytes, FixedString, and U16 fields.
    let schema_json = serde_json::json!({
        "schema_version": "formatkit.schema/1",
        "id": "test_bytes_strings",
        "endian": "little",
        "coverage": "sparse",
        "outer_guards": [{ "kind": "exact_size", "bytes": 16 }],
        "body": {
            "kind": "sparse_fields",
            "fields": [
                {
                    "name": "tag",
                    "offset": 0,
                    "field_type": { "kind": "fixed_string", "len": 6, "encoding": { "kind": "ascii" }, "pad": 0, "trim": true }
                },
                {
                    "name": "score",
                    "offset": 6,
                    "field_type": { "kind": "u16" }
                },
                {
                    "name": "raw_bytes",
                    "offset": 8,
                    "field_type": { "kind": "bytes", "len": 4 }
                }
            ]
        }
    });
    let schema_path = dir.path().join("custom.schema.json");
    fs::write(
        &schema_path,
        serde_json::to_string_pretty(&schema_json).unwrap(),
    )
    .unwrap();

    let mut raw = vec![0u8; 16];
    raw[0..4].copy_from_slice(b"HERO");
    raw[6..8].copy_from_slice(&42u16.to_le_bytes());
    raw[8..12].copy_from_slice(&[0x11, 0x22, 0x33, 0x44]);
    let in_path = dir.path().join("in.bin");
    fs::write(&in_path, &raw).unwrap();

    // 1. Patch numeric-looking FixedString + hex Bytes via --set
    let out_set = dir.path().join("out_set.bin");
    let pat = run_cli(&[
        "schema",
        "patch",
        in_path.to_str().unwrap(),
        "--schema",
        schema_path.to_str().unwrap(),
        "--set",
        "tag=1234",
        "--set",
        "raw_bytes=hex:DEADBEEF",
        "-o",
        out_set.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(
        pat.status.code(),
        Some(0),
        "schema patch --set bytes/string failed: {}",
        String::from_utf8_lossy(&pat.stderr)
    );
    let patched = fs::read(&out_set).unwrap();
    assert_eq!(&patched[0..6], b"1234\0\0");
    assert_eq!(&patched[8..12], &[0xDE, 0xAD, 0xBE, 0xEF]);

    // 2. Export CSV from decode, then feed that exact CSV back into `schema patch --csv`
    let csv_path = dir.path().join("roundtrip.csv");
    let dec = run_cli(&[
        "schema",
        "decode",
        out_set.to_str().unwrap(),
        "--schema",
        schema_path.to_str().unwrap(),
        "--csv",
        csv_path.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(
        dec.status.code(),
        Some(0),
        "schema decode --csv failed: {}",
        String::from_utf8_lossy(&dec.stderr)
    );

    let out_csv = dir.path().join("out_csv.bin");
    let pat_csv = run_cli(&[
        "schema",
        "patch",
        in_path.to_str().unwrap(),
        "--schema",
        schema_path.to_str().unwrap(),
        "--csv",
        csv_path.to_str().unwrap(),
        "-o",
        out_csv.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(
        pat_csv.status.code(),
        Some(0),
        "schema patch --csv round-trip failed: {}",
        String::from_utf8_lossy(&pat_csv.stderr)
    );
    assert_eq!(fs::read(&out_csv).unwrap(), patched);

    // 3. Odd-length hex value fails cleanly with non-zero exit code
    let bad_out = dir.path().join("bad.bin");
    let bad_pat = run_cli(&[
        "schema",
        "patch",
        in_path.to_str().unwrap(),
        "--schema",
        schema_path.to_str().unwrap(),
        "--set",
        "raw_bytes=hex:ABC",
        "-o",
        bad_out.to_str().unwrap(),
        "--json",
    ]);
    assert_ne!(bad_pat.status.code(), Some(0));
}

#[test]
fn table_scan_export_schema_and_csv_patch_roundtrip() {
    let dir = TempDir::new("table_roundtrip");

    // Build a synthetic GBA ROM containing:
    //  1) A 10-entry Wait State 0 pointer table at 0x200 (with 1 sparse NULL)
    //  2) A 32-row x 16-byte structured record table at 0x400
    let mut rom = vec![0xFFu8; 0x2000];
    let ptrs: [u32; 10] = [
        0x0800_1000,
        0x0800_1020,
        0x0000_0000,
        0x0800_1040,
        0x0800_1060,
        0x0800_1080,
        0x0800_10A0,
        0x0800_10C0,
        0x0800_10E0,
        0x0800_1100,
    ];
    for (i, ptr) in ptrs.iter().enumerate() {
        let off = 0x200 + i * 4;
        rom[off..off + 4].copy_from_slice(&ptr.to_le_bytes());
    }
    for i in 0..32usize {
        let row = 0x400 + i * 16;
        let hp = (100 + i * 17) as u16;
        let atk = (20 + (i * 7) % 100) as u8;
        let def = (10 + (i * 11) % 80) as u8;
        let ptr = 0x0800_1200u32 + (i as u32) * 32;
        let elem = (i % 4) as u8;
        let flags = if i % 2 == 0 { 0x01 } else { 0x03 };
        let price = (50 + i * 25) as u16;
        let extra = (i as u32) * 3;

        rom[row..row + 2].copy_from_slice(&hp.to_le_bytes());
        rom[row + 2] = atk;
        rom[row + 3] = def;
        rom[row + 4..row + 8].copy_from_slice(&ptr.to_le_bytes());
        rom[row + 8] = elem;
        rom[row + 9] = flags;
        rom[row + 10..row + 12].copy_from_slice(&price.to_le_bytes());
        rom[row + 12..row + 16].copy_from_slice(&extra.to_le_bytes());
    }

    let rom_path = dir.path().join("synthetic.gba");
    fs::write(&rom_path, &rom).unwrap();

    // 1. `gbakit table scan <rom.gba> --json` discovers both tables
    let scan = run_cli(&["table", "scan", rom_path.to_str().unwrap(), "--json"]);
    assert_eq!(
        scan.status.code(),
        Some(0),
        "table scan failed: {}",
        String::from_utf8_lossy(&scan.stderr)
    );
    let scan_v: Value = serde_json::from_slice(&scan.stdout).expect("table scan JSON");
    assert_eq!(scan_v["ok"], true);
    assert_eq!(scan_v["total_pointer_tables"], 1);
    assert_eq!(scan_v["total_record_tables"], 1);
    assert_eq!(scan_v["pointer_tables"][0]["offset"], "0x00000200");
    assert_eq!(scan_v["pointer_tables"][0]["entries"], 10);
    assert_eq!(scan_v["record_tables"][0]["offset"], "0x00000400");
    assert_eq!(scan_v["record_tables"][0]["stride"], 16);
    assert_eq!(scan_v["record_tables"][0]["count"], 32);

    // 2. `gbakit table export-schema` for pointer table -> `gbakit schema verify` passes
    let ptr_schema_path = dir.path().join("ptrs.schema.json");
    let exp_ptr = run_cli(&[
        "table",
        "export-schema",
        rom_path.to_str().unwrap(),
        "--offset",
        "0x200",
        "--count",
        "10",
        "--kind",
        "pointer",
        "-o",
        ptr_schema_path.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(
        exp_ptr.status.code(),
        Some(0),
        "table export-schema pointer failed: {}",
        String::from_utf8_lossy(&exp_ptr.stderr)
    );
    let ver_ptr = run_cli(&[
        "schema",
        "verify",
        rom_path.to_str().unwrap(),
        "--schema",
        ptr_schema_path.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(
        ver_ptr.status.code(),
        Some(0),
        "schema verify pointer table failed: {}",
        String::from_utf8_lossy(&ver_ptr.stderr)
    );

    // 3. `gbakit table export-schema` for record table -> `schema decode --csv` -> edit -> `schema patch --csv`
    let rec_schema_path = dir.path().join("records.schema.json");
    let exp_rec = run_cli(&[
        "table",
        "export-schema",
        rom_path.to_str().unwrap(),
        "--offset",
        "0x400",
        "--count",
        "32",
        "--stride",
        "16",
        "--kind",
        "record",
        "-o",
        rec_schema_path.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(
        exp_rec.status.code(),
        Some(0),
        "table export-schema record failed: {}",
        String::from_utf8_lossy(&exp_rec.stderr)
    );
    let exp_rec_v: Value = serde_json::from_slice(&exp_rec.stdout).expect("export record JSON");
    assert_eq!(exp_rec_v["ok"], true);
    assert_eq!(exp_rec_v["schema_version"], "formatkit.schema/1");

    let csv_path = dir.path().join("table.csv");
    let dec = run_cli(&[
        "schema",
        "decode",
        rom_path.to_str().unwrap(),
        "--schema",
        rec_schema_path.to_str().unwrap(),
        "--csv",
        csv_path.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(
        dec.status.code(),
        Some(0),
        "schema decode --csv failed: {}",
        String::from_utf8_lossy(&dec.stderr)
    );

    // Edit row 0's `u8_02` (originally 20) -> 77 in CSV
    let csv_text = fs::read_to_string(&csv_path).unwrap();
    let mut lines: Vec<String> = csv_text.lines().map(String::from).collect();
    assert_eq!(lines.len(), 33);
    let headers: Vec<&str> = lines[0].split(',').collect();
    let atk_col = headers
        .iter()
        .position(|&h| h == "u8_02")
        .expect("u8_02 column in exported CSV");
    let mut row0: Vec<String> = lines[1].split(',').map(String::from).collect();
    assert_eq!(row0[atk_col], "20");
    row0[atk_col] = "77".into();
    lines[1] = row0.join(",");
    let edited_csv_path = dir.path().join("edited.csv");
    fs::write(&edited_csv_path, format!("{}\n", lines.join("\n"))).unwrap();

    let patched_path = dir.path().join("patched.gba");
    let pat = run_cli(&[
        "schema",
        "patch",
        rom_path.to_str().unwrap(),
        "--schema",
        rec_schema_path.to_str().unwrap(),
        "--csv",
        edited_csv_path.to_str().unwrap(),
        "-o",
        patched_path.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(
        pat.status.code(),
        Some(0),
        "schema patch --csv failed: {}",
        String::from_utf8_lossy(&pat.stderr)
    );

    // Strict byte conservation: ONLY offset 0x402 changed (20 -> 77)!
    let patched = fs::read(&patched_path).unwrap();
    assert_eq!(patched.len(), rom.len());
    let diffs: Vec<usize> = rom
        .iter()
        .zip(patched.iter())
        .enumerate()
        .filter_map(|(idx, (a, b))| (a != b).then_some(idx))
        .collect();
    assert_eq!(diffs, vec![0x402]);
    assert_eq!(patched[0x402], 77);

    // 4. Invalid argument guards (no panics, clean non-zero exits)
    let bad_cases: &[&[&str]] = &[
        &["table", "scan", rom_path.to_str().unwrap(), "--min-entries", "0"],
        &[
            "table",
            "export-schema",
            rom_path.to_str().unwrap(),
            "--offset",
            "0x200",
            "--count",
            "0",
            "--kind",
            "pointer",
        ],
        &[
            "table",
            "export-schema",
            rom_path.to_str().unwrap(),
            "--offset",
            "0x200",
            "--count",
            "4",
            "--kind",
            "pointer",
            "--stride",
            "16",
        ],
        &[
            "table",
            "export-schema",
            rom_path.to_str().unwrap(),
            "--offset",
            "0x400",
            "--count",
            "4",
            "--kind",
            "record",
            "--stride",
            "0",
        ],
        &[
            "table",
            "export-schema",
            rom_path.to_str().unwrap(),
            "--offset",
            "0xFFFFFFFFFFFFFFFF",
            "--count",
            "4",
            "--kind",
            "pointer",
        ],
        &[
            "table",
            "export-schema",
            rom_path.to_str().unwrap(),
            "--offset",
            "0x200",
            "--count",
            "18446744073709551615",
            "--kind",
            "pointer",
        ],
    ];
    for args in bad_cases {
        let out = run_cli(args);
        assert_ne!(
            out.status.code(),
            Some(0),
            "expected non-zero exit for args {args:?}, got stdout={}",
            String::from_utf8_lossy(&out.stdout)
        );
    }
}

#[test]
fn schema_csv_roundtrip_skips_inactive_conditional_field_and_export_schema_guards_missing_output() {
    let dir = TempDir::new("schema_cond_csv");
    let schema_path = dir.path().join("cond.schema.json");
    let bin_path = dir.path().join("save.bin");
    let csv_path = dir.path().join("decoded.csv");
    let patched_path = dir.path().join("patched.bin");

    // SparseFields schema with a mode flag, an unconditional score, and two conditional
    // fields (u16 and FixedString) that are inactive when mode == 0.
    let schema_json = serde_json::json!({
        "schema_version": "formatkit.schema/1",
        "id": "test.conditional_sparse",
        "endian": "little",
        "coverage": "sparse",
        "outer_guards": [{ "kind": "exact_size", "bytes": 16 }],
        "body": {
            "kind": "sparse_fields",
            "fields": [
                { "name": "mode", "offset": 0, "field_type": { "kind": "u8" } },
                { "name": "score", "offset": 2, "field_type": { "kind": "u16" } },
                {
                    "name": "bonus_score",
                    "offset": 4,
                    "field_type": { "kind": "u16" },
                    "condition": { "kind": "equals", "field": "mode", "value": 1 }
                },
                {
                    "name": "bonus_tag",
                    "offset": 8,
                    "field_type": { "kind": "fixed_string", "len": 4, "encoding": { "kind": "ascii" }, "pad": 0, "trim": true },
                    "condition": { "kind": "equals", "field": "mode", "value": 1 }
                }
            ]
        }
    });
    fs::write(
        &schema_path,
        serde_json::to_string_pretty(&schema_json).unwrap(),
    )
    .expect("write schema");

    // Binary has mode = 0 (so bonus_score and bonus_tag are inactive / decode as Value::Null),
    // score = 100, and non-zero sentinel bytes at offsets 4..12 that must be conserved untouched.
    let mut raw = vec![0u8; 16];
    raw[0] = 0; // mode = 0
    raw[2..4].copy_from_slice(&100u16.to_le_bytes());
    raw[4..6].copy_from_slice(&0xBEEFu16.to_le_bytes());
    raw[8..12].copy_from_slice(b"KEEP");
    fs::write(&bin_path, &raw).expect("write bin");

    // 1. Decode to CSV
    let dec = run_cli(&[
        "schema",
        "decode",
        bin_path.to_str().unwrap(),
        "--schema",
        schema_path.to_str().unwrap(),
        "--csv",
        csv_path.to_str().unwrap(),
    ]);
    assert!(
        dec.status.success(),
        "schema decode --csv failed: {}",
        String::from_utf8_lossy(&dec.stderr)
    );
    let csv_text = fs::read_to_string(&csv_path).expect("read csv");
    assert!(csv_text.contains("mode,0\n"), "csv was:\n{csv_text}");
    assert!(csv_text.contains("score,100\n"), "csv was:\n{csv_text}");

    // 2. Modify score=250 and include empty cells for the inactive conditional fields
    //    (matching how Value::Null conditional fields serialize to empty CSV cells)
    let mut edited_csv = csv_text.replace("score,100", "score,250");
    if !edited_csv.contains("bonus_score,") {
        edited_csv.push_str("bonus_score,\n");
    }
    if !edited_csv.contains("bonus_tag,") {
        edited_csv.push_str("bonus_tag,\n");
    }
    fs::write(&csv_path, edited_csv).expect("write edited csv");

    let pat = run_cli(&[
        "schema",
        "patch",
        bin_path.to_str().unwrap(),
        "--schema",
        schema_path.to_str().unwrap(),
        "--csv",
        csv_path.to_str().unwrap(),
        "-o",
        patched_path.to_str().unwrap(),
    ]);
    assert!(
        pat.status.success(),
        "schema patch --csv failed on inactive conditional fields: {}",
        String::from_utf8_lossy(&pat.stderr)
    );

    let patched = fs::read(&patched_path).expect("read patched");
    assert_eq!(patched.len(), 16);
    assert_eq!(u16::from_le_bytes([patched[2], patched[3]]), 250);
    // Inactive conditional bytes must remain conserved untouched
    assert_eq!(&patched[4..6], &0xBEEFu16.to_le_bytes());
    assert_eq!(&patched[8..12], b"KEEP");

    // 3. `gbakit save export-schema <code?> -o` without a path must return a clear usage error
    for bad in [
        &["save", "export-schema", "BPRE", "-o"][..],
        &["save", "export-schema", "BPRE", "--output", "--json"][..],
    ] {
        let out = run_cli(bad);
        assert!(
            !out.status.success(),
            "expected error for {bad:?}, got stdout={}",
            String::from_utf8_lossy(&out.stdout)
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains("missing path argument"),
            "expected clear usage error in stderr, got: {stderr}"
        );
    }
}

#[test]
fn gba_data_schema_map_verify_assets_extract_replace_cli() {
    let dir = TempDir::new("gba_data_schema_cli");
    let mut rom = vec![0xFFu8; 4096];
    rom[0..4].copy_from_slice(&0xEA00_002Eu32.to_le_bytes());
    rom[0x04] = 0x24;
    rom[0xA0..0xAC].copy_from_slice(b"DATASCHEMA  ");
    rom[0xAC..0xB0].copy_from_slice(b"ADSE");
    rom[0xB0..0xB2].copy_from_slice(b"01");
    rom[0xB2] = 0x96;
    rom[0xBD] = compute_header_complement(&rom[0xA0..0xBD]);

    let table_off = 0x0200usize;
    let raw_table: [u8; 18] = [
        1, 0xAA, 10, 0, 100, 0,
        2, 0xBB, 25, 0, 250, 0,
        3, 0xCC, 40, 0, 244, 1,
    ];
    rom[table_off..table_off + raw_table.len()].copy_from_slice(&raw_table);

    let rom_path = dir.path().join("test.gba");
    fs::write(&rom_path, &rom).unwrap();

    let schema = serde_json::json!({
        "schema_version": "formatkit.schema/1",
        "id": "synthetic.cli.items",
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

    let map_doc = serde_json::json!({
        "schema": "formatkit.asset-map.v1",
        "schema_version": 1,
        "kit": "gbakit",
        "media": {
            "kind": "flat-rom",
            "fingerprint": { "rom_sha256": gbakit::asset_map::sha256_hex(&rom) },
            "total_bytes": rom.len()
        },
        "entries": [
            {
                "id": "items",
                "offset": table_off,
                "size": raw_table.len(),
                "status": "mapped",
                "format_id": "gba.data.schema",
                "mapping": {
                    "kind": "exe-indexed",
                    "params": { "schema": schema }
                }
            }
        ]
    });
    let map_path = dir.path().join("map.json");
    fs::write(&map_path, serde_json::to_string_pretty(&map_doc).unwrap()).unwrap();

    // 1. `gbakit map verify` passes 4-step gba.data.schema verification
    let ver = run_cli(&[
        "map",
        "verify",
        rom_path.to_str().unwrap(),
        map_path.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(
        ver.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&ver.stderr)
    );
    let ver_v: Value = serde_json::from_slice(&ver.stdout).unwrap();
    assert_eq!(ver_v["valid"], true);
    assert_eq!(ver_v["entries_decoded"], 1);

    // 2. `gbakit assets extract --id items` writes structured JSON with schema_id/claimed_bytes/value
    let extracted_json_path = dir.path().join("items.json");
    let ext = run_cli(&[
        "assets",
        "extract",
        rom_path.to_str().unwrap(),
        "--asset-map",
        map_path.to_str().unwrap(),
        "--id",
        "items",
        "-o",
        extracted_json_path.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(
        ext.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&ext.stderr)
    );
    let mut extracted: Value =
        serde_json::from_str(&fs::read_to_string(&extracted_json_path).unwrap()).unwrap();
    assert_eq!(extracted["schema_id"], "synthetic.cli.items");
    assert_eq!(extracted["claimed_bytes"], 15);
    assert_eq!(extracted["value"]["rows"][0]["atk"], 10);
    assert_eq!(extracted["value"]["rows"][2]["cost"], 500);

    // 3a. `gbakit assets replace` via explicit edit list
    let edits_path = dir.path().join("edits.json");
    fs::write(
        &edits_path,
        serde_json::to_string_pretty(&serde_json::json!([
            { "path": "rows[0].atk", "value": 123 },
            { "path": "rows[2].cost", "value": 888 }
        ]))
        .unwrap(),
    )
    .unwrap();
    let rom_out1 = dir.path().join("patched1.gba");
    let rep1 = run_cli(&[
        "assets",
        "replace",
        rom_path.to_str().unwrap(),
        "--asset-map",
        map_path.to_str().unwrap(),
        "--id",
        "items",
        "--input",
        edits_path.to_str().unwrap(),
        "-o",
        rom_out1.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(
        rep1.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&rep1.stderr)
    );
    let patched1 = fs::read(&rom_out1).unwrap();
    assert_eq!(patched1[table_off + 1], 0xAA);
    assert_eq!(patched1[table_off + 7], 0xBB);
    assert_eq!(patched1[table_off + 13], 0xCC);
    assert_eq!(
        u16::from_le_bytes([patched1[table_off + 2], patched1[table_off + 3]]),
        123
    );
    assert_eq!(
        u16::from_le_bytes([patched1[table_off + 16], patched1[table_off + 17]]),
        888
    );

    // 3b. `gbakit assets replace` via edited extracted JSON envelope (tree diff mode)
    extracted["value"]["rows"][1]["atk"] = serde_json::json!(456);
    let tree_path = dir.path().join("edited_tree.json");
    fs::write(&tree_path, serde_json::to_string_pretty(&extracted).unwrap()).unwrap();
    let rom_out2 = dir.path().join("patched2.gba");
    let rep2 = run_cli(&[
        "assets",
        "replace",
        rom_path.to_str().unwrap(),
        "--asset-map",
        map_path.to_str().unwrap(),
        "--id",
        "items",
        "--input",
        tree_path.to_str().unwrap(),
        "-o",
        rom_out2.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(
        rep2.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&rep2.stderr)
    );
    let patched2 = fs::read(&rom_out2).unwrap();
    assert_eq!(patched2[table_off + 1], 0xAA);
    assert_eq!(patched2[table_off + 7], 0xBB);
    assert_eq!(patched2[table_off + 13], 0xCC);
    assert_eq!(
        u16::from_le_bytes([patched2[table_off + 8], patched2[table_off + 9]]),
        456
    );
}

#[test]
fn asset_map_schema_kind_and_schema_ref_cli_roundtrip() {
    let dir = TempDir::new("schema_ref_cli");
    let mut rom = make_synthetic_rom();
    let table_off = 0x0100usize;
    rom[table_off..table_off + 2].copy_from_slice(&10u16.to_le_bytes());
    rom[table_off + 2..table_off + 4].copy_from_slice(&200u16.to_le_bytes());
    rom[table_off + 4..table_off + 6].copy_from_slice(&20u16.to_le_bytes());
    rom[table_off + 6..table_off + 8].copy_from_slice(&350u16.to_le_bytes());

    let rom_path = dir.path().join("game.gba");
    fs::write(&rom_path, &rom).unwrap();

    let schema_doc = serde_json::json!({
        "schema_version": "formatkit.schema/1",
        "id": "cli.shared_items",
        "endian": "little",
        "coverage": "sparse",
        "body": {
            "kind": "record_table",
            "stride": 4,
            "count": { "kind": "fixed", "count": 2 },
            "fields": [
                { "name": "id", "offset": 0, "field_type": { "kind": "u16" } },
                { "name": "cost", "offset": 2, "field_type": { "kind": "u16" } }
            ]
        }
    });

    let map_doc = serde_json::json!({
        "schema": "formatkit.asset-map.v1",
        "schema_version": 1,
        "kit": "gbakit",
        "media": {
            "kind": "flat-rom",
            "fingerprint": { "rom_sha256": gbakit::asset_map::sha256_hex(&rom) },
            "total_bytes": rom.len() as u64
        },
        "shared": {
            "schemas": {
                "shared_items": schema_doc
            }
        },
        "entries": [
            {
                "id": "shop_items",
                "offset": table_off as u64,
                "size": 8,
                "sha256": gbakit::asset_map::sha256_hex(&rom[table_off..table_off + 8]),
                "status": "mapped",
                "format_id": "gba.data.schema",
                "mapping": {
                    "kind": "schema",
                    "schema_ref": "shared_items"
                }
            }
        ]
    });
    let map_path = dir.path().join("map.json");
    fs::write(&map_path, serde_json::to_string_pretty(&map_doc).unwrap()).unwrap();

    // 1. map verify
    let ver = run_cli(&[
        "map",
        "verify",
        rom_path.to_str().unwrap(),
        map_path.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(ver.status.code(), Some(0), "stderr: {}", String::from_utf8_lossy(&ver.stderr));
    let ver_json: Value = serde_json::from_slice(&ver.stdout).unwrap();
    assert_eq!(ver_json["valid"], true);

    // 2. assets extract
    let extracted_path = dir.path().join("shop_items.json");
    let ext = run_cli(&[
        "assets",
        "extract",
        rom_path.to_str().unwrap(),
        "--asset-map",
        map_path.to_str().unwrap(),
        "--id",
        "shop_items",
        "-o",
        extracted_path.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(ext.status.code(), Some(0), "stderr: {}", String::from_utf8_lossy(&ext.stderr));
    let extracted: Value =
        serde_json::from_str(&fs::read_to_string(&extracted_path).unwrap()).unwrap();
    assert_eq!(extracted["value"]["rows"][0]["cost"], 200);
    assert_eq!(extracted["value"]["rows"][1]["cost"], 350);

    // 3. assets replace
    let edits_path = dir.path().join("edits.json");
    fs::write(
        &edits_path,
        serde_json::to_string_pretty(&serde_json::json!([
            { "path": "rows[1].cost", "value": 999 }
        ]))
        .unwrap(),
    )
    .unwrap();
    let rom_out = dir.path().join("patched.gba");
    let rep = run_cli(&[
        "assets",
        "replace",
        rom_path.to_str().unwrap(),
        "--asset-map",
        map_path.to_str().unwrap(),
        "--id",
        "shop_items",
        "--input",
        edits_path.to_str().unwrap(),
        "-o",
        rom_out.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(rep.status.code(), Some(0), "stderr: {}", String::from_utf8_lossy(&rep.stderr));
    let patched = fs::read(&rom_out).unwrap();
    assert_eq!(u16::from_le_bytes([patched[table_off + 6], patched[table_off + 7]]), 999);
}

#[test]
fn cli_contract_overwrite_refused_and_usage_exit_2_json_envelope() {
    let dir = TempDir::new("contract_exit2");
    let rom = make_synthetic_rom();
    let rom_path = dir.path().join("test.gba");
    fs::write(&rom_path, &rom).unwrap();

    // 1. checksum --fix in-place without --force -> exit 2 + JSON stderr envelope
    let out = run_cli(&["checksum", rom_path.to_str().unwrap(), "--fix", "--json"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty(), "stdout must be empty on exit 2");
    let err: Value = serde_json::from_slice(&out.stderr).expect("valid json stderr");
    assert_eq!(err["ok"], false);
    assert_eq!(err["error"]["code"], "cli_usage");
    assert_eq!(err["error"]["exit_code"], 2);

    // 2. checksum --output without --fix -> exit 2 + JSON stderr envelope
    let out_path = dir.path().join("out.gba");
    let out = run_cli(&[
        "checksum",
        rom_path.to_str().unwrap(),
        "--output",
        out_path.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    let err: Value = serde_json::from_slice(&out.stderr).expect("valid json stderr");
    assert_eq!(err["ok"], false);
    assert_eq!(err["error"]["code"], "cli_usage");
    assert_eq!(err["error"]["exit_code"], 2);

    // 3. unknown `text` subcommand -> exit 2 + JSON stderr envelope
    let out = run_cli(&["text", "bogus-subcmd", "--json"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    let err: Value = serde_json::from_slice(&out.stderr).expect("valid json stderr");
    assert_eq!(err["ok"], false);
    assert_eq!(err["error"]["code"], "cli_usage");
    assert_eq!(err["error"]["exit_code"], 2);

    // 4. assets export into non-empty output directory without --force -> exit 2 + JSON stderr envelope
    let out_dir = dir.path().join("nonempty_export");
    fs::create_dir_all(&out_dir).unwrap();
    fs::write(out_dir.join("sentinel.txt"), b"keep").unwrap();
    let out = run_cli(&[
        "assets",
        "export",
        rom_path.to_str().unwrap(),
        "-o",
        out_dir.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    let err: Value = serde_json::from_slice(&out.stderr).expect("valid json stderr");
    assert_eq!(err["ok"], false);
    assert_eq!(err["error"]["code"], "cli_usage");
    assert_eq!(err["error"]["exit_code"], 2);
}

#[test]
fn cli_contract_save_fix_strict_and_force_guard() {
    let dir = TempDir::new("save_fix_strict");
    let def = gbakit::saves::find("a4fe")
        .expect("load a4fe save def")
        .expect("a4fe save def present");

    // 1. Corrupt-magic invalid save: fix_checksums cannot make magic valid; --strict MUST fail exit 1
    let mut bad_magic = vec![0u8; def.size_bytes];
    bad_magic[0..4].copy_from_slice(b"NOPE");
    let bad_path = dir.path().join("bad_magic.sav");
    fs::write(&bad_path, &bad_magic).unwrap();

    let strict_out = dir.path().join("strict_out.sav");
    let out = run_cli(&[
        "save",
        "fix",
        &def.id,
        bad_path.to_str().unwrap(),
        "-o",
        strict_out.to_str().unwrap(),
        "--strict",
        "--json",
    ]);
    assert_eq!(
        out.status.code(),
        Some(1),
        "save fix --strict must exit 1 on invalid save; stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.stdout.is_empty(), "stdout must be empty on --json error");
    assert!(
        !strict_out.exists(),
        "save fix --strict must not write output on failure"
    );
    let err: Value = serde_json::from_slice(&out.stderr).expect("valid json stderr");
    assert_eq!(err["ok"], false);
    assert_eq!(err["error"]["exit_code"], 1);

    // 2. Valid magic + corrupted checksum: save fix --strict repairs and exits 0
    let mut repairable = vec![0u8; def.size_bytes];
    repairable[0..4].copy_from_slice(b"INTI");
    gbakit::save::fix_checksums(&def, &mut repairable).expect("seed valid save");
    repairable[def.checksums[0].stored_offset] ^= 0xFF;
    let repairable_path = dir.path().join("repairable.sav");
    fs::write(&repairable_path, &repairable).unwrap();

    let fixed_path = dir.path().join("fixed.sav");
    let out = run_cli(&[
        "save",
        "fix",
        &def.id,
        repairable_path.to_str().unwrap(),
        "-o",
        fixed_path.to_str().unwrap(),
        "--strict",
        "--json",
    ]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "save fix --strict should succeed on repairable save; stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    let fixed_bytes = fs::read(&fixed_path).unwrap();
    assert!(gbakit::save::verify_save(&def, &fixed_bytes).unwrap().valid);

    // 3. Overwrite guard on save fix without --force -> exit 2 + JSON stderr envelope
    let refused = run_cli(&[
        "save",
        "fix",
        &def.id,
        repairable_path.to_str().unwrap(),
        "-o",
        fixed_path.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(refused.status.code(), Some(2));
    assert!(refused.stdout.is_empty());
    let err: Value = serde_json::from_slice(&refused.stderr).expect("valid json stderr");
    assert_eq!(err["ok"], false);
    assert_eq!(err["error"]["code"], "cli_usage");
    assert_eq!(err["error"]["exit_code"], 2);
}

#[test]
fn cli_contract_sound_and_assets_strict_modes() {
    let dir = TempDir::new("sound_assets_strict");
    let rom = make_synthetic_rom();
    let rom_path = dir.path().join("empty_sound.gba");
    fs::write(&rom_path, &rom).unwrap();

    // 1. sound list --strict on a ROM with 0 tracks -> exit 1 + JSON stderr envelope
    let out = run_cli(&[
        "sound",
        "list",
        rom_path.to_str().unwrap(),
        "--strict",
        "--json",
    ]);
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    let err: Value = serde_json::from_slice(&out.stderr).expect("valid json stderr");
    assert_eq!(err["ok"], false);
    assert_eq!(err["error"]["exit_code"], 1);

    // 2. sound render --strict rejects M4A track that falls back to synthetic voice waveforms
    let mut m4a_rom = vec![0u8; 0x10000];
    m4a_rom[0..4].copy_from_slice(&[0x00, 0x00, 0x00, 0xEA]);
    m4a_rom[0xA0..0xAC].copy_from_slice(b"STRICTMA4   ");
    m4a_rom[0xAC..0xB0].copy_from_slice(b"BSMA");
    m4a_rom[0xB0..0xB2].copy_from_slice(b"01");
    m4a_rom[0xB2] = 0x96;
    m4a_rom[0xBD] = compute_header_complement(&m4a_rom[0xA0..0xBD]);
    // Track 0 at 0x4000 (Tempo 120, NoteOn key 60 vel 100 dur 24, Fine)
    m4a_rom[0x4000..0x4006].copy_from_slice(&[0xBB, 60, 0xE7, 60, 100, 0xB1]);
    // Song 0 header at 0x3000 with voicegroup pointing to 0x0800_2000 (empty/PSG fallback voices)
    m4a_rom[0x3000..0x3008].copy_from_slice(&[1, 0, 10, 0, 0x00, 0x20, 0x00, 0x08]);
    m4a_rom[0x3008..0x300C].copy_from_slice(&0x0800_4000u32.to_le_bytes());
    // Song table at 0x5000 (1 entry)
    m4a_rom[0x5000..0x5004].copy_from_slice(&0x0800_3000u32.to_le_bytes());
    // Thumb m4aSongNumStart signature at 0x800
    m4a_rom[0x800..0x80C].copy_from_slice(&[
        0x00, 0x04, 0x07, 0x4a, 0x08, 0x49, 0x40, 0x0b, 0x40, 0x18, 0x83, 0x88,
    ]);
    m4a_rom[0x828..0x82C].copy_from_slice(&0x0800_5000u32.to_le_bytes());
    let m4a_path = dir.path().join("fallback_m4a.gba");
    fs::write(&m4a_path, &m4a_rom).unwrap();

    let wav_strict = dir.path().join("strict.wav");
    let out = run_cli(&[
        "sound",
        "render",
        m4a_path.to_str().unwrap(),
        "--track",
        "0",
        "--seconds",
        "0.5",
        "-o",
        wav_strict.to_str().unwrap(),
        "--strict",
        "--json",
    ]);
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    assert!(!wav_strict.exists(), "strict render must not write degraded WAV");
    let err: Value = serde_json::from_slice(&out.stderr).expect("valid json stderr");
    assert_eq!(err["ok"], false);
    assert_eq!(err["error"]["exit_code"], 1);

    // Without --strict, fallback render succeeds with exit 0
    let out_ok = run_cli(&[
        "sound",
        "render",
        m4a_path.to_str().unwrap(),
        "--track",
        "0",
        "--seconds",
        "0.5",
        "-o",
        wav_strict.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(out_ok.status.code(), Some(0));
    assert!(wav_strict.exists());

    // 3. assets export --strict succeeds when all exportable (Identified/Mapped) entries export,
    // even when Opaque/Unknown padding entries exist in the map.
    let map_path = dir.path().join("partial_map.json");
    let gen = run_cli(&[
        "map",
        "generate",
        rom_path.to_str().unwrap(),
        "-o",
        map_path.to_str().unwrap(),
    ]);
    assert_eq!(gen.status.code(), Some(0));

    let export_dir = dir.path().join("strict_export");
    let out_ok = run_cli(&[
        "assets",
        "export",
        rom_path.to_str().unwrap(),
        "--asset-map",
        map_path.to_str().unwrap(),
        "-o",
        export_dir.to_str().unwrap(),
        "--strict",
        "--json",
    ]);
    assert_eq!(out_ok.status.code(), Some(0));

    // 4. assets export --strict rejects a map with 0 exportable entries (exit 1 + JSON stderr).
    let mut empty_map: Value =
        serde_json::from_str(&fs::read_to_string(&map_path).unwrap()).unwrap();
    if let Some(entries) = empty_map["entries"].as_array_mut() {
        entries.retain(|e| {
            matches!(
                e["status"].as_str(),
                Some("opaque" | "unknown")
            )
        });
    }
    let empty_map_path = dir.path().join("opaque_only_map.json");
    fs::write(
        &empty_map_path,
        serde_json::to_string_pretty(&empty_map).unwrap(),
    )
    .unwrap();
    let empty_export_dir = dir.path().join("strict_export_empty");
    let out = run_cli(&[
        "assets",
        "export",
        rom_path.to_str().unwrap(),
        "--asset-map",
        empty_map_path.to_str().unwrap(),
        "-o",
        empty_export_dir.to_str().unwrap(),
        "--strict",
        "--json",
    ]);
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    let err: Value = serde_json::from_slice(&out.stderr).expect("valid json stderr");
    assert_eq!(err["ok"], false);
    assert_eq!(err["error"]["exit_code"], 1);
}
