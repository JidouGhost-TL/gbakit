//! Nintendo Software Technology (NST) GBA Soundbank (`studio.nst-soundbank`)
//! parser, symmetric writer, and 0%-FP ROM scanner.
//!
//! Verified via Ghidra decompilation of *Mario vs. Donkey Kong* (`BM5E`,
//! `FUN_08071e12`, `FUN_08071f64`, `FUN_08071f78`, `FUN_0807369e`, `FUN_08072368`)
//! and confirmed across `BM5E` and `MRDK`.
//!
//! ## Binary Layout (little-endian)
//! 1. **SFX Table** (`+0x00`):
//!    - `sfx_count: u32`
//!    - `sfx_count` × 28-byte descriptors:
//!      - `+0x00`: `len: u32` (signed 8-bit PCM byte length)
//!      - `+0x04`: `data_ptr: u32` (GBA ROM bus address `0x08xxxxxx`, contiguous
//!        starting immediately after the SFX table)
//!      - `+0x08`: `sample_rate: u32` (Hz, e.g. `8000`)
//!      - `+0x0C`: `name_ptr: u32` (GBA ROM bus pointer to NUL-terminated ASCII name)
//!      - `+0x10`: `flags: u32`
//!      - `+0x14`: `loop_start: u32` (`<= len`)
//!      - `+0x18`: `loop_end: u32` (`== len`)
//! 2. **Contiguous SFX PCM Pool**: concatenated signed 8-bit mono PCM payloads for
//!    all `sfx_count` entries, padded to 4-byte alignment.
//! 3. **Song Table** (`align4(sfx_pool_end)`):
//!    - `song_count: u32`
//!    - `song_count` × 12-byte descriptors `{ song_ptr: u32, vol_flags: u32, extra_flags: u32 }`
//!      with strictly ascending `song_ptr` values (`0x08xxxxxx`).
//! 4. **Music PCM Wave Pool**: contiguous signed 8-bit instrument waveforms from
//!    `song_table_end` to `songs[0].rel_offset`.
//! 5. **NST XM/IT-Packed Song Modules**: `song_count` contiguous 4-byte-aligned
//!    tracker song modules, each beginning with a `0x284`-byte header (32-byte ASCII
//!    name, 20-byte title, `u16` counts/tempo, `u32` BPM, 256-byte order table,
//!    128×`u16` instrument map, 64-byte channel table), followed by `num_patterns` ×
//!    8-byte `{ num_rows: u32, data_offset: u32 }` descriptors and S3M/IT-style
//!    row-packed pattern data.

use formatkit_core::{u16_at, u32_at, Error, Result};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_NST_SOUNDBANK};
use crate::ROM_BUS_BASE;

/// Byte size of one NST SFX descriptor record (`0x1C`).
pub const SFX_DESC_SIZE: usize = 28;
/// Byte size of one NST song descriptor record (`0x0C`).
pub const SONG_DESC_SIZE: usize = 12;
/// Fixed header size of an NST XM song module before its pattern descriptor array.
pub const SONG_HEADER_SIZE: usize = 0x284;

const MIN_SFX_COUNT: usize = 4;
const MAX_SFX_COUNT: usize = 4_096;
const MIN_SONG_COUNT: usize = 1;
const MAX_SONG_COUNT: usize = 1_024;
const MIN_SAMPLE_LEN: u32 = 1;
const MAX_SAMPLE_LEN: u32 = 0x0010_0000;
const MIN_SAMPLE_RATE: u32 = 4_000;
const MAX_SAMPLE_RATE: u32 = 48_000;
const MAX_PATTERNS: usize = 512;
const MAX_ROWS_PER_PATTERN: usize = 512;

/// One SFX sample descriptor inside an [`NstSoundbank`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NstSfxEntry {
    /// Sample payload length in bytes.
    pub len: u32,
    /// Original GBA ROM bus pointer (`0x08xxxxxx`) to the PCM data.
    pub data_ptr: u32,
    /// Relative byte offset of the PCM data from the start of the soundbank.
    pub rel_offset: usize,
    /// Native playback sample rate in Hz.
    pub sample_rate: u32,
    /// Original GBA ROM bus pointer to the NUL-terminated ASCII name.
    pub name_ptr: u32,
    /// Engine playback flags / default volume.
    pub flags: u32,
    /// Loop start sample index.
    pub loop_start: u32,
    /// Loop end sample index (equals `len`).
    pub loop_end: u32,
}

/// One music song descriptor inside an [`NstSoundbank`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NstSongEntry {
    /// Original GBA ROM bus pointer (`0x08xxxxxx`) to the song module.
    pub song_ptr: u32,
    /// Relative byte offset of the song module from the start of the soundbank.
    pub rel_offset: usize,
    /// Byte span of this song module (aligned to 4 bytes).
    pub size: usize,
    /// Volume / flags word (`+0x04`).
    pub vol_flags: u32,
    /// Extra flags word (`+0x08`).
    pub extra_flags: u32,
    /// Decoded ASCII song name from module header `+0x00..+0x20`.
    pub name: String,
    /// Number of channels (`+0x38`).
    pub num_channels: u16,
    /// Number of patterns (`+0x3A`).
    pub num_patterns: u16,
}

/// Parsed Nintendo Software Technology GBA soundbank (`studio.nst-soundbank`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NstSoundbank {
    /// Inferred GBA ROM bus base address (`0x08xxxxxx`) of this soundbank.
    pub base_bus_addr: u32,
    /// Parsed SFX descriptors.
    pub sfx: Vec<NstSfxEntry>,
    /// Relative byte offset where the song table begins (`align4(sfx_pool_end)`).
    pub song_table_rel: usize,
    /// Relative byte offset where the music PCM wave pool begins.
    pub music_pcm_rel: usize,
    /// Byte length of the music PCM wave pool.
    pub music_pcm_len: usize,
    /// Parsed song descriptors.
    pub songs: Vec<NstSongEntry>,
    /// Exact consumed byte length of the complete soundbank.
    pub consumed_end: usize,
    /// Raw soundbank bytes (`0..consumed_end`) preserved for byte-identical repacking.
    pub raw: Vec<u8>,
}

impl NstSoundbank {
    /// Exact consumed byte length of this soundbank.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Return the signed 8-bit PCM bytes for SFX `index`.
    #[must_use]
    pub fn sfx_pcm(&self, index: usize) -> Option<&[u8]> {
        let e = self.sfx.get(index)?;
        let end = e.rel_offset.checked_add(e.len as usize)?;
        self.raw.get(e.rel_offset..end)
    }

    /// Return the raw music PCM wave pool bytes.
    #[must_use]
    pub fn music_pcm_pool(&self) -> &[u8] {
        let end = self.music_pcm_rel.saturating_add(self.music_pcm_len);
        self.raw.get(self.music_pcm_rel..end).unwrap_or(&[])
    }

    /// Serialize this soundbank back to its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Validate a printable NUL-terminated ASCII song name in `hdr[0..32]`.
fn parse_ascii_name(buf: &[u8]) -> Option<String> {
    let nul = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    if nul == 0 {
        return None;
    }
    let name_bytes = &buf[..nul];
    if !name_bytes.iter().all(|&b| (0x20..=0x7E).contains(&b)) {
        return None;
    }
    std::str::from_utf8(name_bytes).ok().map(str::to_string)
}

/// Walk the S3M/IT-style packed pattern rows of an NST XM song module starting at
/// `song_slice[0]` and return the exact unaligned byte length of the song module.
///
/// Mirrors `FUN_08072368` in *Mario vs. Donkey Kong* (`BM5E`):
/// - Each row is a sequence of channel-event tokens terminated by `0x00`.
/// - For non-zero token `b`: `ch = (b & 0x3F).wrapping_sub(1)`.
/// - If `b & 0x80 != 0`, read `mask` from the next byte and cache `last_mask[ch] = mask`;
///   otherwise reuse `last_mask[ch]`.
/// - Payload bytes following the token/mask:
///   - `mask & 0x01`: +1 byte (note)
///   - `mask & 0x02`: +1 byte (instrument)
///   - `mask & 0x04`: +2 bytes (volume / pan)
///   - `mask & 0x08`: +2 bytes (effect + param)
fn walk_song_module(song_slice: &[u8]) -> Option<(String, u16, u16, usize)> {
    if song_slice.len() < SONG_HEADER_SIZE + 8 {
        return None;
    }
    let name = parse_ascii_name(&song_slice[..32])?;
    let num_channels = u16_at(song_slice, 0x38).ok()?;
    let num_patterns = u16_at(song_slice, 0x3A).ok()?;
    if !(1..=16).contains(&num_channels) || num_patterns == 0 || usize::from(num_patterns) > MAX_PATTERNS {
        return None;
    }

    let pat_count = usize::from(num_patterns);
    let pat_table_end = SONG_HEADER_SIZE.checked_add(pat_count.checked_mul(8)?)?;
    if pat_table_end > song_slice.len() {
        return None;
    }

    let mut prev_pat_off = pat_table_end;
    let mut last_rows = 0usize;
    let mut last_off = 0usize;
    for i in 0..pat_count {
        let desc_off = SONG_HEADER_SIZE + i * 8;
        let rows = u32_at(song_slice, desc_off).ok()? as usize;
        let pat_off = u32_at(song_slice, desc_off + 4).ok()? as usize;
        if rows == 0 || rows > MAX_ROWS_PER_PATTERN || pat_off < prev_pat_off || pat_off >= song_slice.len() {
            return None;
        }
        prev_pat_off = pat_off;
        last_rows = rows;
        last_off = pat_off;
    }

    let mut pos = last_off;
    let mut last_mask = [0u8; 16];
    for _ in 0..last_rows {
        loop {
            let b = *song_slice.get(pos)?;
            pos += 1;
            if b == 0 {
                break;
            }
            let ch = usize::from((b & 0x3F).wrapping_sub(1));
            let mask = if (b & 0x80) != 0 {
                let m = *song_slice.get(pos)?;
                pos += 1;
                if ch < 16 {
                    last_mask[ch] = m;
                }
                m
            } else if ch < 16 {
                last_mask[ch]
            } else {
                0
            };
            let extra = usize::from((mask & 0x01) != 0)
                + usize::from((mask & 0x02) != 0)
                + if (mask & 0x04) != 0 { 2 } else { 0 }
                + if (mask & 0x08) != 0 { 2 } else { 0 };
            pos = pos.checked_add(extra)?;
            if pos > song_slice.len() {
                return None;
            }
        }
    }

    Some((name, num_channels, num_patterns, pos))
}

/// Parse and strictly validate an NST GBA soundbank starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<NstSoundbank> {
    if slice.len() < 4 + MIN_SFX_COUNT * SFX_DESC_SIZE {
        return Err(Error::Truncated {
            offset: 0,
            needed: 4 + MIN_SFX_COUNT * SFX_DESC_SIZE,
            available: slice.len(),
        });
    }

    let sfx_count = u32_at(slice, 0)? as usize;
    if !(MIN_SFX_COUNT..=MAX_SFX_COUNT).contains(&sfx_count) {
        return Err(Error::InvalidField {
            what: "nst_soundbank sfx_count",
            value: sfx_count as u64,
        });
    }

    let sfx_pool_rel = 4usize
        .checked_add(sfx_count.checked_mul(SFX_DESC_SIZE).ok_or(Error::InvalidField {
            what: "nst_soundbank sfx_table_size",
            value: sfx_count as u64,
        })?)
        .ok_or(Error::InvalidField {
            what: "nst_soundbank sfx_pool_rel",
            value: sfx_count as u64,
        })?;
    if sfx_pool_rel >= slice.len() {
        return Err(Error::Truncated {
            offset: 0,
            needed: sfx_pool_rel,
            available: slice.len(),
        });
    }

    let first_data_ptr = u32_at(slice, 8)?;
    let base_bus_addr = first_data_ptr
        .checked_sub(sfx_pool_rel as u32)
        .filter(|&base| base >= ROM_BUS_BASE && (base & 3) == 0)
        .ok_or(Error::InvalidField {
            what: "nst_soundbank base_bus_addr",
            value: u64::from(first_data_ptr),
        })?;

    let mut sfx = Vec::with_capacity(sfx_count);
    let mut cur_rel = sfx_pool_rel;
    for i in 0..sfx_count {
        let off = 4 + i * SFX_DESC_SIZE;
        let len = u32_at(slice, off)?;
        let data_ptr = u32_at(slice, off + 4)?;
        let sample_rate = u32_at(slice, off + 8)?;
        let name_ptr = u32_at(slice, off + 12)?;
        let flags = u32_at(slice, off + 16)?;
        let loop_start = u32_at(slice, off + 20)?;
        let loop_end = u32_at(slice, off + 24)?;

        if !(MIN_SAMPLE_LEN..=MAX_SAMPLE_LEN).contains(&len)
            || !(MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE).contains(&sample_rate)
            || !(ROM_BUS_BASE..ROM_BUS_BASE + 0x0200_0000).contains(&name_ptr)
            || loop_start > loop_end
            || loop_end > len
        {
            return Err(Error::InvalidField {
                what: "nst_soundbank sfx descriptor",
                value: i as u64,
            });
        }

        let expected_ptr = base_bus_addr
            .checked_add(cur_rel as u32)
            .ok_or(Error::InvalidField {
                what: "nst_soundbank sfx ptr overflow",
                value: i as u64,
            })?;
        if data_ptr != expected_ptr {
            return Err(Error::InvalidField {
                what: "nst_soundbank sfx contiguity",
                value: u64::from(data_ptr),
            });
        }

        let next_rel = cur_rel
            .checked_add(len as usize)
            .filter(|&end| end <= slice.len())
            .ok_or(Error::Truncated {
                offset: cur_rel,
                needed: len as usize,
                available: slice.len().saturating_sub(cur_rel),
            })?;

        sfx.push(NstSfxEntry {
            len,
            data_ptr,
            rel_offset: cur_rel,
            sample_rate,
            name_ptr,
            flags,
            loop_start,
            loop_end,
        });
        cur_rel = next_rel;
    }

    let song_table_rel = align_up_4(cur_rel);
    if song_table_rel + 4 > slice.len() {
        return Err(Error::Truncated {
            offset: song_table_rel,
            needed: 4,
            available: slice.len().saturating_sub(song_table_rel),
        });
    }

    let song_count = u32_at(slice, song_table_rel)? as usize;
    if !(MIN_SONG_COUNT..=MAX_SONG_COUNT).contains(&song_count) {
        return Err(Error::InvalidField {
            what: "nst_soundbank song_count",
            value: song_count as u64,
        });
    }

    let music_pcm_rel = song_table_rel
        .checked_add(4)
        .and_then(|v| v.checked_add(song_count.checked_mul(SONG_DESC_SIZE)?))
        .filter(|&end| end <= slice.len())
        .ok_or(Error::Truncated {
            offset: song_table_rel,
            needed: 4 + song_count.saturating_mul(SONG_DESC_SIZE),
            available: slice.len().saturating_sub(song_table_rel),
        })?;

    let mut song_raw = Vec::with_capacity(song_count);
    let mut prev_song_rel = music_pcm_rel;
    for i in 0..song_count {
        let off = song_table_rel + 4 + i * SONG_DESC_SIZE;
        let song_ptr = u32_at(slice, off)?;
        let vol_flags = u32_at(slice, off + 4)?;
        let extra_flags = u32_at(slice, off + 8)?;

        let rel_offset = song_ptr
            .checked_sub(base_bus_addr)
            .map(|d| d as usize)
            .filter(|&rel| rel >= prev_song_rel && (rel & 3) == 0 && rel < slice.len())
            .ok_or(Error::InvalidField {
                what: "nst_soundbank song_ptr",
                value: u64::from(song_ptr),
            })?;
        prev_song_rel = rel_offset + 4;
        song_raw.push((song_ptr, rel_offset, vol_flags, extra_flags));
    }

    let music_pcm_len = song_raw[0].1.saturating_sub(music_pcm_rel);
    let mut songs = Vec::with_capacity(song_count);
    let mut consumed_end = 0usize;

    for i in 0..song_count {
        let (song_ptr, rel_offset, vol_flags, extra_flags) = song_raw[i];
        let (name, num_channels, num_patterns, raw_len) =
            walk_song_module(&slice[rel_offset..]).ok_or(Error::InvalidField {
                what: "nst_soundbank song module",
                value: i as u64,
            })?;
        let aligned_len = align_up_4(raw_len);
        if let Some(&(_, next_rel, _, _)) = song_raw.get(i + 1) {
            if rel_offset + aligned_len != next_rel {
                return Err(Error::InvalidField {
                    what: "nst_soundbank song module extent mismatch",
                    value: (rel_offset + aligned_len) as u64,
                });
            }
        }
        let song_end = rel_offset
            .checked_add(aligned_len)
            .filter(|&end| end <= slice.len())
            .ok_or(Error::Truncated {
                offset: rel_offset,
                needed: aligned_len,
                available: slice.len().saturating_sub(rel_offset),
            })?;
        consumed_end = song_end;

        songs.push(NstSongEntry {
            song_ptr,
            rel_offset,
            size: aligned_len,
            vol_flags,
            extra_flags,
            name,
            num_channels,
            num_patterns,
        });
    }

    Ok(NstSoundbank {
        base_bus_addr,
        sfx,
        song_table_rel,
        music_pcm_rel,
        music_pcm_len,
        songs,
        consumed_end,
        raw: slice[..consumed_end].to_vec(),
    })
}

/// Scan a GBA ROM for Nintendo Software Technology soundbanks (`studio.nst-soundbank`).
pub fn scan_nst_soundbanks(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let rlen = rom.len();
    let min_needed = 4 + MIN_SFX_COUNT * SFX_DESC_SIZE;
    if rlen < min_needed {
        return Vec::new();
    }

    let max_bus = ROM_BUS_BASE.saturating_add(rlen as u32);
    let mut found = Vec::new();
    let mut off = 0usize;

    while off + min_needed <= rlen {
        let sfx_count = u32_at(rom, off).unwrap_or(0) as usize;
        if (MIN_SFX_COUNT..=MAX_SFX_COUNT).contains(&sfx_count) {
            if let Some(sfx_pool_rel) = sfx_count
                .checked_mul(SFX_DESC_SIZE)
                .and_then(|v| v.checked_add(4))
            {
                if off + sfx_pool_rel < rlen {
                    let expected_ptr0 = ROM_BUS_BASE.wrapping_add((off + sfx_pool_rel) as u32);
                    let len0 = u32_at(rom, off + 4).unwrap_or(0);
                    let ptr0 = u32_at(rom, off + 8).unwrap_or(0);
                    let rate0 = u32_at(rom, off + 12).unwrap_or(0);
                    let name0 = u32_at(rom, off + 16).unwrap_or(0);
                    let lend0 = u32_at(rom, off + 28).unwrap_or(0);

                    if ptr0 == expected_ptr0
                        && (MIN_SAMPLE_LEN..=MAX_SAMPLE_LEN).contains(&len0)
                        && (MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE).contains(&rate0)
                        && name0 >= ROM_BUS_BASE
                        && name0 < max_bus
                        && lend0 <= len0
                    {
                        if let Ok(bank) = parse(&rom[off..]) {
                            let size = bank.consumed_end();
                            found.push(DetectedFormatExtent {
                                format_id: FORMAT_ID_NST_SOUNDBANK,
                                subkind: "soundbank",
                                offset: off,
                                size,
                            });
                            off = align_up_4(off + size);
                            continue;
                        }
                    }
                }
            }
        }
        off += 4;
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_synthetic_nst_rom(bank_off: usize) -> Vec<u8> {
        let mut rom = vec![0u8; bank_off + 0x4000];
        let base_bus = ROM_BUS_BASE + bank_off as u32;

        // Place ASCII SFX names at 0x100
        rom[0x100..0x106].copy_from_slice(b"CLIMB\0");
        let name_ptr = ROM_BUS_BASE + 0x100;

        // 4 SFX entries
        let sfx_count = 4usize;
        let sfx_lens = [32u32, 48, 36, 40];
        rom[bank_off..bank_off + 4].copy_from_slice(&(sfx_count as u32).to_le_bytes());

        let sfx_pool_rel = 4 + sfx_count * SFX_DESC_SIZE;
        let mut cur_rel = sfx_pool_rel;
        for (i, &len) in sfx_lens.iter().enumerate() {
            let desc = bank_off + 4 + i * SFX_DESC_SIZE;
            rom[desc..desc + 4].copy_from_slice(&len.to_le_bytes());
            rom[desc + 4..desc + 8].copy_from_slice(&(base_bus + cur_rel as u32).to_le_bytes());
            rom[desc + 8..desc + 12].copy_from_slice(&8000u32.to_le_bytes());
            rom[desc + 12..desc + 16].copy_from_slice(&name_ptr.to_le_bytes());
            rom[desc + 16..desc + 20].copy_from_slice(&0x0000_0080u32.to_le_bytes());
            rom[desc + 20..desc + 24].copy_from_slice(&0u32.to_le_bytes());
            rom[desc + 24..desc + 28].copy_from_slice(&len.to_le_bytes());
            for k in 0..len as usize {
                rom[bank_off + cur_rel + k] = ((i * 31 + k) & 0xFF) as u8;
            }
            cur_rel += len as usize;
        }

        // Song table at align4(cur_rel)
        let song_table_rel = align_up_4(cur_rel);
        let song_count = 2usize;
        rom[bank_off + song_table_rel..bank_off + song_table_rel + 4]
            .copy_from_slice(&(song_count as u32).to_le_bytes());

        // 64 bytes of music PCM pool
        let music_pcm_rel = song_table_rel + 4 + song_count * SONG_DESC_SIZE;
        let song0_rel = music_pcm_rel + 64;
        for k in 0..64 {
            rom[bank_off + music_pcm_rel + k] = (k as u8).wrapping_mul(3);
        }

        // Build 2 minimal valid NST XM song modules (1 pattern, 2 rows each)
        let build_song = |name: &[u8]| -> Vec<u8> {
            let mut s = vec![0u8; SONG_HEADER_SIZE + 8];
            s[..name.len()].copy_from_slice(name);
            s[0x20..0x28].copy_from_slice(b"untitled");
            s[0x34..0x36].copy_from_slice(&1u16.to_le_bytes()); // num_orders
            s[0x38..0x3A].copy_from_slice(&2u16.to_le_bytes()); // num_channels
            s[0x3A..0x3C].copy_from_slice(&1u16.to_le_bytes()); // num_patterns
            s[0x3C..0x3E].copy_from_slice(&1u16.to_le_bytes()); // num_instruments
            s[0x3E..0x40].copy_from_slice(&3u16.to_le_bytes()); // tempo
            s[0x40..0x44].copy_from_slice(&130u32.to_le_bytes()); // bpm
            // Pattern 0 descriptor: 2 rows, offset = SONG_HEADER_SIZE + 8
            s[SONG_HEADER_SIZE..SONG_HEADER_SIZE + 4].copy_from_slice(&2u32.to_le_bytes());
            s[SONG_HEADER_SIZE + 4..SONG_HEADER_SIZE + 8]
                .copy_from_slice(&((SONG_HEADER_SIZE + 8) as u32).to_le_bytes());
            // Row 0: ch0 with mask=0x03 (note + inst), then row end 0x00
            s.extend_from_slice(&[0x81, 0x03, 0x3C, 0x01, 0x00]);
            // Row 1: empty row 0x00
            s.push(0x00);
            while !s.len().is_multiple_of(4) {
                s.push(0);
            }
            s
        };

        let s0 = build_song(b"BGM_1AXM");
        let s1 = build_song(b"WINXM");
        let song1_rel = song0_rel + s0.len();

        // Write song descriptors
        for (i, rel) in [song0_rel, song1_rel].iter().enumerate() {
            let desc = bank_off + song_table_rel + 4 + i * SONG_DESC_SIZE;
            rom[desc..desc + 4].copy_from_slice(&(base_bus + *rel as u32).to_le_bytes());
            rom[desc + 4..desc + 8].copy_from_slice(&100u32.to_le_bytes());
            rom[desc + 8..desc + 12].copy_from_slice(&0u32.to_le_bytes());
        }

        rom[bank_off + song0_rel..bank_off + song0_rel + s0.len()].copy_from_slice(&s0);
        rom[bank_off + song1_rel..bank_off + song1_rel + s1.len()].copy_from_slice(&s1);

        rom
    }

    #[test]
    fn parses_roundtrips_and_scans_synthetic_nst_soundbank() {
        let bank_off = 0x400usize;
        let rom = build_synthetic_nst_rom(bank_off);

        let hits = scan_nst_soundbanks(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].format_id, FORMAT_ID_NST_SOUNDBANK);
        assert_eq!(hits[0].offset, bank_off);

        let bank = parse(&rom[bank_off..]).expect("parse synthetic NST soundbank");
        assert_eq!(bank.consumed_end(), hits[0].size);
        assert_eq!(bank.sfx.len(), 4);
        assert_eq!(bank.songs.len(), 2);
        assert_eq!(bank.songs[0].name, "BGM_1AXM");
        assert_eq!(bank.songs[1].name, "WINXM");
        assert_eq!(bank.music_pcm_pool().len(), 64);
        assert_eq!(bank.sfx_pcm(0).unwrap().len(), 32);
        assert_eq!(
            bank.to_bytes().unwrap(),
            &rom[bank_off..bank_off + bank.consumed_end()]
        );
    }

    #[test]
    fn rejects_non_nst_data() {
        let noise = vec![0xAAu8; 4096];
        assert!(scan_nst_soundbanks(&noise).is_empty());
        assert!(parse(&noise).is_err());
    }
}
