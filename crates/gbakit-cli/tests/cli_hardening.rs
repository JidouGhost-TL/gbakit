//! CI / automation contract hardening tests for `gbakit`:
//! - `gbakit --json patch apply|create` and trailing `--json`
//! - `gbakit checksum --check` / `--strict` CI gate exit codes
//! - Consistent `--force` overwrite guard (exit 2 without `--force`, exit 0 with `--force`)
//! - Graceful `BrokenPipe` handling without Rust panic backtraces

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use gbakit::compress::encode_lz77;
use gbakit::gfx::{encode_tile_4bpp, rgb8_to_bgr555, ScrEntry};
use gbakit::rom::compute_header_complement;
use serde_json::Value;

static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let id = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let path = std::env::temp_dir().join(format!("gbakit_hardening_{tag}_{pid}_{id}"));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp dir");
        Self(path)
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

fn gbakit_bin() -> &'static str {
    env!("CARGO_BIN_EXE_gbakit")
}

fn run_cli(args: &[&str]) -> Output {
    Command::new(gbakit_bin())
        .args(args)
        .output()
        .expect("spawn gbakit")
}

fn p(path: &Path) -> &str {
    path.to_str().expect("utf-8 temp path")
}

fn make_valid_rom(size: usize) -> Vec<u8> {
    let mut rom = vec![0u8; size];
    rom[0..4].copy_from_slice(&0xEA00_002Eu32.to_le_bytes());
    rom[0x04] = 0x24;
    rom[0xA0..0xAC].copy_from_slice(b"HARDENTEST  ");
    rom[0xAC..0xB0].copy_from_slice(b"AHDE");
    rom[0xB0..0xB2].copy_from_slice(b"01");
    rom[0xB2] = 0x96;
    rom[0xBD] = compute_header_complement(&rom[0xA0..0xBD]);
    rom
}

fn make_minimal_ppm_8x8() -> Vec<u8> {
    let mut ppm = b"P6\n8 8\n255\n".to_vec();
    for _ in 0..64 {
        ppm.extend_from_slice(&[255, 0, 0]);
    }
    ppm
}

fn make_minimal_wav_pcm16(samples: &[i16], rate: u32) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut wav = Vec::with_capacity(44 + data_len as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_len).to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&1u16.to_le_bytes()); // mono
    wav.extend_from_slice(&rate.to_le_bytes());
    wav.extend_from_slice(&(rate * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        wav.extend_from_slice(&s.to_le_bytes());
    }
    wav
}

fn assert_overwrite_refused(out: &Output, label: &str) {
    assert_eq!(
        out.status.code(),
        Some(2),
        "{label}: expected exit code 2 on overwrite refusal\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("refusing to overwrite"),
        "{label}: expected 'refusing to overwrite' in stderr, got: {stderr}"
    );
}

fn assert_overwrite_refused_json(out: &Output, label: &str) {
    assert_overwrite_refused(out, label);
    let env: Value =
        serde_json::from_slice(&out.stderr).expect("overwrite refusal should emit JSON error envelope");
    assert_eq!(env["ok"], false);
    assert_eq!(env["error"]["code"], "cli_usage");
    assert_eq!(env["error"]["exit_code"], 2);
}

#[test]
fn patch_create_and_apply_global_and_trailing_json() {
    let dir = TempDir::new("patch_json");
    let orig_bytes = b"CleanRoomBaseRomData0123456789ABCDEF";
    let mut mod_bytes = orig_bytes.to_vec();
    mod_bytes[9..15].copy_from_slice(b"HACKED");

    let orig_path = dir.path().join("orig.gba");
    let mod_path = dir.path().join("mod.gba");
    fs::write(&orig_path, orig_bytes).unwrap();
    fs::write(&mod_path, &mod_bytes).unwrap();

    // 1. `gbakit patch create ... --json`
    let patch_trailing = dir.path().join("trailing.ips");
    let out = run_cli(&[
        "patch",
        "create",
        p(&orig_path),
        p(&mod_path),
        "-o",
        p(&patch_trailing),
        "--json",
    ]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "patch create --json failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: Value = serde_json::from_slice(&out.stdout).expect("valid JSON from patch create");
    assert_eq!(v["ok"], true);
    assert_eq!(v["format"], "ips");
    assert_eq!(v["orig_bytes"], orig_bytes.len());
    assert_eq!(v["modified_bytes"], mod_bytes.len());
    assert!(v["bytes"].as_u64().unwrap() > 0);

    // 2. `gbakit --json patch create ...` (global --json before subcommand)
    let patch_global = dir.path().join("global.bps");
    let out = run_cli(&[
        "--json",
        "patch",
        "create",
        p(&orig_path),
        p(&mod_path),
        "-o",
        p(&patch_global),
    ]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "--json patch create failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: Value =
        serde_json::from_slice(&out.stdout).expect("valid JSON from --json patch create");
    assert_eq!(v["ok"], true);
    assert_eq!(v["format"], "bps");

    // 3. `gbakit --json patch apply <patch> <in> <out>` (global --json)
    let applied_global = dir.path().join("applied_global.gba");
    let out = run_cli(&[
        "--json",
        "patch",
        "apply",
        p(&patch_global),
        p(&orig_path),
        p(&applied_global),
    ]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "--json patch apply failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: Value = serde_json::from_slice(&out.stdout).expect("valid JSON from --json patch apply");
    assert_eq!(v["ok"], true);
    assert_eq!(v["bytes"], mod_bytes.len());
    assert_eq!(v["patch"], p(&patch_global));
    assert_eq!(v["input"], p(&orig_path));
    assert_eq!(v["output"], p(&applied_global));
    assert_eq!(fs::read(&applied_global).unwrap(), mod_bytes);

    // 4. `gbakit patch apply <patch> <in> <out> --json` (trailing --json)
    let applied_trailing = dir.path().join("applied_trailing.gba");
    let out = run_cli(&[
        "patch",
        "apply",
        p(&patch_trailing),
        p(&orig_path),
        p(&applied_trailing),
        "--json",
    ]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "patch apply --json failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: Value =
        serde_json::from_slice(&out.stdout).expect("valid JSON from patch apply --json");
    assert_eq!(v["ok"], true);
    assert_eq!(v["bytes"], mod_bytes.len());
    assert_eq!(fs::read(&applied_trailing).unwrap(), mod_bytes);
}

#[test]
fn checksum_check_and_strict_ci_gate() {
    let dir = TempDir::new("checksum_check");
    let valid_rom = make_valid_rom(0x400);
    let mut corrupt_rom = valid_rom.clone();
    corrupt_rom[0xBD] ^= 0xFF;

    let valid_path = dir.path().join("valid.gba");
    let corrupt_path = dir.path().join("corrupt.gba");
    fs::write(&valid_path, &valid_rom).unwrap();
    fs::write(&corrupt_path, &corrupt_rom).unwrap();

    // 1. Default `gbakit checksum <corrupt.gba>` remains backward-compatible (exits 0, valid=false)
    let out = run_cli(&["checksum", p(&corrupt_path), "--json"]);
    assert_eq!(out.status.code(), Some(0));
    let v: Value = serde_json::from_slice(&out.stdout).expect("valid JSON");
    assert_eq!(v["valid"], false);

    // 2. `gbakit checksum <corrupt.gba> --check` exits 1 (text mode)
    let out = run_cli(&["checksum", p(&corrupt_path), "--check"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stdout).contains("valid: false"));
    assert!(String::from_utf8_lossy(&out.stderr).contains("checksum"));

    // 3. `gbakit checksum <corrupt.gba> --check --json` emits normal JSON on stdout + error envelope on stderr + exits 1
    let out = run_cli(&["checksum", p(&corrupt_path), "--check", "--json"]);
    assert_eq!(out.status.code(), Some(1));
    let v: Value = serde_json::from_slice(&out.stdout).expect("stdout JSON on --check fail");
    assert_eq!(v["valid"], false);
    let err: Value = serde_json::from_slice(&out.stderr).expect("stderr JSON error envelope");
    assert_eq!(err["ok"], false);
    assert_eq!(err["error"]["code"], "checksum_mismatch");
    assert_eq!(err["error"]["exit_code"], 1);

    // 4. `--strict` alias behaves identically to `--check`
    let out = run_cli(&["checksum", p(&corrupt_path), "--strict"]);
    assert_eq!(out.status.code(), Some(1));

    // 5. `gbakit checksum <valid.gba> --check` exits 0
    let out = run_cli(&["checksum", p(&valid_path), "--check", "--json"]);
    assert_eq!(out.status.code(), Some(0));
    let v: Value = serde_json::from_slice(&out.stdout).expect("stdout JSON on --check pass");
    assert_eq!(v["valid"], true);
}

#[test]
fn force_overwrite_guard_rom_expand_patch_and_schema_patch() {
    let dir = TempDir::new("force_core");
    let rom = make_valid_rom(0x1000);
    let rom_path = dir.path().join("in.gba");
    fs::write(&rom_path, &rom).unwrap();

    // --- rom expand ---
    let expanded_path = dir.path().join("expanded.gba");
    fs::write(&expanded_path, b"EXISTING").unwrap();

    let refused = run_cli(&[
        "rom",
        "expand",
        p(&rom_path),
        "--size",
        "8K",
        "--exact",
        "-o",
        p(&expanded_path),
        "--json",
    ]);
    assert_overwrite_refused_json(&refused, "rom expand");
    assert_eq!(fs::read(&expanded_path).unwrap(), b"EXISTING");

    let forced = run_cli(&[
        "rom",
        "expand",
        p(&rom_path),
        "--size",
        "8K",
        "--exact",
        "-o",
        p(&expanded_path),
        "--force",
        "--json",
    ]);
    assert_eq!(
        forced.status.code(),
        Some(0),
        "rom expand --force failed: {}",
        String::from_utf8_lossy(&forced.stderr)
    );
    assert_eq!(fs::read(&expanded_path).unwrap().len(), 8192);

    // --- patch create & patch apply ---
    let mut mod_rom = rom.clone();
    mod_rom[0x200] = 0xAA;
    let mod_path = dir.path().join("mod.gba");
    fs::write(&mod_path, &mod_rom).unwrap();

    let patch_path = dir.path().join("diff.ips");
    fs::write(&patch_path, b"OLD_PATCH").unwrap();

    let refused = run_cli(&[
        "patch",
        "create",
        p(&rom_path),
        p(&mod_path),
        "-o",
        p(&patch_path),
        "--json",
    ]);
    assert_overwrite_refused_json(&refused, "patch create");
    assert_eq!(fs::read(&patch_path).unwrap(), b"OLD_PATCH");

    let forced = run_cli(&[
        "patch",
        "create",
        p(&rom_path),
        p(&mod_path),
        "-o",
        p(&patch_path),
        "--force",
        "--json",
    ]);
    assert_eq!(forced.status.code(), Some(0));

    let applied_path = dir.path().join("applied.gba");
    fs::write(&applied_path, b"OLD_ROM").unwrap();

    let refused = run_cli(&[
        "patch",
        "apply",
        p(&patch_path),
        p(&rom_path),
        p(&applied_path),
        "--json",
    ]);
    assert_overwrite_refused_json(&refused, "patch apply");
    assert_eq!(fs::read(&applied_path).unwrap(), b"OLD_ROM");

    let forced = run_cli(&[
        "patch",
        "apply",
        p(&patch_path),
        p(&rom_path),
        p(&applied_path),
        "--force",
        "--json",
    ]);
    assert_eq!(forced.status.code(), Some(0));
    assert_eq!(fs::read(&applied_path).unwrap(), mod_rom);

    // --- schema patch ---
    let bin_path = dir.path().join("data.bin");
    fs::write(&bin_path, [10u8, 0, 20, 0]).unwrap();
    let schema_path = dir.path().join("test.schema.json");
    fs::write(
        &schema_path,
        r#"{
  "schema_version": "formatkit.schema/1",
  "id": "test_hardening",
  "endian": "little",
  "coverage": "sparse",
  "outer_guards": [{ "kind": "exact_size", "bytes": 4 }],
  "body": {
    "kind": "sparse_fields",
    "fields": [
      { "name": "hp", "offset": 0, "field_type": { "kind": "u16" } },
      { "name": "mp", "offset": 2, "field_type": { "kind": "u16" } }
    ]
  }
}"#,
    )
    .unwrap();

    let schema_out = dir.path().join("patched.bin");
    fs::write(&schema_out, b"OLD_BIN").unwrap();

    let refused = run_cli(&[
        "schema",
        "patch",
        p(&bin_path),
        "--schema",
        p(&schema_path),
        "--set",
        "hp=99",
        "-o",
        p(&schema_out),
        "--json",
    ]);
    assert_overwrite_refused_json(&refused, "schema patch");
    assert_eq!(fs::read(&schema_out).unwrap(), b"OLD_BIN");

    let forced = run_cli(&[
        "schema",
        "patch",
        p(&bin_path),
        "--schema",
        p(&schema_path),
        "--set",
        "hp=99",
        "-o",
        p(&schema_out),
        "--force",
        "--json",
    ]);
    assert_eq!(forced.status.code(), Some(0));
    assert_eq!(fs::read(&schema_out).unwrap(), [99u8, 0, 20, 0]);
}

#[test]
fn force_overwrite_guard_gfx_audio_and_text_commands() {
    let dir = TempDir::new("force_modding");
    let mut rom = make_valid_rom(0x4000);

    // Palette at 0x200
    for i in 0..16 {
        let col = rgb8_to_bgr555((i * 16) as u8, 0, 0);
        rom[0x200 + i * 2..0x200 + i * 2 + 2].copy_from_slice(&col.to_le_bytes());
    }
    // LZ77 4bpp tile at 0x400
    let raw_tile = encode_tile_4bpp(&[1u8; 64]).unwrap();
    let lz_tile = encode_lz77(&raw_tile).unwrap();
    rom[0x400..0x400 + lz_tile.len()].copy_from_slice(&lz_tile);

    // LZ77 2x2 tilemap at 0x600
    let mut raw_map = Vec::new();
    for _ in 0..4 {
        let entry = ScrEntry {
            tile_index: 0,
            h_flip: false,
            v_flip: false,
            palette_bank: 0,
        };
        raw_map.extend_from_slice(&entry.to_u16().to_le_bytes());
    }
    let lz_map = encode_lz77(&raw_map).unwrap();
    rom[0x600..0x600 + lz_map.len()].copy_from_slice(&lz_map);

    // Null-terminated ASCII string at 0x800
    rom[0x800..0x806].copy_from_slice(b"HELLO\0");

    let rom_path = dir.path().join("base.gba");
    fs::write(&rom_path, &rom).unwrap();

    let ppm_path = dir.path().join("tile.ppm");
    fs::write(&ppm_path, make_minimal_ppm_8x8()).unwrap();

    let scr_path = dir.path().join("map.scr");
    fs::write(&scr_path, &raw_map).unwrap();

    let wav_path = dir.path().join("beep.wav");
    fs::write(&wav_path, make_minimal_wav_pcm16(&[0, 1000, -1000, 0], 11025)).unwrap();

    // --- gfx replace ---
    let gfx_out = dir.path().join("gfx_out.gba");
    fs::write(&gfx_out, b"SENTINEL").unwrap();
    let refused = run_cli(&[
        "gfx",
        "replace",
        p(&rom_path),
        "--offset",
        "0x400",
        "--image",
        p(&ppm_path),
        "--palette-offset",
        "0x200",
        "-o",
        p(&gfx_out),
        "--json",
    ]);
    assert_overwrite_refused_json(&refused, "gfx replace");
    assert_eq!(fs::read(&gfx_out).unwrap(), b"SENTINEL");

    let forced = run_cli(&[
        "gfx",
        "replace",
        p(&rom_path),
        "--offset",
        "0x400",
        "--image",
        p(&ppm_path),
        "--palette-offset",
        "0x200",
        "--capacity",
        "32",
        "-o",
        p(&gfx_out),
        "--force",
        "--json",
    ]);
    assert_eq!(
        forced.status.code(),
        Some(0),
        "gfx replace --force failed: {}",
        String::from_utf8_lossy(&forced.stderr)
    );

    // --- gfx replace-map ---
    let map_out = dir.path().join("map_out.gba");
    fs::write(&map_out, b"SENTINEL").unwrap();
    let refused = run_cli(&[
        "gfx",
        "replace-map",
        p(&rom_path),
        "--offset",
        "0x600",
        "--map",
        p(&scr_path),
        "-o",
        p(&map_out),
        "--json",
    ]);
    assert_overwrite_refused_json(&refused, "gfx replace-map");

    let forced = run_cli(&[
        "gfx",
        "replace-map",
        p(&rom_path),
        "--offset",
        "0x600",
        "--map",
        p(&scr_path),
        "--capacity",
        "32",
        "-o",
        p(&map_out),
        "--force",
        "--json",
    ]);
    assert_eq!(
        forced.status.code(),
        Some(0),
        "gfx replace-map --force failed: {}",
        String::from_utf8_lossy(&forced.stderr)
    );

    // --- gfx rip (non-empty dir refusal vs --force) ---
    let rip_dir = dir.path().join("rip_out");
    fs::create_dir_all(&rip_dir).unwrap();
    fs::write(rip_dir.join("existing.txt"), b"keep").unwrap();
    let refused = run_cli(&["gfx", "rip", p(&rom_path), "-o", p(&rip_dir), "--json"]);
    assert_overwrite_refused_json(&refused, "gfx rip");

    let forced = run_cli(&[
        "gfx",
        "rip",
        p(&rom_path),
        "-o",
        p(&rip_dir),
        "--force",
        "--json",
    ]);
    assert_eq!(
        forced.status.code(),
        Some(0),
        "gfx rip --force failed: {}",
        String::from_utf8_lossy(&forced.stderr)
    );

    // --- audio replace ---
    let audio_out = dir.path().join("audio_out.gba");
    fs::write(&audio_out, b"SENTINEL").unwrap();
    let refused = run_cli(&[
        "audio",
        "replace",
        p(&rom_path),
        "--offset",
        "0x1000",
        "--wav",
        p(&wav_path),
        "--raw-capacity",
        "16",
        "-o",
        p(&audio_out),
        "--json",
    ]);
    assert_overwrite_refused_json(&refused, "audio replace");

    let forced = run_cli(&[
        "audio",
        "replace",
        p(&rom_path),
        "--offset",
        "0x1000",
        "--wav",
        p(&wav_path),
        "--raw-capacity",
        "16",
        "-o",
        p(&audio_out),
        "--force",
        "--json",
    ]);
    assert_eq!(
        forced.status.code(),
        Some(0),
        "audio replace --force failed: {}",
        String::from_utf8_lossy(&forced.stderr)
    );

    // --- text replace ---
    let text_out = dir.path().join("text_out.gba");
    fs::write(&text_out, b"SENTINEL").unwrap();
    let refused = run_cli(&[
        "text",
        "replace",
        p(&rom_path),
        "--offset",
        "0x800",
        "--text",
        "WORLD",
        "--table",
        "ascii",
        "-o",
        p(&text_out),
        "--json",
    ]);
    assert_overwrite_refused_json(&refused, "text replace");
    assert_eq!(fs::read(&text_out).unwrap(), b"SENTINEL");

    let forced = run_cli(&[
        "text",
        "replace",
        p(&rom_path),
        "--offset",
        "0x800",
        "--text",
        "WORLD",
        "--table",
        "ascii",
        "-o",
        p(&text_out),
        "--force",
        "--json",
    ]);
    assert_eq!(
        forced.status.code(),
        Some(0),
        "text replace --force failed: {}",
        String::from_utf8_lossy(&forced.stderr)
    );
    assert_eq!(&fs::read(&text_out).unwrap()[0x800..0x806], b"WORLD\0");

    // --- text font-replace & font-widths ---
    let font_out = dir.path().join("font_out.gba");
    fs::write(&font_out, b"SENTINEL").unwrap();
    let refused = run_cli(&[
        "text",
        "font-replace",
        p(&rom_path),
        "--offset",
        "0x1200",
        "--image",
        p(&ppm_path),
        "--count",
        "1",
        "--width",
        "8",
        "--height",
        "8",
        "--bpp",
        "1",
        "--cols",
        "1",
        "-o",
        p(&font_out),
        "--json",
    ]);
    assert_overwrite_refused_json(&refused, "text font-replace");

    let forced = run_cli(&[
        "text",
        "font-replace",
        p(&rom_path),
        "--offset",
        "0x1200",
        "--image",
        p(&ppm_path),
        "--count",
        "1",
        "--width",
        "8",
        "--height",
        "8",
        "--bpp",
        "1",
        "--cols",
        "1",
        "-o",
        p(&font_out),
        "--force",
        "--json",
    ]);
    assert_eq!(
        forced.status.code(),
        Some(0),
        "text font-replace --force failed: {}",
        String::from_utf8_lossy(&forced.stderr)
    );

    let widths_out = dir.path().join("widths_out.gba");
    fs::write(&widths_out, b"SENTINEL").unwrap();
    let refused = run_cli(&[
        "text",
        "font-widths",
        p(&rom_path),
        "--offset",
        "0x1400",
        "--count",
        "1",
        "--from-image",
        p(&ppm_path),
        "--width",
        "8",
        "--height",
        "8",
        "--cols",
        "1",
        "-o",
        p(&widths_out),
        "--json",
    ]);
    assert_overwrite_refused_json(&refused, "text font-widths");

    let forced = run_cli(&[
        "text",
        "font-widths",
        p(&rom_path),
        "--offset",
        "0x1400",
        "--count",
        "1",
        "--from-image",
        p(&ppm_path),
        "--width",
        "8",
        "--height",
        "8",
        "--cols",
        "1",
        "-o",
        p(&widths_out),
        "--force",
        "--json",
    ]);
    assert_eq!(
        forced.status.code(),
        Some(0),
        "text font-widths --force failed: {}",
        String::from_utf8_lossy(&forced.stderr)
    );
}

#[test]
fn broken_pipe_exits_cleanly_without_panic() {
    let mut child = Command::new(gbakit_bin())
        .args(["capabilities", "--json"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn gbakit capabilities --json");

    let mut stdout = child.stdout.take().expect("piped stdout");
    let mut buf = [0u8; 16];
    let n = stdout.read(&mut buf).expect("read first bytes");
    assert!(n > 0, "expected initial stdout bytes");
    // Close the read end immediately to trigger BrokenPipe in the child.
    drop(stdout);

    let status = child.wait().expect("wait for child");
    let mut stderr = String::new();
    child
        .stderr
        .take()
        .expect("piped stderr")
        .read_to_string(&mut stderr)
        .expect("read stderr");

    assert_eq!(
        status.code(),
        Some(0),
        "expected clean exit 0 on BrokenPipe, got {:?}, stderr: {stderr}",
        status.code()
    );
    assert!(
        stderr.is_empty(),
        "expected empty stderr on BrokenPipe (no panic backtrace), got: {stderr}"
    );
}
