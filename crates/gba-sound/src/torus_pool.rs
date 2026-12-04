//! Torus Games GBA Stereo DirectSound (`MUSC`) audio engine detection,
//! sample/song pool scanning, WAV16 export, and SoundFont 2.04 compilation.
//!
//! Thin adapter delegating detection and ROM parsing to [`torus_gba_audio`].

#![deny(unsafe_code)]

use std::collections::HashSet;

use formatkit_core::{Error, Result};
use serde::{Deserialize, Serialize};

use crate::encode_wav_i16_mono;
use crate::sf2::{
    compile_custom_samples_soundfont, extract_rom_title, RawSoundFontSample, SoundFontExport,
};

/// Engine revision of the Torus Games GBA Stereo DirectSound driver.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TorusGbaRevision {
    /// Early 4-channel fixed engine (`SOUNDCNT_H = 0xBB0E`, 6-byte song headers, 32-bit sample offsets).
    Rev0,
    /// Variable-channel engine (`SOUNDCNT_H = 0x880E`, 8-byte song headers, 24-bit offset + loop count).
    Rev1,
    /// Variable-channel dual-rate engine (`Rev1` container + 8-byte dual-rate timer table).
    Rev2,
}

impl From<torus_gba_audio::Revision> for TorusGbaRevision {
    fn from(r: torus_gba_audio::Revision) -> Self {
        match r {
            torus_gba_audio::Revision::Rev0 => Self::Rev0,
            torus_gba_audio::Revision::Rev1 => Self::Rev1,
            torus_gba_audio::Revision::Rev2 => Self::Rev2,
        }
    }
}

/// Distinguishes music instrument samples from sound effect (SFX) samples.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TorusSampleKind {
    /// Sample from the `MUSC` music sample table.
    Music,
    /// Sample from the `MUSC` SFX sample table.
    Sfx,
}

/// Metadata for a tracker song in a Torus Games `MUSC` soundbank.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TorusSongEntry {
    /// Zero-based song index in the `MUSC` song table.
    pub index: usize,
    /// Absolute ROM byte offset of the song header.
    pub rom_offset: usize,
    /// Number of entries in the song order table.
    pub num_orders: u8,
    /// Number of distinct patterns stored in the song.
    pub num_patterns: u8,
    /// Number of music channels mixed per row (`4` for `Rev0`, `1..=16` for `Rev1`/`Rev2`).
    pub num_channels: u8,
}

/// Extracted Torus Games signed 8-bit PCM sample entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TorusSampleEntry {
    /// Sequential sample index within the scan output.
    pub index: usize,
    /// Absolute ROM file offset where the signed 8-bit PCM payload begins.
    pub rom_offset: usize,
    /// Payload length in bytes.
    pub size: usize,
    /// Native playback sample rate in Hz.
    pub sample_rate: u32,
    /// MIDI root key (`60` = Middle C / C-2).
    pub root_key: u8,
    /// Optional loop range `(loop_start, loop_end)` in samples.
    pub loop_range: Option<(u32, u32)>,
    /// Whether this sample came from the music or SFX sample table.
    pub kind: TorusSampleKind,
    /// Extracted signed 8-bit linear mono PCM samples.
    pub pcm_data: Vec<i8>,
}

/// Complete scan summary for a Torus Games Stereo DirectSound (`MUSC`) ROM.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TorusScanSummary {
    /// Detected engine revision.
    pub revision: TorusGbaRevision,
    /// Absolute ROM byte offset of the `MUSC` container header.
    pub musc_offset: usize,
    /// Number of discovered tracker songs.
    pub song_count: usize,
    /// Number of music samples declared in the `MUSC` container.
    pub music_sample_count: usize,
    /// Number of SFX samples declared in the `MUSC` container.
    pub sfx_sample_count: usize,
    /// Parsed song metadata entries.
    pub songs: Vec<TorusSongEntry>,
    /// Extracted unique non-empty signed 8-bit PCM samples.
    pub samples: Vec<TorusSampleEntry>,
}

/// Detect whether `rom` contains the Torus Games GBA Stereo DirectSound (`MUSC`) engine.
#[must_use]
pub fn detect_torus_engine(rom: &[u8]) -> Option<TorusGbaRevision> {
    torus_gba_audio::detect_details(rom).map(|det| det.revision.into())
}

/// Scan a Torus Games Stereo DirectSound ROM for songs, music samples, and SFX samples.
pub fn scan_torus_engine(rom: &[u8]) -> Option<TorusScanSummary> {
    let audio = torus_gba_audio::parse(rom).ok()?;
    let det = audio.detection();
    let revision: TorusGbaRevision = det.revision.into();

    let songs: Vec<TorusSongEntry> = audio
        .songs()
        .map(|s| TorusSongEntry {
            index: s.index,
            rom_offset: s.rom_offset,
            num_orders: s.num_orders,
            num_patterns: s.num_patterns,
            num_channels: s.num_channels,
        })
        .collect();

    let mut samples = Vec::new();
    let mut seen_offsets = HashSet::new();
    let mut total_pcm_bytes = 0usize;
    for s in audio.music_samples().chain(audio.sfx_samples()) {
        if s.pcm.is_empty() {
            continue;
        }
        let rom_offset = s.header.pcm_offset;
        if !seen_offsets.insert((rom_offset, s.pcm.len())) {
            continue;
        }
        if total_pcm_bytes.saturating_add(s.pcm.len()) > torus_gba_audio::MAX_TOTAL_PCM_BYTES {
            break;
        }
        total_pcm_bytes += s.pcm.len();
        let (kind, sample_rate) = match s.header.kind {
            torus_gba_audio::SampleKind::Music => (
                TorusSampleKind::Music,
                torus_gba_audio::NATIVE_MUSIC_RATE_HZ,
            ),
            torus_gba_audio::SampleKind::Sfx => {
                (TorusSampleKind::Sfx, torus_gba_audio::NATIVE_SFX_RATE_HZ)
            }
        };
        let loop_end = s.header.loop_end();
        let loop_range = if s.header.is_looped()
            && s.header.loop_start < loop_end
            && (loop_end as usize) <= s.pcm.len()
        {
            Some((s.header.loop_start, loop_end))
        } else {
            None
        };
        let index = samples.len();
        samples.push(TorusSampleEntry {
            index,
            rom_offset,
            size: s.pcm.len(),
            sample_rate,
            root_key: torus_gba_audio::ROOT_KEY,
            loop_range,
            kind,
            pcm_data: s.pcm.iter().map(|&b| b as i8).collect(),
        });
    }

    Some(TorusScanSummary {
        revision,
        musc_offset: det.musc_offset,
        song_count: audio.song_count(),
        music_sample_count: audio.music_sample_count(),
        sfx_sample_count: audio.sfx_sample_count(),
        songs,
        samples,
    })
}

/// Scan a GBA ROM for Torus Games signed 8-bit PCM samples.
pub fn scan_torus_soundpool(rom: &[u8]) -> Vec<TorusSampleEntry> {
    scan_torus_engine(rom)
        .map(|s| s.samples)
        .unwrap_or_default()
}

/// Extract all Torus Games samples as 16-bit mono RIFF WAV files.
pub fn export_torus_samples_wav16(rom: &[u8]) -> Result<Vec<(usize, String, Vec<u8>)>> {
    let samples = scan_torus_soundpool(rom);
    if samples.is_empty() {
        return Err(Error::InvalidField {
            what: "no_torus_samples_found",
            value: 0,
        });
    }

    let mut out = Vec::with_capacity(samples.len());
    for s in &samples {
        let wav = encode_wav_i16_mono(s.sample_rate, &s.pcm_data)?;
        let tag = match s.kind {
            TorusSampleKind::Music => "mus",
            TorusSampleKind::Sfx => "sfx",
        };
        let name = format!("torus_{tag}_{:03}_{:06X}.wav", s.index, s.rom_offset);
        out.push((s.index, name, wav));
    }
    Ok(out)
}

/// Compile all extracted Torus Games samples into a SoundFont 2.04 (`.sf2`).
pub fn compile_torus_soundfont(
    rom: &[u8],
    title_override: Option<&str>,
) -> Result<SoundFontExport> {
    let samples = scan_torus_soundpool(rom);
    if samples.is_empty() {
        return Err(Error::InvalidField {
            what: "no_torus_samples_found",
            value: 0,
        });
    }

    let bank_title = title_override
        .map(str::to_string)
        .unwrap_or_else(|| {
            let t = extract_rom_title(rom);
            format!("{t} (Torus Stereo)")
        });

    let raw_samples: Vec<RawSoundFontSample> = samples
        .iter()
        .map(|s| {
            let pcm16: Vec<i16> = s.pcm_data.iter().map(|&b| (b as i16) << 8).collect();
            let prefix = match s.kind {
                TorusSampleKind::Music => "TOR_M",
                TorusSampleKind::Sfx => "TOR_S",
            };
            RawSoundFontSample {
                name: format!("{prefix}{:03}", s.index),
                sample_rate: s.sample_rate,
                root_key: s.root_key,
                loop_range: s.loop_range,
                pcm16,
            }
        })
        .collect();

    compile_custom_samples_soundfont(
        &bank_title,
        "Torus Games GBA Stereo DirectSound",
        &raw_samples,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sf2::validate_soundfont;
    use crate::{detect_sound_engine, detect_sound_engines, DetectedSoundEngine};

    fn build_synthetic_rev2_rom() -> Vec<u8> {
        let mut rom = vec![0u8; 0x4000];
        rom[0xA0..0xAC].copy_from_slice(b"TORUSTEST\0\0\0");

        // Place Rev2 dual-rate timer table before MUSC
        rom[0x0400..0x0408].copy_from_slice(&torus_gba_audio::TIMER_TABLE_BYTES);

        // Place MUSC container at 0x1000
        let musc = 0x1000usize;
        rom[musc..musc + 4].copy_from_slice(&torus_gba_audio::MUSC_MAGIC);

        // 3 distinct 64-byte signed PCM samples right after the 16-byte MUSC header
        let pcm_base = musc + 16;
        for i in 0..3usize {
            let p_off = pcm_base + i * 64;
            for j in 0..64 {
                rom[p_off + j] = ((((j + i * 3) as i32 % 16) - 8) * 8) as i8 as u8;
            }
        }

        // Music sample table: 2 samples
        let mus_tbl = musc + 0x200;
        rom[mus_tbl..mus_tbl + 4].copy_from_slice(&2u32.to_le_bytes());
        for i in 0..2usize {
            let d = mus_tbl + 4 + i * 12;
            let p_off = pcm_base + i * 64;
            let rel = (p_off as i32) - (d as i32);
            let packed = rel << 8; // infinite loop count = 0
            rom[d..d + 4].copy_from_slice(&packed.to_le_bytes());
            rom[d + 4..d + 6].copy_from_slice(&32u16.to_le_bytes()); // 64 bytes
            rom[d + 6] = 0; // finetune
            rom[d + 7] = 64; // volume
            rom[d + 8..d + 10].copy_from_slice(&4u16.to_le_bytes()); // loop_start = 8
            rom[d + 10..d + 12].copy_from_slice(&28u16.to_le_bytes()); // loop_len = 56
        }

        // SFX sample table: 1 sample
        let sfx_tbl = musc + 0x300;
        rom[sfx_tbl..sfx_tbl + 4].copy_from_slice(&1u32.to_le_bytes());
        {
            let d = sfx_tbl + 4;
            let p_off = pcm_base + 2 * 64;
            let rel = (p_off as i32) - (d as i32);
            let packed = (rel << 8) | 1; // play once
            rom[d..d + 4].copy_from_slice(&packed.to_le_bytes());
            rom[d + 4..d + 6].copy_from_slice(&32u16.to_le_bytes()); // 64 bytes
            rom[d + 6] = 0;
            rom[d + 7] = 64;
            rom[d + 8..d + 10].copy_from_slice(&0u16.to_le_bytes());
            rom[d + 10..d + 12].copy_from_slice(&0u16.to_le_bytes());
        }

        // Song table: 1 song (4ch, 1 order, 1 pattern)
        let song_tbl = musc + 0x400;
        rom[song_tbl..song_tbl + 4].copy_from_slice(&1u32.to_le_bytes());
        rom[song_tbl + 4..song_tbl + 8].copy_from_slice(&8u32.to_le_bytes());

        let song0 = song_tbl + 8;
        rom[song0 + 4] = 1; // num_orders
        rom[song0 + 5] = 1; // num_patterns
        rom[song0 + 6] = 4; // num_channels
        rom[song0 + 7] = 0;
        rom[song0 + 8..song0 + 10].copy_from_slice(&10u16.to_le_bytes());

        // MUSC header table offsets
        rom[musc + 4..musc + 8].copy_from_slice(&((song_tbl - musc) as u32).to_le_bytes());
        rom[musc + 8..musc + 12].copy_from_slice(&((mus_tbl - musc) as u32).to_le_bytes());
        rom[musc + 12..musc + 16].copy_from_slice(&((sfx_tbl - musc) as u32).to_le_bytes());

        rom
    }

    #[test]
    fn detects_and_exports_torus_wav_and_sf2() {
        let rom = build_synthetic_rev2_rom();
        assert_eq!(detect_torus_engine(&rom), Some(TorusGbaRevision::Rev2));
        assert_eq!(
            detect_sound_engine(&rom),
            DetectedSoundEngine::TorusGba(TorusGbaRevision::Rev2)
        );
        assert!(detect_sound_engines(&rom)
            .contains(&DetectedSoundEngine::TorusGba(TorusGbaRevision::Rev2)));

        let summary = scan_torus_engine(&rom).expect("valid summary");
        assert_eq!(summary.revision, TorusGbaRevision::Rev2);
        assert_eq!(summary.song_count, 1);
        assert_eq!(summary.songs.len(), 1);
        assert_eq!(summary.songs[0].num_channels, 4);
        assert_eq!(summary.music_sample_count, 2);
        assert_eq!(summary.sfx_sample_count, 1);
        assert_eq!(summary.samples.len(), 3);

        let wavs = export_torus_samples_wav16(&rom).expect("wav");
        assert_eq!(wavs.len(), 3);
        assert_eq!(&wavs[0].2[0..4], b"RIFF");

        let sf2 = compile_torus_soundfont(&rom, Some("Synthetic Torus")).expect("sf2");
        let val = validate_soundfont(&sf2.sf2_bytes).expect("valid sf2");
        assert_eq!(val.sample_count, 3);
    }

    #[test]
    fn rejects_empty_rom() {
        assert_eq!(detect_torus_engine(&[]), None);
        assert!(scan_torus_soundpool(&[0u8; 512]).is_empty());
    }

    #[test]
    fn caps_cumulative_pcm_bytes_on_overlapping_descriptors() {
        // Build a compact (~224 KiB) Rev2 ROM with 1,024 music + 1,024 SFX descriptors
        // pointing at the same 128 KiB PCM buffer with distinct lengths (~130 KiB each),
        // which would otherwise amplify to ~268 MiB of allocated PCM.
        let mut rom = vec![0u8; 0x38000];
        rom[0xA0..0xAC].copy_from_slice(b"TORUSCAP\0\0\0\0");
        rom[0x0400..0x0408].copy_from_slice(&torus_gba_audio::TIMER_TABLE_BYTES);

        let musc = 0x1000usize;
        rom[musc..musc + 4].copy_from_slice(&torus_gba_audio::MUSC_MAGIC);

        let pcm_base = 0x2000usize;
        for (idx, byte) in rom[pcm_base..pcm_base + 0x20000].iter_mut().enumerate() {
            *byte = (idx & 0x7F) as u8;
        }

        let count = torus_gba_audio::MAX_SAMPLES; // 1024
        let mus_tbl = 0x22000usize;
        rom[mus_tbl..mus_tbl + 4].copy_from_slice(&(count as u32).to_le_bytes());
        for i in 0..count {
            let d = mus_tbl + 4 + i * 12;
            let rel = (pcm_base as i32) - (d as i32);
            let packed = (rel << 8) | 1;
            let len_halfwords = 65_535u16 - (i as u16);
            rom[d..d + 4].copy_from_slice(&packed.to_le_bytes());
            rom[d + 4..d + 6].copy_from_slice(&len_halfwords.to_le_bytes());
            rom[d + 7] = 64;
        }

        let sfx_tbl = 0x26000usize;
        rom[sfx_tbl..sfx_tbl + 4].copy_from_slice(&(count as u32).to_le_bytes());
        for i in 0..count {
            let d = sfx_tbl + 4 + i * 12;
            let rel = ((pcm_base + 2) as i32) - (d as i32);
            let packed = (rel << 8) | 1;
            let len_halfwords = 65_534u16 - (i as u16);
            rom[d..d + 4].copy_from_slice(&packed.to_le_bytes());
            rom[d + 4..d + 6].copy_from_slice(&len_halfwords.to_le_bytes());
            rom[d + 7] = 64;
        }

        let song_tbl = 0x2A000usize;
        rom[song_tbl..song_tbl + 4].copy_from_slice(&1u32.to_le_bytes());
        rom[song_tbl + 4..song_tbl + 8].copy_from_slice(&8u32.to_le_bytes());
        let song0 = song_tbl + 8;
        rom[song0 + 4] = 1;
        rom[song0 + 5] = 1;
        rom[song0 + 6] = 4;
        rom[song0 + 8..song0 + 10].copy_from_slice(&10u16.to_le_bytes());

        rom[musc + 4..musc + 8].copy_from_slice(&((song_tbl - musc) as u32).to_le_bytes());
        rom[musc + 8..musc + 12].copy_from_slice(&((mus_tbl - musc) as u32).to_le_bytes());
        rom[musc + 12..musc + 16].copy_from_slice(&((sfx_tbl - musc) as u32).to_le_bytes());

        let summary = scan_torus_engine(&rom).expect("valid capped summary");
        let total_pcm: usize = summary.samples.iter().map(|s| s.pcm_data.len()).sum();
        assert!(
            total_pcm <= torus_gba_audio::MAX_TOTAL_PCM_BYTES,
            "cumulative PCM bytes ({total_pcm}) exceeded cap ({})",
            torus_gba_audio::MAX_TOTAL_PCM_BYTES
        );
        assert!(
            summary.samples.len() < summary.music_sample_count + summary.sfx_sample_count,
            "expected cap to stop before collecting all {} declared samples (got {})",
            summary.music_sample_count + summary.sfx_sample_count,
            summary.samples.len()
        );
        assert!(!summary.samples.is_empty());
    }
}
