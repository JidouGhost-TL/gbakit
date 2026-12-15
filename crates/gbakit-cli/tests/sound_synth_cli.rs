#![forbid(unsafe_code)]

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::Value as JsonValue;

static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let id = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let path = std::env::temp_dir().join(format!("gbakit_sound_cli_{tag}_{pid}_{id}"));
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

/// Build a valid synthetic GBA ROM containing:
/// - DirectSound WaveData at 0x1000 (32-sample square wave, looped)
/// - Voicegroup at 0x2000 pointing to WaveData at 0x0800_1000
/// - Two M4A songs at 0x3000 (2 channels) and 0x3020 (1 channel)
/// - Song table at 0x5000 + Thumb `m4aSongNumStart` signature at 0x800
fn synthetic_m4a_rom() -> Vec<u8> {
    let mut rom = vec![0u8; 0x10000];
    // GBA entry point + fixed value + valid header complement
    rom[0..4].copy_from_slice(&[0x00, 0x00, 0x00, 0xEA]);
    rom[0xA0..0xAC].copy_from_slice(b"SOUNDTEST   ");
    rom[0xAC..0xB0].copy_from_slice(b"BSND");
    rom[0xB0..0xB2].copy_from_slice(b"01");
    rom[0xB2] = 0x96;
    let mut chk: u8 = 0;
    for &b in &rom[0xA0..0xBD] {
        chk = chk.wrapping_sub(b);
    }
    rom[0xBD] = chk.wrapping_sub(0x19);

    // DirectSound WaveData at 0x1000
    let wav_off = 0x1000;
    rom[wav_off..wav_off + 16].copy_from_slice(&[
        0x00, 0x00, // type 0
        0x00, 0x40, // looped
        0x00, 0x40, 0x00, 0x00, // freq (16384 Hz)
        0x00, 0x00, 0x00, 0x00, // loop_start
        0x20, 0x00, 0x00, 0x00, // size 32
    ]);
    for b in 0..32usize {
        rom[wav_off + 16 + b] = if b < 16 { 64 } else { (-64i8) as u8 };
    }

    // Voicegroup at 0x2000 (1 DirectSound voice pointing to 0x0800_1000)
    let vg_off = 0x2000;
    rom[vg_off] = 0x00; // DirectSound
    rom[vg_off + 1] = 60;
    rom[vg_off + 4..vg_off + 8].copy_from_slice(&0x0800_1000u32.to_le_bytes());
    rom[vg_off + 8..vg_off + 12].copy_from_slice(&[255, 0, 255, 0]);

    // Track 0 for Song 0 at 0x4000 (Tempo 120, NoteOn key 60 vel 100 dur 24, Fine)
    rom[0x4000..0x4006].copy_from_slice(&[0xBB, 60, 0xE7, 60, 100, 0xB1]);
    // Track 1 for Song 0 at 0x4020 (Tempo 120, NoteOn key 67 vel 90 dur 24, Fine)
    rom[0x4020..0x4026].copy_from_slice(&[0xBB, 60, 0xE7, 67, 90, 0xB1]);
    // Track 0 for Song 1 at 0x4040 (Tempo 120, NoteOn key 64 vel 100 dur 24, Fine)
    rom[0x4040..0x4046].copy_from_slice(&[0xBB, 60, 0xE7, 64, 100, 0xB1]);

    // Song 0 header at 0x3000 (2 channels)
    rom[0x3000..0x3008].copy_from_slice(&[
        2, 0, 10, 0, // 2 tracks
        0x00, 0x20, 0x00, 0x08, // vg_ptr = 0x0800_2000
    ]);
    rom[0x3008..0x300C].copy_from_slice(&0x0800_4000u32.to_le_bytes());
    rom[0x300C..0x3010].copy_from_slice(&0x0800_4020u32.to_le_bytes());

    // Song 1 header at 0x3020 (1 channel)
    rom[0x3020..0x3028].copy_from_slice(&[
        1, 0, 10, 0, // 1 track
        0x00, 0x20, 0x00, 0x08, // vg_ptr = 0x0800_2000
    ]);
    rom[0x3028..0x302C].copy_from_slice(&0x0800_4040u32.to_le_bytes());

    // Song table at 0x5000 (2 entries)
    let song_table_off = 0x5000;
    let song_table_ptr: u32 = 0x0800_5000;
    let headers: [u32; 2] = [0x0800_3000, 0x0800_3020];
    for (s, &hdr_ptr) in headers.iter().enumerate() {
        let entry_off = song_table_off + s * 8;
        rom[entry_off..entry_off + 4].copy_from_slice(&hdr_ptr.to_le_bytes());
        rom[entry_off + 4..entry_off + 6].copy_from_slice(&(s as u16).to_le_bytes());
        rom[entry_off + 6..entry_off + 8].copy_from_slice(&(s as u16).to_le_bytes());
    }

    // Embed Thumb m4aSongNumStart signature at 0x800
    let sig_off = 0x800;
    rom[sig_off..sig_off + 12].copy_from_slice(&[
        0x00, 0x04, // LSL r0, r0, #16
        0x07, 0x4a, // LDR r2, [pc, #28]
        0x08, 0x49, // LDR r1, [pc, #32]
        0x40, 0x0b, // LSR r0, r0, #13
        0x40, 0x18, // ADD r0, r0, r1
        0x83, 0x88, // LDRH r3, [r0, #4]
    ]);
    rom[0x828..0x82C].copy_from_slice(&song_table_ptr.to_le_bytes());

    rom
}

fn count_nonzero_pcm16_samples(wav: &[u8]) -> usize {
    assert!(wav.len() >= 44, "WAV too short");
    assert_eq!(&wav[0..4], b"RIFF");
    assert_eq!(&wav[8..12], b"WAVE");
    wav[44..]
        .as_chunks::<2>()
        .0
        .iter()
        .filter(|c| i16::from_le_bytes(**c) != 0)
        .count()
}

#[test]
fn cli_sound_list_json_and_human_table() {
    let dir = TempDir::new("list");
    let rom_path = dir.path.join("test_m4a.gba");
    fs::write(&rom_path, synthetic_m4a_rom()).unwrap();

    // JSON output
    let out = Command::new(gbakit_bin())
        .args(["sound", "list"])
        .arg(&rom_path)
        .arg("--json")
        .output()
        .expect("run gbakit sound list --json");
    assert!(
        out.status.success(),
        "sound list --json failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json: JsonValue =
        serde_json::from_slice(&out.stdout).expect("sound list --json must emit valid JSON");
    assert_eq!(json["track_count"], 2);
    let engines = json["engines"].as_array().expect("engines array");
    assert!(engines.iter().any(|e| e["engine"] == "m4a"));
    let tracks = json["tracks"].as_array().expect("tracks array");
    assert_eq!(tracks.len(), 2);
    assert_eq!(tracks[0]["index"], 0);
    assert_eq!(tracks[0]["engine"], "m4a");
    assert_eq!(tracks[0]["channels"], 2);
    assert_eq!(tracks[0]["offset"], 0x3000);
    assert_eq!(tracks[1]["index"], 1);
    assert_eq!(tracks[1]["channels"], 1);
    assert_eq!(tracks[1]["offset"], 0x3020);

    // Human-readable table output
    let out_human = Command::new(gbakit_bin())
        .args(["sound", "list"])
        .arg(&rom_path)
        .output()
        .expect("run gbakit sound list");
    assert!(out_human.status.success());
    let stdout = String::from_utf8_lossy(&out_human.stdout);
    assert!(stdout.contains("Nintendo M4A / Sappy"), "stdout: {stdout}");
    assert!(stdout.contains("IDX"), "stdout: {stdout}");
    assert!(stdout.contains("0x003000"), "stdout: {stdout}");
    assert!(stdout.contains("0x003020"), "stdout: {stdout}");
}

#[test]
fn cli_sound_render_mute_channels_and_force_guard() {
    let dir = TempDir::new("render");
    let rom_path = dir.path.join("test_m4a.gba");
    fs::write(&rom_path, synthetic_m4a_rom()).unwrap();
    let wav_path = dir.path.join("nested").join("song0.wav");

    // Render unmuted track 0 with custom sample-rate, seconds, fade-seconds, and --json
    let out = Command::new(gbakit_bin())
        .args(["sound", "render"])
        .arg(&rom_path)
        .args([
            "--track",
            "0",
            "--seconds",
            "1.5",
            "--fade-seconds",
            "0.25",
            "--sample-rate",
            "22050",
            "--json",
            "-o",
        ])
        .arg(&wav_path)
        .output()
        .expect("run gbakit sound render");
    assert!(
        out.status.success(),
        "sound render failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let summary: JsonValue = serde_json::from_slice(&out.stdout).expect("valid render JSON");
    assert_eq!(summary["engine"], "m4a");
    assert_eq!(summary["track"], 0);
    assert_eq!(summary["sample_rate"], 22050);
    assert_eq!(summary["output"], wav_path.display().to_string());
    assert!(summary["bytes"].as_u64().unwrap() > 44);
    assert!((summary["seconds"].as_f64().unwrap() - 1.5).abs() < 0.01);

    let wav_bytes = fs::read(&wav_path).unwrap();
    assert_eq!(wav_bytes.len() as u64, summary["bytes"].as_u64().unwrap());
    let wav_sample_rate = u32::from_le_bytes(wav_bytes[24..28].try_into().unwrap());
    assert_eq!(wav_sample_rate, 22050);
    assert!(
        count_nonzero_pcm16_samples(&wav_bytes) > 0,
        "unmuted render must contain non-silent audio"
    );

    // Refuses to overwrite existing file without --force (exit code 2)
    let out_overwrite = Command::new(gbakit_bin())
        .args(["sound", "render"])
        .arg(&rom_path)
        .args(["--track", "0", "--seconds", "1.0", "--json", "-o"])
        .arg(&wav_path)
        .output()
        .expect("run overwrite guard check");
    assert_eq!(
        out_overwrite.status.code(),
        Some(2),
        "overwrite without --force must exit 2, stderr: {}",
        String::from_utf8_lossy(&out_overwrite.stderr)
    );
    let err_json: JsonValue =
        serde_json::from_slice(&out_overwrite.stderr).expect("structured JSON error on stderr");
    assert_eq!(err_json["ok"], false);
    assert_eq!(err_json["error"]["exit_code"], 2);

    // Succeeds with --force and --mute-mask 0x3 (both channels muted -> silence)
    let out_muted = Command::new(gbakit_bin())
        .args(["sound", "render"])
        .arg(&rom_path)
        .args([
            "--track",
            "0",
            "--seconds",
            "1.0",
            "--mute-mask",
            "0x3",
            "--force",
            "-o",
        ])
        .arg(&wav_path)
        .output()
        .expect("run muted render with --force");
    assert!(
        out_muted.status.success(),
        "render with --force failed: {}",
        String::from_utf8_lossy(&out_muted.stderr)
    );
    let muted_bytes = fs::read(&wav_path).unwrap();
    assert_eq!(
        count_nonzero_pcm16_samples(&muted_bytes),
        0,
        "muting all channels via --mute-mask 0x3 must produce silence"
    );

    // Solo channel 1 via --channels 1 -> non-silent
    let out_ch = Command::new(gbakit_bin())
        .args(["sound", "render"])
        .arg(&rom_path)
        .args([
            "--track",
            "0",
            "--seconds",
            "1.0",
            "--channels",
            "1",
            "--force",
            "-o",
        ])
        .arg(&wav_path)
        .output()
        .expect("run --channels 1 render");
    assert!(out_ch.status.success());
    assert!(
        count_nonzero_pcm16_samples(&fs::read(&wav_path).unwrap()) > 0,
        "soloing channel 1 must produce non-silent audio"
    );

    // Solo channel 5 (not present on 2-channel track 0) -> silence
    let out_ch_silent = Command::new(gbakit_bin())
        .args(["sound", "render"])
        .arg(&rom_path)
        .args([
            "--track",
            "0",
            "--seconds",
            "1.0",
            "--channels",
            "5",
            "--force",
            "-o",
        ])
        .arg(&wav_path)
        .output()
        .expect("run --channels 5 render");
    assert!(out_ch_silent.status.success());
    assert_eq!(
        count_nonzero_pcm16_samples(&fs::read(&wav_path).unwrap()),
        0,
        "soloing absent channel must produce silence"
    );

    // Rejects specifying both --channels and --mute-mask (exit 2)
    let out_both = Command::new(gbakit_bin())
        .args(["sound", "render"])
        .arg(&rom_path)
        .args([
            "--track",
            "0",
            "--channels",
            "0,1",
            "--mute-mask",
            "0",
            "--force",
            "-o",
        ])
        .arg(&wav_path)
        .output()
        .expect("run conflicting flags");
    assert_eq!(out_both.status.code(), Some(2));
}

#[test]
fn cli_sound_render_all_with_limit_and_force_guard() {
    let dir = TempDir::new("render_all");
    let rom_path = dir.path.join("test_m4a.gba");
    fs::write(&rom_path, synthetic_m4a_rom()).unwrap();
    let out_dir = dir.path.join("tracks_out");

    // Render with --limit 1
    let out_lim = Command::new(gbakit_bin())
        .args(["sound", "render-all"])
        .arg(&rom_path)
        .args(["-o"])
        .arg(&out_dir)
        .args(["--seconds", "1.0", "--fade-seconds", "0.1", "--limit", "1", "--json"])
        .output()
        .expect("run render-all --limit 1");
    assert!(
        out_lim.status.success(),
        "render-all failed: {}",
        String::from_utf8_lossy(&out_lim.stderr)
    );
    let json_lim: JsonValue = serde_json::from_slice(&out_lim.stdout).expect("valid JSON");
    assert_eq!(json_lim["rendered_count"], 1);
    assert!(out_dir.join("track_000.wav").exists());
    assert!(!out_dir.join("track_001.wav").exists());

    // Running render-all again without --force refuses to overwrite track_000.wav (exit 2)
    let out_no_force = Command::new(gbakit_bin())
        .args(["sound", "render-all"])
        .arg(&rom_path)
        .args(["-o"])
        .arg(&out_dir)
        .args(["--seconds", "1.0"])
        .output()
        .expect("run render-all without --force");
    assert_eq!(out_no_force.status.code(), Some(2));

    // Running render-all with --force renders all 2 tracks
    let out_all = Command::new(gbakit_bin())
        .args(["sound", "render-all"])
        .arg(&rom_path)
        .args(["-o"])
        .arg(&out_dir)
        .args(["--seconds", "1.0", "--force", "--json"])
        .output()
        .expect("run render-all --force");
    assert!(
        out_all.status.success(),
        "render-all --force failed: {}",
        String::from_utf8_lossy(&out_all.stderr)
    );
    let json_all: JsonValue = serde_json::from_slice(&out_all.stdout).expect("valid JSON");
    assert_eq!(json_all["rendered_count"], 2);
    assert_eq!(json_all["tracks"].as_array().unwrap().len(), 2);
    assert!(out_dir.join("track_000.wav").exists());
    assert!(out_dir.join("track_001.wav").exists());
    assert!(count_nonzero_pcm16_samples(&fs::read(out_dir.join("track_000.wav")).unwrap()) > 0);
    assert!(count_nonzero_pcm16_samples(&fs::read(out_dir.join("track_001.wav")).unwrap()) > 0);
}

#[test]
fn cli_sound_legacy_wav_and_m4a_backward_compat() {
    let dir = TempDir::new("legacy");
    let rom_path = dir.path.join("test_m4a.gba");
    fs::write(&rom_path, synthetic_m4a_rom()).unwrap();
    let wav_path = dir.path.join("legacy_sample.wav");

    // Legacy `gbakit sound wav <rom> --offset 0x1000 -o <out.wav>`
    let out_wav = Command::new(gbakit_bin())
        .args(["sound", "wav"])
        .arg(&rom_path)
        .args(["--offset", "0x1000", "-o"])
        .arg(&wav_path)
        .output()
        .expect("run legacy sound wav");
    assert!(
        out_wav.status.success(),
        "legacy sound wav failed: {}",
        String::from_utf8_lossy(&out_wav.stderr)
    );
    let wav_json: JsonValue =
        serde_json::from_slice(&out_wav.stdout).expect("legacy sound wav emits JSON");
    assert_eq!(wav_json["offset"], "0x1000");
    assert_eq!(wav_json["samples"], 32);
    assert_eq!(wav_json["looped"], true);
    let raw_wav = fs::read(&wav_path).unwrap();
    assert_eq!(&raw_wav[0..4], b"RIFF");
    assert_eq!(&raw_wav[8..12], b"WAVE");

    // Legacy `gbakit sound m4a <rom> --song-header 0x3000`
    let out_m4a = Command::new(gbakit_bin())
        .args(["sound", "m4a"])
        .arg(&rom_path)
        .args(["--song-header", "0x3000"])
        .output()
        .expect("run legacy sound m4a");
    assert!(
        out_m4a.status.success(),
        "legacy sound m4a failed: {}",
        String::from_utf8_lossy(&out_m4a.stderr)
    );
    let m4a_json: JsonValue =
        serde_json::from_slice(&out_m4a.stdout).expect("legacy sound m4a emits JSON");
    assert_eq!(m4a_json["offset"], "0x3000");
    assert_eq!(m4a_json["track_count"], 2);
    assert_eq!(m4a_json["voicegroup_ptr"], "0x08002000");
}
