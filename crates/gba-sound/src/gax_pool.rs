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
            let mut consecutive_nulls = 0usize;

            while off + 8 <= rom.len() {
                let ptr = u32::from_le_bytes([rom[off], rom[off + 1], rom[off + 2], rom[off + 3]]);
                let sz = u32::from_le_bytes([rom[off + 4], rom[off + 5], rom[off + 6], rom[off + 7]])
                    as usize;

                if ptr == 0 && sz == 0 {
                    if !entries.is_empty() && consecutive_nulls < 2 {
                        consecutive_nulls += 1;
                        off += 8;
                        continue;
                    }
                    break;
                }
                if ptr < ROM_BUS_START || ptr >= rom_bus_end {
                    break;
                }
                if sz > 2_000_000 {
                    break;
                }
                consecutive_nulls = 0;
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

/// Verified ROM byte extents for Shin'en GAX2 / GAX3 song headers, channel order/pattern
/// sequences, instrument tables/descriptors, sample pointer tables, and referenced samples.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GaxSongGraphExtents {
    /// `(rom_offset, byte_len)` for each verified GAX2 / GAX3 song header.
    pub song_headers: Vec<(usize, usize)>,
    /// `(rom_offset, byte_len)` for each verified channel order table or compressed pattern pool.
    pub sequences: Vec<(usize, usize)>,
    /// `(rom_offset, byte_len)` for each verified instrument pointer table or descriptor struct.
    pub instrument_tables: Vec<(usize, usize)>,
    /// `(rom_offset, byte_len)` for each verified `(ptr, size)` sample pointer table.
    pub sample_tables: Vec<(usize, usize)>,
    /// `(rom_offset, byte_len)` for valid PCM samples referenced by a verified GAX song's sample table.
    pub samples: Vec<(usize, usize)>,
}

const GAX_MIN_DATA_OFFSET: usize = 0xC0;
const GAX_MAX_PATTERN_POOL: usize = 512 * 1024;

#[inline]
fn gax_rom_ptr_to_offset(ptr: u32, rom_len: usize) -> Option<usize> {
    if ptr < ROM_BUS_START {
        return None;
    }
    let off = (ptr - ROM_BUS_START) as usize;
    if off >= GAX_MIN_DATA_OFFSET && off < rom_len {
        Some(off)
    } else {
        None
    }
}

/// Validate that `slice` is a well-formed GAX2 or GAX3 song header.
pub fn validate_gax_song_header_slice(slice: &[u8]) -> Result<()> {
    if slice.len() < 0x24 || !slice.len().is_multiple_of(4) {
        return Err(Error::InvalidField {
            what: "gax_song_header_len",
            value: slice.len() as u64,
        });
    }
    let nch = slice[0] as usize;
    let pad0 = slice[1];
    let row_len = u16::from_le_bytes([slice[2], slice[3]]);
    let npat = u16::from_le_bytes([slice[4], slice[5]]);
    let loop_pt = u16::from_le_bytes([slice[6], slice[7]]);
    let vol = u16::from_le_bytes([slice[8], slice[9]]);
    let pad8 = u16::from_le_bytes([slice[10], slice[11]]);
    if !(1..=32).contains(&nch)
        || pad0 != 0
        || !(1..=256).contains(&row_len)
        || !(1..=1024).contains(&npat)
        || loop_pt > npat
        || vol > 512
        || pad8 != 0
    {
        return Err(Error::InvalidField {
            what: "gax_song_header_fields",
            value: nch as u64,
        });
    }
    let inst_ptr = u32::from_le_bytes([slice[0x10], slice[0x11], slice[0x12], slice[0x13]]);
    let samp_ptr = u32::from_le_bytes([slice[0x14], slice[0x15], slice[0x16], slice[0x17]]);
    if !(ROM_BUS_START..0x0A00_0000).contains(&inst_ptr)
        || !(ROM_BUS_START..0x0A00_0000).contains(&samp_ptr)
        || (inst_ptr & 3) != 0
        || (samp_ptr & 3) != 0
    {
        return Err(Error::InvalidField {
            what: "gax_song_header_ptrs",
            value: samp_ptr as u64,
        });
    }
    let valid_v3_len = slice.len() == 0x20 + nch * 4;
    let valid_v2_len = slice.len() == 0x30 + nch * 4;
    if !valid_v3_len && !valid_v2_len {
        return Err(Error::InvalidField {
            what: "gax_song_header_size_mismatch",
            value: slice.len() as u64,
        });
    }
    Ok(())
}

/// Validate that `slice` is a GAX `(ptr, size)` sample pointer table.
pub fn validate_gax_sample_table_slice(slice: &[u8]) -> Result<()> {
    if slice.len() < 16 || !slice.len().is_multiple_of(8) {
        return Err(Error::InvalidField {
            what: "gax_sample_table_len",
            value: slice.len() as u64,
        });
    }
    let mut non_null = 0usize;
    for chunk in slice.as_chunks::<8>().0 {
        let p = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        let s = u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]);
        if p == 0 && s == 0 {
            continue;
        }
        if !(ROM_BUS_START..0x0A00_0000).contains(&p) || s > 2_000_000 {
            return Err(Error::InvalidField {
                what: "gax_sample_table_entry",
                value: p as u64,
            });
        }
        non_null += 1;
    }
    if non_null == 0 {
        return Err(Error::InvalidField {
            what: "gax_sample_table_empty",
            value: 0,
        });
    }
    Ok(())
}

/// Scan a verified Shin'en GAX ROM for GAX2 and GAX3 song headers, channel order tables,
/// compressed pattern pools, instrument pointer tables + descriptors, and sample pointer tables.
pub fn scan_gax_song_extents(rom: &[u8]) -> GaxSongGraphExtents {
    let mut out = GaxSongGraphExtents::default();
    let n = rom.len();
    if n < 0x100 {
        return out;
    }
    let rom_bus_end = u32::try_from(n)
        .ok()
        .and_then(|len| ROM_BUS_START.checked_add(len))
        .unwrap_or(0x0A00_0000)
        .min(0x0A00_0000);

    let mut seen_inst_tbls = HashSet::new();
    let mut seen_samp_tbls = HashSet::new();
    let mut seen_samples = HashSet::new();

    let mut off = GAX_MIN_DATA_OFFSET;
    while off + 0x24 <= n {
        let nch = rom[off] as usize;
        let pad0 = rom[off + 1];
        let row_len = u16::from_le_bytes([rom[off + 2], rom[off + 3]]);
        let npat = u16::from_le_bytes([rom[off + 4], rom[off + 5]]) as usize;
        let loop_pt = u16::from_le_bytes([rom[off + 6], rom[off + 7]]) as usize;
        let vol = u16::from_le_bytes([rom[off + 8], rom[off + 9]]);
        let pad8 = u16::from_le_bytes([rom[off + 10], rom[off + 11]]);

        if !(1..=32).contains(&nch)
            || pad0 != 0
            || !(1..=256).contains(&row_len)
            || !(1..=1024).contains(&npat)
            || loop_pt > npat
            || vol > 512
            || pad8 != 0
        {
            off += 4;
            continue;
        }

        let pat_ptr = u32::from_le_bytes([rom[off + 0x0C], rom[off + 0x0D], rom[off + 0x0E], rom[off + 0x0F]]);
        let inst_ptr = u32::from_le_bytes([rom[off + 0x10], rom[off + 0x11], rom[off + 0x12], rom[off + 0x13]]);
        let samp_ptr = u32::from_le_bytes([rom[off + 0x14], rom[off + 0x15], rom[off + 0x16], rom[off + 0x17]]);

        if (inst_ptr & 3) != 0 || (samp_ptr & 3) != 0 {
            off += 4;
            continue;
        }
        let (Some(io), Some(so)) = (
            gax_rom_ptr_to_offset(inst_ptr, n),
            gax_rom_ptr_to_offset(samp_ptr, n),
        ) else {
            off += 4;
            continue;
        };

        let mut matched_hdr_len = 0usize;

        // Variant A: GAX 3.x header (0x20 + nch * 4 bytes; channel order ROM pointers at +0x20).
        let v3_len = 0x20 + nch * 4;
        if off + v3_len <= n {
            let mut ch_offs = Vec::with_capacity(nch);
            let mut all_ptrs_ok = true;
            for c in 0..nch {
                let p = u32::from_le_bytes([
                    rom[off + 0x20 + c * 4],
                    rom[off + 0x21 + c * 4],
                    rom[off + 0x22 + c * 4],
                    rom[off + 0x23 + c * 4],
                ]);
                if let Some(co) = gax_rom_ptr_to_offset(p, n) {
                    ch_offs.push(co);
                } else {
                    all_ptrs_ok = false;
                    break;
                }
            }
            let stride_ok = if nch >= 2 {
                ch_offs.windows(2).all(|w| w[1].saturating_sub(w[0]) == npat * 4)
            } else {
                // Single-channel GAX3 song: require sample table to start with >= 2 valid entries.
                so + 16 <= n && {
                    let p0 = u32::from_le_bytes([rom[so], rom[so + 1], rom[so + 2], rom[so + 3]]);
                    let p1 = u32::from_le_bytes([rom[so + 8], rom[so + 9], rom[so + 10], rom[so + 11]]);
                    (p0 == 0 || (ROM_BUS_START..rom_bus_end).contains(&p0))
                        && (ROM_BUS_START..rom_bus_end).contains(&p1)
                }
            };
            if all_ptrs_ok && stride_ok {
                matched_hdr_len = v3_len;
                out.song_headers.push((off, v3_len));
                for &co in &ch_offs {
                    if co + npat * 4 <= n {
                        out.sequences.push((co, npat * 4));
                    }
                }
                if let Some(po) = gax_rom_ptr_to_offset(pat_ptr, n) {
                    if po < ch_offs[0] && ch_offs[0] - po <= GAX_MAX_PATTERN_POOL {
                        out.sequences.push((po, ch_offs[0] - po));
                    }
                }
            }
        }

        // Variant B: GAX 2.x header (0x30 + nch * 4 bytes; 3 odd Thumb callback ptrs at +0x1C..+0x28).
        let v2_len = 0x30 + nch * 4;
        if matched_hdr_len == 0 && off + v2_len <= n {
            let cb0 = u32::from_le_bytes([rom[off + 0x1C], rom[off + 0x1D], rom[off + 0x1E], rom[off + 0x1F]]);
            let cb1 = u32::from_le_bytes([rom[off + 0x20], rom[off + 0x21], rom[off + 0x22], rom[off + 0x23]]);
            let cb2 = u32::from_le_bytes([rom[off + 0x24], rom[off + 0x25], rom[off + 0x26], rom[off + 0x27]]);
            let z0 = u32::from_le_bytes([rom[off + 0x28], rom[off + 0x29], rom[off + 0x2A], rom[off + 0x2B]]);
            let z1 = u32::from_le_bytes([rom[off + 0x2C], rom[off + 0x2D], rom[off + 0x2E], rom[off + 0x2F]]);
            let cbs_ok = (cb0 & 1) == 1
                && (cb1 & 1) == 1
                && (cb2 & 1) == 1
                && (ROM_BUS_START..rom_bus_end).contains(&cb0)
                && (ROM_BUS_START..rom_bus_end).contains(&cb1)
                && (ROM_BUS_START..rom_bus_end).contains(&cb2)
                && z0 == 0
                && z1 == 0;
            if cbs_ok {
                if let Some(po) = gax_rom_ptr_to_offset(pat_ptr, n) {
                    if po < off && off - po <= GAX_MAX_PATTERN_POOL {
                        matched_hdr_len = v2_len;
                        out.song_headers.push((off, v2_len));
                        out.sequences.push((po, off - po));
                    }
                }
            }
        }

        if matched_hdr_len > 0 {
            // Collect sample pointer table + any samples referenced by it.
            if seen_samp_tbls.insert(so) {
                let mut cur = so;
                let mut cnt = 0usize;
                let mut non_null = 0usize;
                while cur + 8 <= n && cnt < 512 {
                    let p = u32::from_le_bytes([rom[cur], rom[cur + 1], rom[cur + 2], rom[cur + 3]]);
                    let s = u32::from_le_bytes([rom[cur + 4], rom[cur + 5], rom[cur + 6], rom[cur + 7]])
                        as usize;
                    if p == 0 && s == 0 {
                        cnt += 1;
                        cur += 8;
                    } else if (ROM_BUS_START..rom_bus_end).contains(&p) && s <= 2_000_000 {
                        cnt += 1;
                        non_null += 1;
                        cur += 8;
                        let soff = (p - ROM_BUS_START) as usize;
                        if s >= 32 && soff + s <= n && seen_samples.insert(soff) {
                            out.samples.push((soff, s));
                        }
                    } else {
                        break;
                    }
                }
                if cnt >= 2 && non_null >= 1 {
                    out.sample_tables.push((so, cnt * 8));
                }
            }

            // Collect instrument pointer table + fixed-stride instrument descriptor structs.
            if seen_inst_tbls.insert(io) {
                let mut cur = io;
                let mut cnt = 0usize;
                let mut inst_offs = Vec::new();
                while cur + 4 <= n && cnt < 256 {
                    let ip = u32::from_le_bytes([rom[cur], rom[cur + 1], rom[cur + 2], rom[cur + 3]]);
                    if ip == 0 {
                        cnt += 1;
                        cur += 4;
                    } else if (ip & 3) == 0 {
                        if let Some(ioff) = gax_rom_ptr_to_offset(ip, n) {
                            cnt += 1;
                            cur += 4;
                            inst_offs.push(ioff);
                        } else {
                            break;
                        }
                    } else {
                        break;
                    }
                }
                if cnt >= 1 && !inst_offs.is_empty() {
                    out.instrument_tables.push((io, cnt * 4));
                    if inst_offs.len() >= 2 {
                        let min_step = inst_offs
                            .windows(2)
                            .filter_map(|w| w[1].checked_sub(w[0]).filter(|&d| d > 0))
                            .min();
                        if let Some(step) = min_step {
                            if matches!(step, 0x3C | 0x40 | 0x44 | 0x48 | 0x4C | 0x50) {
                                for ioff in inst_offs {
                                    if ioff + step <= n {
                                        out.instrument_tables.push((ioff, step));
                                    }
                                }
                            }
                        }
                    }
                }
            }

            off += matched_hdr_len;
        } else {
            off += 4;
        }
    }

    out.song_headers.sort_unstable();
    out.sequences.sort_unstable();
    out.instrument_tables.sort_unstable();
    out.sample_tables.sort_unstable();
    out.samples.sort_unstable();
    out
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

    #[test]
    fn scans_gax3_song_graph_and_bridges_null_sample_slots() {
        let mut rom = vec![0u8; 0x8000];
        // Sample pool at 0x3000 (4 samples, with a (0,0) null slot between sample 0 and 1)
        let samp_tbl = 0x2000usize;
        let mut cur = 0x3000usize;
        let mut s_offs = Vec::new();
        for i in 0..4usize {
            let sz = 0x100usize;
            rom[cur..cur + sz].fill(0x80u8.wrapping_add(i as u8));
            s_offs.push((cur, sz));
            cur += sz;
        }
        // Entry 0: sample 0
        rom[samp_tbl..samp_tbl + 4]
            .copy_from_slice(&(ROM_BUS_START + s_offs[0].0 as u32).to_le_bytes());
        rom[samp_tbl + 4..samp_tbl + 8].copy_from_slice(&(s_offs[0].1 as u32).to_le_bytes());
        // Entry 1: (0, 0) null slot
        // Entries 2..5: samples 1..4
        for (k, &(off, sz)) in s_offs[1..].iter().enumerate() {
            let e = samp_tbl + (k + 2) * 8;
            rom[e..e + 4].copy_from_slice(&(ROM_BUS_START + off as u32).to_le_bytes());
            rom[e + 4..e + 8].copy_from_slice(&(sz as u32).to_le_bytes());
        }
        // Terminator
        rom[samp_tbl + 40..samp_tbl + 48].fill(0xFF);

        // Instrument table at 0x1800 pointing to 2x 0x44-byte descriptors at 0x1900, 0x1944
        let inst_tbl = 0x1800usize;
        rom[inst_tbl..inst_tbl + 4].copy_from_slice(&(ROM_BUS_START + 0x1900).to_le_bytes());
        rom[inst_tbl + 4..inst_tbl + 8].copy_from_slice(&(ROM_BUS_START + 0x1944).to_le_bytes());
        rom[inst_tbl + 8..inst_tbl + 12].fill(0xFF);

        // Pattern pool at 0x1000..0x1100; 2 channel order tables (4 patterns * 4B = 16B each) at 0x1100, 0x1110
        let pat_pool = 0x1000usize;
        let ch0 = 0x1100usize;
        let ch1 = 0x1110usize;

        // GAX 3.x song header at 0x1200 (0x20 + 2*4 = 0x28 bytes)
        let hdr = 0x1200usize;
        rom[hdr] = 2; // nch
        rom[hdr + 1] = 0; // pad0
        rom[hdr + 2..hdr + 4].copy_from_slice(&32u16.to_le_bytes()); // row_len
        rom[hdr + 4..hdr + 6].copy_from_slice(&4u16.to_le_bytes()); // npat
        rom[hdr + 6..hdr + 8].copy_from_slice(&1u16.to_le_bytes()); // loop
        rom[hdr + 8..hdr + 10].copy_from_slice(&256u16.to_le_bytes()); // vol
        rom[hdr + 0x0C..hdr + 0x10].copy_from_slice(&(ROM_BUS_START + pat_pool as u32).to_le_bytes());
        rom[hdr + 0x10..hdr + 0x14].copy_from_slice(&(ROM_BUS_START + inst_tbl as u32).to_le_bytes());
        rom[hdr + 0x14..hdr + 0x18].copy_from_slice(&(ROM_BUS_START + samp_tbl as u32).to_le_bytes());
        rom[hdr + 0x20..hdr + 0x24].copy_from_slice(&(ROM_BUS_START + ch0 as u32).to_le_bytes());
        rom[hdr + 0x24..hdr + 0x28].copy_from_slice(&(ROM_BUS_START + ch1 as u32).to_le_bytes());

        // Null-slot bridging recovers all 4 samples!
        let pool = scan_gax_soundpool(&rom);
        assert_eq!(pool.len(), 4);

        let graph = scan_gax_song_extents(&rom);
        assert_eq!(graph.song_headers, vec![(hdr, 0x28)]);
        assert!(graph.sequences.contains(&(pat_pool, ch0 - pat_pool)));
        assert!(graph.sequences.contains(&(ch0, 16)));
        assert!(graph.sequences.contains(&(ch1, 16)));
        assert_eq!(graph.sample_tables, vec![(samp_tbl, 40)]);
        assert!(graph.instrument_tables.contains(&(inst_tbl, 8)));
        assert!(graph.instrument_tables.contains(&(0x1900, 0x44)));
        assert!(graph.instrument_tables.contains(&(0x1944, 0x44)));
        assert!(validate_gax_song_header_slice(&rom[hdr..hdr + 0x28]).is_ok());
        assert!(validate_gax_sample_table_slice(&rom[samp_tbl..samp_tbl + 40]).is_ok());
    }
}
