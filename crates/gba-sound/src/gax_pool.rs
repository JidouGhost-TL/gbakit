//! Shin'en GAX Sound Engine sample pool scanning, 8-bit signed PCM extraction,
//! and SoundFont 2.04 soundbank generation.

#![deny(unsafe_code)]

use std::collections::HashSet;
use formatkit_core::{Error, Result};
use gax::{GaxSample, GaxVersion};
use serde::{Deserialize, Serialize};

use crate::encode_wav_i16_mono;
use crate::sf2::{
    compile_custom_samples_soundfont, extract_rom_title,
    RawSoundFontSample, SoundFontExport,
};

/// GBA ROM Bus Window Base Address.
const ROM_BUS_START: u32 = 0x0800_0000;

/// Default sample playback rate in Hz for GAX samples when unspecified.
pub const GAX_DEFAULT_SAMPLE_RATE: u32 = 18_158;

/// Detect Shin'en GAX engine version from verified ARM7TDMI mixer binary signatures.
#[must_use]
pub fn detect_gax_arm_mixer_version(rom: &[u8]) -> Option<GaxVersion> {
    GaxVersion::detect_arm_mixer_version(rom)
}

/// Returns `true` if `rom` contains a verified Shin'en GAX ARM7TDMI software mixer kernel.
#[must_use]
pub fn has_gax_arm_mixer(rom: &[u8]) -> bool {
    GaxVersion::has_arm_mixer_signature(rom)
}

/// Extracted Shin'en GAX PCM sample entry from ROM.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GaxSampleEntry {
    /// Sample index within the detected table.
    pub index: usize,
    /// Absolute ROM file offset where the audio PCM data begins.
    pub rom_offset: usize,
    /// 32-bit GBA bus address of the audio PCM data.
    pub bus_address: u32,
    /// Sample length in bytes.
    pub size: usize,
    /// Playback sample rate in Hz.
    pub sample_rate: u32,
    /// Extracted 8-bit signed linear PCM samples.
    pub pcm_data: Vec<i8>,
}

/// Scan a GBA ROM for Shin'en GAX contiguous sample pointer tables.
///
/// In GAX soundbanks, samples are laid out sequentially in ROM and referenced
/// by a table of `(bus_pointer: u32, size_bytes: u32)` pairs.
pub fn scan_gax_soundpool(rom: &[u8]) -> Vec<GaxSampleEntry> {
    if rom.len() < 32 {
        return Vec::new();
    }

    let mut detected_samples = Vec::new();
    let mut seen_bus_addrs = HashSet::new();
    let detected_version =
        GaxVersion::detect_from_bytes(rom).or_else(|| detect_gax_arm_mixer_version(rom));
    let rom_bus_end = u32::try_from(rom.len())
        .ok()
        .and_then(|len| ROM_BUS_START.checked_add(len))
        .unwrap_or(0x0A00_0000)
        .min(0x0A00_0000);

    let mut emit_chain = |valid_chain: &[(u32, usize)]| {
        if valid_chain.len() < 4 {
            return;
        }
        // Use the detected GAX engine version when an engine header is present
        // (GAX 3.x uses unsigned 0x80-centered PCM; GAX 1.x/2.x use signed PCM).
        // Fall back to the waveform continuity MAD heuristic only when no engine header is found.
        let pool_version = detected_version.unwrap_or_else(|| {
            if detect_unsigned_pcm_pool(rom, valid_chain) {
                GaxVersion::V3
            } else {
                GaxVersion::V1
            }
        });

        for &(ptr, sz) in valid_chain {
            if seen_bus_addrs.insert(ptr) {
                let rom_offset = (ptr - ROM_BUS_START) as usize;
                if rom_offset
                    .checked_add(sz)
                    .is_some_and(|end| end <= rom.len())
                {
                    let idx = detected_samples.len();
                    let sample = GaxSample::from_rom_bytes(
                        idx as u32,
                        GAX_DEFAULT_SAMPLE_RATE,
                        pool_version,
                        &rom[rom_offset..rom_offset + sz],
                    );

                    detected_samples.push(GaxSampleEntry {
                        index: idx,
                        rom_offset,
                        bus_address: ptr,
                        size: sz,
                        sample_rate: sample.sample_rate,
                        pcm_data: sample.pcm_data,
                    });
                }
            }
        }
    };

    // Scan each 8-byte-entry alignment parity (0 mod 8 and 4 mod 8) in O(N) time,
    // always advancing past failed contiguous pointer runs instead of re-scanning O(N²).
    for parity in [0usize, 4usize] {
        let mut i = parity;
        while i < rom.len().saturating_sub(16) {
            let mut entries = Vec::new();
            let mut off = i;

            while off + 8 <= rom.len() {
                let ptr = u32::from_le_bytes([rom[off], rom[off + 1], rom[off + 2], rom[off + 3]]);
                let sz = u32::from_le_bytes([rom[off + 4], rom[off + 5], rom[off + 6], rom[off + 7]])
                    as usize;

                if ptr < ROM_BUS_START || ptr >= rom_bus_end {
                    break;
                }
                if sz > 2_000_000 {
                    break;
                }
                entries.push((ptr, sz));
                off += 8;
            }

            // Validate contiguous chains of audio samples within this run in a single linear pass
            let mut valid_chain: Vec<(u32, usize)> = Vec::new();
            for (p, s) in entries {
                if s < 32 {
                    continue;
                }
                if let Some(&(last_p, last_s)) = valid_chain.last() {
                    let expected = last_p.saturating_add(last_s as u32);
                    if is_valid_gax_inter_sample_gap(rom, expected, p) {
                        valid_chain.push((p, s));
                    } else {
                        emit_chain(&valid_chain);
                        valid_chain.clear();
                        valid_chain.push((p, s));
                    }
                } else {
                    valid_chain.push((p, s));
                }
            }
            emit_chain(&valid_chain);

            i = if off > i { off } else { i + 8 };
        }
    }

    detected_samples
}

/// Maximum verified silence/padding gap allowed between consecutive GAX sample entries.
const GAX_MAX_SILENCE_GAP: usize = 0x1000;

/// Returns `true` when `next_ptr` validly follows the previous sample end `expected` in a GAX pool:
/// - exact contiguity (`next_ptr == expected`) or 4-byte alignment (`next_ptr == (expected + 3) & !3`), OR
/// - a strictly monotonic gap up to `0x1000` bytes filled uniformly with `0x80` (GAX 3.x unsigned-PCM
///   `0x800`-byte silence guard buffer) or `0x00` (signed-PCM silence / zero padding).
fn is_valid_gax_inter_sample_gap(rom: &[u8], expected: u32, next_ptr: u32) -> bool {
    let aligned_expected = expected.saturating_add(3) & !3;
    if next_ptr == expected || next_ptr == aligned_expected {
        return true;
    }
    if next_ptr <= expected || expected < ROM_BUS_START {
        return false;
    }
    let gap = (next_ptr - expected) as usize;
    if gap > GAX_MAX_SILENCE_GAP {
        return false;
    }
    let gap_off = (expected - ROM_BUS_START) as usize;
    let Some(gap_end) = gap_off.checked_add(gap) else {
        return false;
    };
    if gap_end > rom.len() {
        return false;
    }
    let slice = &rom[gap_off..gap_end];
    let fill = slice[0];
    (fill == 0x80 || fill == 0x00) && slice.iter().all(|&b| b == fill)
}

/// Distinguish GAX 3.0+ unsigned 8-bit PCM (`0x80` center) from GAX 1.x/2.x signed 8-bit PCM (`0x00` center).
///
/// Signed waveforms crossing zero jump between `0xFF` and `0x00` (small delta as `i8`, huge delta as `u8`),
/// while unsigned waveforms crossing silence jump between `0x7F` and `0x80` (small delta as `u8`, huge delta as `i8`).
fn detect_unsigned_pcm_pool(rom: &[u8], chain: &[(u32, usize)]) -> bool {
    let mut signed_delta_sum: u64 = 0;
    let mut unsigned_delta_sum: u64 = 0;
    let mut pairs: u64 = 0;

    for &(ptr, sz) in chain.iter().take(16) {
        let off = (ptr - ROM_BUS_START) as usize;
        if off + sz > rom.len() || sz < 2 {
            continue;
        }
        let sample_len = sz.min(4096);
        let slice = &rom[off..off + sample_len];
        for w in slice.windows(2) {
            let s0 = w[0] as i8 as i32;
            let s1 = w[1] as i8 as i32;
            signed_delta_sum += (s1 - s0).unsigned_abs() as u64;

            let u0 = (w[0] ^ 0x80) as i8 as i32;
            let u1 = (w[1] ^ 0x80) as i8 as i32;
            unsigned_delta_sum += (u1 - u0).unsigned_abs() as u64;
            pairs += 1;
        }
    }

    pairs > 0 && unsigned_delta_sum < signed_delta_sum
}

/// Extract all GAX samples from a ROM and encode them as standard 16-bit RIFF WAV files.
///
/// Returns a list of `(sample_index, recommended_filename, wav_bytes)`.
pub fn export_gax_samples_wav16(rom: &[u8]) -> Result<Vec<(usize, String, Vec<u8>)>> {
    let samples = scan_gax_soundpool(rom);
    if samples.is_empty() {
        return Err(Error::InvalidField {
            what: "no_gax_samples_found",
            value: 0,
        });
    }

    let mut out = Vec::with_capacity(samples.len());
    for s in &samples {
        let wav = encode_wav_i16_mono(s.sample_rate, &s.pcm_data)?;
        let name = format!("gax_sample_{:03}_{:06X}.wav", s.index, s.rom_offset);
        out.push((s.index, name, wav));
    }

    Ok(out)
}

/// Compile all extracted Shin'en GAX samples into a standard SoundFont 2.04 (`.sf2`) soundbank.
pub fn compile_gax_soundfont(rom: &[u8], title_override: Option<&str>) -> Result<SoundFontExport> {
    let samples = scan_gax_soundpool(rom);
    if samples.is_empty() {
        return Err(Error::InvalidField {
            what: "no_gax_samples_found",
            value: 0,
        });
    }

    let bank_title = title_override
        .map(|s| s.to_string())
        .unwrap_or_else(|| {
            let t = extract_rom_title(rom);
            format!("{t} (GAX)")
        });

    let raw_samples: Vec<RawSoundFontSample> = samples
        .iter()
        .map(|s| {
            let pcm16: Vec<i16> = s.pcm_data.iter().map(|&b| (b as i16) << 8).collect();
            RawSoundFontSample {
                name: format!("GAX_{:03}", s.index),
                sample_rate: s.sample_rate,
                root_key: 60,
                loop_range: None,
                pcm16,
            }
        })
        .collect();

    compile_custom_samples_soundfont(&bank_title, "Shin'en GAX", &raw_samples)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_gax3_pool_across_0x800_silence_guard_buffers() {
        let mut rom = vec![0u8; 0x8000];
        // Build 5 samples separated by 0x800-byte 0x80-filled silence guard buffers
        let mut entries: Vec<(usize, usize)> = Vec::new();
        let mut cur = 0x1000usize;
        for i in 0..5usize {
            let sz = 0x200usize;
            for j in 0..sz {
                rom[cur + j] = 0x80u8.wrapping_add(((i + j) % 16) as u8);
            }
            entries.push((cur, sz));
            cur += sz;
            // Insert 0x800-byte 0x80 silence guard buffer after streamed sample
            if i < 4 {
                rom[cur..cur + 0x800].fill(0x80);
                cur += 0x800;
            }
        }

        // Write GAX (ptr, size) table at 0x200
        for (idx, &(off, sz)) in entries.iter().enumerate() {
            let ptr = ROM_BUS_START + off as u32;
            let tbl_off = 0x200 + idx * 8;
            rom[tbl_off..tbl_off + 4].copy_from_slice(&ptr.to_le_bytes());
            rom[tbl_off + 4..tbl_off + 8].copy_from_slice(&(sz as u32).to_le_bytes());
        }

        let found = scan_gax_soundpool(&rom);
        assert_eq!(found.len(), 5);
        for (sample, &(off, sz)) in found.iter().zip(entries.iter()) {
            assert_eq!(sample.rom_offset, off);
            assert_eq!(sample.size, sz);
        }
    }

    #[test]
    fn rejects_non_silence_gap_in_gax_chain() {
        let mut rom = vec![0xAAu8; 0x6000];
        let mut cur = 0x1000usize;
        for idx in 0..4usize {
            let sz = 0x100usize;
            let ptr = ROM_BUS_START + cur as u32;
            let tbl_off = 0x200 + idx * 8;
            rom[tbl_off..tbl_off + 4].copy_from_slice(&ptr.to_le_bytes());
            rom[tbl_off + 4..tbl_off + 8].copy_from_slice(&(sz as u32).to_le_bytes());
            cur += sz + 0x800; // 0xAA-filled gap is not silence
        }
        assert!(scan_gax_soundpool(&rom).is_empty());
    }
}
