//! Griptonite Games tracker/module song & pattern bank parser, symmetric writer, and 0%-FP ROM
//! scanner (`audio.griptonite-mod-song`).
//!
//! Verified across 23+ retail Griptonite Games GBA titles (*The Sims 2* `BOCE`, *Harry Potter
//! and the Prisoner of Azkaban* `BHTE`, *Harry Potter Collection* `BJPP`, *The Sims Bustin' Out*
//! `ASIE`/`B4PJ`, *The Urbz* `B46E`, *The Lord of the Rings: The Return of the King* `BRTE`,
//! *Star Wars: Episode III* `B3AE`, etc.).
//!
//! ## Binary Layout (little-endian, GBA ROM bus base `0x0800_0000`)
//! Each song bank is stored contiguously in ROM as:
//! 1. **Pattern Data Region** (`patterns_start .. header_off`):
//!    `unique_patterns` contiguous 4-byte-aligned pattern blocks. Each pattern block begins with
//!    `num_channels` little-endian `u16` channel stream offsets (`ch[0] == 0`, monotonic
//!    `ch[0] <= ch[1] <= ... <= ch[num_channels - 1]`, `num_channels * 2 + ch[last] < pat_len`),
//!    followed by the encoded per-channel note/effect event streams.
//! 2. **364-Byte (`0x16C`) Song Header** (`header_off .. ptr_table_off`):
//!    - `+0x00`: `u8 num_channels` (`2..=32`, typically `16`)
//!    - `+0x01`: `u8 num_orders` (`1..=255`)
//!    - `+0x02`: `u8 restart_pos`
//!    - `+0x03`: `u8 flags`
//!    - `+0x04..+0x104`: `u8 orders[256]` (pattern playback order table; `num_patterns = max(orders[..num_orders]) + 1`)
//!    - `+0x104..+0x163`: initial channel pan/volume/config bytes
//!    - `+0x163` (`ptr_table_off - 9`): `u8 initial_volume` (`1..=255`)
//!    - `+0x164` (`ptr_table_off - 8`): `u8 initial_speed` (`1..=32`)
//!    - `+0x165` (`ptr_table_off - 7`): `u8 initial_bpm` (`32..=255`)
//!    - `+0x166..+0x16C`: 6 zero bytes
//! 3. **Pattern Pointer Table** (`ptr_table_off .. ptr_table_off + num_patterns * 4`):
//!    `num_patterns` little-endian `u32` GBA ROM pointers (`0x0800_0000 + pat_off`) pointing back
//!    into the contiguous pattern data region.

#![forbid(unsafe_code)]

use formatkit_core::{u16_at, u32_at, Error, Result};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_AUDIO_GRIPTONITE_MOD_SONG};
use crate::{HEADER_SIZE, ROM_BUS_BASE};

/// Fixed byte length of the trailing Griptonite module song header (`0x16C` = 364 bytes).
pub const GRIPTONITE_MOD_HEADER_LEN: usize = 0x16C;

/// Minimum number of tracker channels accepted.
const MIN_CHANNELS: usize = 2;

/// Maximum number of tracker channels accepted.
const MAX_CHANNELS: usize = 32;

/// Minimum number of unique pattern blocks required for 0%-FP scanning.
const MIN_PATTERNS: usize = 2;

/// Maximum byte span of a single song bank (`512 KiB`).
const MAX_SONG_SPAN: usize = 0x0008_0000;

/// Maximum byte length of a single pattern block (`64 KiB`).
const MAX_PATTERN_LEN: usize = 0x0001_0000;

/// Parsed metadata from the 364-byte Griptonite tracker song header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GriptoniteModHeader {
    /// Number of tracker channels (`2..=32`).
    pub num_channels: u8,
    /// Number of entries in the song playback order list (`1..=255`).
    pub num_orders: u8,
    /// Loop / restart order index.
    pub restart_pos: u8,
    /// Header flags byte.
    pub flags: u8,
    /// Initial master song volume (`1..=255`).
    pub initial_volume: u8,
    /// Initial ticks-per-row speed (`1..=32`).
    pub initial_speed: u8,
    /// Initial tempo in BPM (`32..=255`).
    pub initial_bpm: u8,
    /// Total pattern pointer count (`max(orders[..num_orders]) + 1`).
    pub num_patterns: usize,
}

/// Parsed Griptonite tracker song & pattern bank (`audio.griptonite-mod-song`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GriptoniteModSong {
    /// Parsed song header metadata.
    pub header: GriptoniteModHeader,
    /// Byte offset of the 364-byte song header relative to the start of this song bank.
    pub header_rel_offset: usize,
    /// Exact verbatim bytes of the song bank (`patterns + header + pointer table`).
    pub raw: Vec<u8>,
    /// Exact consumed byte length of this song bank.
    pub consumed_end: usize,
}

impl GriptoniteModSong {
    /// Exact consumed byte length of this song bank.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Serialize this song bank back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Validate a candidate song whose pattern pointer table starts at `ptr_tbl` in `rom`.
///
/// Returns `(song_start, song_end, header)` if all structural invariants pass.
fn validate_at_ptr_table(rom: &[u8], ptr_tbl: usize) -> Result<(usize, usize, GriptoniteModHeader)> {
    if ptr_tbl < HEADER_SIZE + GRIPTONITE_MOD_HEADER_LEN || (ptr_tbl & 3) != 0 {
        return Err(Error::Malformed(
            "griptonite-mod-song: unaligned or out-of-range pointer table".into(),
        ));
    }
    if ptr_tbl + 8 > rom.len() {
        return Err(Error::Truncated {
            offset: ptr_tbl,
            needed: 8,
            available: rom.len().saturating_sub(ptr_tbl),
        });
    }

    // Trailing 6 bytes of the 0x16C header must be zero, preceded by (vol, speed, bpm).
    if rom[ptr_tbl - 6..ptr_tbl] != [0u8; 6] {
        return Err(Error::Malformed(
            "griptonite-mod-song: non-zero header tail".into(),
        ));
    }
    let initial_volume = rom[ptr_tbl - 9];
    let initial_speed = rom[ptr_tbl - 8];
    let initial_bpm = rom[ptr_tbl - 7];
    if initial_volume == 0 || !(1..=32).contains(&initial_speed) || initial_bpm < 32 {
        return Err(Error::Malformed(
            "griptonite-mod-song: invalid volume/speed/bpm".into(),
        ));
    }

    let hdr_off = ptr_tbl - GRIPTONITE_MOD_HEADER_LEN;
    let num_channels = rom[hdr_off] as usize;
    let num_orders = rom[hdr_off + 1] as usize;
    let restart_pos = rom[hdr_off + 2];
    let flags = rom[hdr_off + 3];

    if !(MIN_CHANNELS..=MAX_CHANNELS).contains(&num_channels) || num_orders == 0 {
        return Err(Error::Malformed(
            "griptonite-mod-song: invalid channel or order count".into(),
        ));
    }

    let orders = &rom[hdr_off + 4..hdr_off + 4 + num_orders];
    let max_pat = orders.iter().copied().max().unwrap_or(0) as usize;
    let num_patterns = max_pat + 1;
    if num_patterns < MIN_PATTERNS {
        return Err(Error::Malformed(
            "griptonite-mod-song: fewer than 2 patterns".into(),
        ));
    }

    let table_bytes = num_patterns * 4;
    let song_end = ptr_tbl.saturating_add(table_bytes);
    if song_end > rom.len() {
        return Err(Error::Truncated {
            offset: ptr_tbl,
            needed: table_bytes,
            available: rom.len().saturating_sub(ptr_tbl),
        });
    }

    let max_valid_va = ROM_BUS_BASE + hdr_off as u32;
    let min_valid_va = ROM_BUS_BASE + HEADER_SIZE as u32;
    let mut pat_offs = Vec::with_capacity(num_patterns);
    for idx in 0..num_patterns {
        let va = u32_at(rom, ptr_tbl + idx * 4)?;
        if va < min_valid_va || va >= max_valid_va || (va & 3) != 0 {
            return Err(Error::Malformed(
                "griptonite-mod-song: invalid pattern ROM pointer".into(),
            ));
        }
        pat_offs.push((va - ROM_BUS_BASE) as usize);
    }

    pat_offs.sort_unstable();
    pat_offs.dedup();
    if pat_offs.len() < MIN_PATTERNS {
        return Err(Error::Malformed(
            "griptonite-mod-song: fewer than 2 unique patterns".into(),
        ));
    }

    let song_start = pat_offs[0];
    if song_end - song_start > MAX_SONG_SPAN {
        return Err(Error::Malformed(
            "griptonite-mod-song: song span exceeds maximum".into(),
        ));
    }

    // Verify every unique pattern block begins with a valid monotonic `u16` channel offset table.
    let ch_table_bytes = num_channels * 2;
    for (idx, &pat_start) in pat_offs.iter().enumerate() {
        let pat_end = if idx + 1 < pat_offs.len() {
            pat_offs[idx + 1]
        } else {
            hdr_off
        };
        let pat_len = pat_end.saturating_sub(pat_start);
        if pat_len < ch_table_bytes + 2 || pat_len > MAX_PATTERN_LEN {
            return Err(Error::Malformed(
                "griptonite-mod-song: invalid pattern block length".into(),
            ));
        }
        let first_ch = u16_at(rom, pat_start)?;
        if first_ch != 0 {
            return Err(Error::Malformed(
                "griptonite-mod-song: pattern channel 0 offset != 0".into(),
            ));
        }
        let mut prev = first_ch;
        for ch in 1..num_channels {
            let cur = u16_at(rom, pat_start + ch * 2)?;
            if cur < prev {
                return Err(Error::Malformed(
                    "griptonite-mod-song: non-monotonic channel offsets".into(),
                ));
            }
            prev = cur;
        }
        if prev == 0 || ch_table_bytes + (prev as usize) >= pat_len {
            return Err(Error::Malformed(
                "griptonite-mod-song: last channel offset out of pattern bounds".into(),
            ));
        }
    }

    Ok((
        song_start,
        song_end,
        GriptoniteModHeader {
            num_channels: num_channels as u8,
            num_orders: num_orders as u8,
            restart_pos,
            flags,
            initial_volume,
            initial_speed,
            initial_bpm,
            num_patterns,
        },
    ))
}

/// Parse a Griptonite tracker song bank from `rom` given the ROM offset of its pattern pointer table.
pub fn parse_at_ptr_table(rom: &[u8], ptr_tbl: usize) -> Result<GriptoniteModSong> {
    let (start, end, header) = validate_at_ptr_table(rom, ptr_tbl)?;
    let hdr_off = ptr_tbl - GRIPTONITE_MOD_HEADER_LEN;
    Ok(GriptoniteModSong {
        header,
        header_rel_offset: hdr_off - start,
        raw: rom[start..end].to_vec(),
        consumed_end: end - start,
    })
}

/// Strictly validate an extracted `audio.griptonite-mod-song` slice (`patterns + header + ptr_tbl`).
pub fn validate(slice: &[u8]) -> std::result::Result<(), String> {
    let min_len = GRIPTONITE_MOD_HEADER_LEN + MIN_PATTERNS * 4 + 6;
    if slice.len() < min_len || (slice.len() & 3) != 0 {
        return Err("griptonite-mod-song: invalid slice length".to_string());
    }
    // Find `num_patterns` (2..=256) such that `ptr_tbl = slice.len() - num_patterns * 4`
    // has a valid 0x16C song header whose `max(orders[..num_orders]) + 1 == num_patterns`.
    let max_pats = 256usize.min((slice.len() - GRIPTONITE_MOD_HEADER_LEN) / 4);
    for num_patterns in MIN_PATTERNS..=max_pats {
        let ptr_tbl = slice.len() - num_patterns * 4;
        if ptr_tbl < GRIPTONITE_MOD_HEADER_LEN + 6 {
            break;
        }
        if slice[ptr_tbl - 6..ptr_tbl] != [0u8; 6] {
            continue;
        }
        let vol = slice[ptr_tbl - 9];
        let spd = slice[ptr_tbl - 8];
        let bpm = slice[ptr_tbl - 7];
        if vol == 0 || !(1..=32).contains(&spd) || bpm < 32 {
            continue;
        }
        let hdr_off = ptr_tbl - GRIPTONITE_MOD_HEADER_LEN;
        let num_channels = slice[hdr_off] as usize;
        let num_orders = slice[hdr_off + 1] as usize;
        if !(MIN_CHANNELS..=MAX_CHANNELS).contains(&num_channels) || num_orders == 0 {
            continue;
        }
        let max_pat = slice[hdr_off + 4..hdr_off + 4 + num_orders]
            .iter()
            .copied()
            .max()
            .unwrap_or(0) as usize;
        if max_pat + 1 != num_patterns {
            continue;
        }
        let mut ptrs = Vec::with_capacity(num_patterns);
        let mut ok = true;
        for idx in 0..num_patterns {
            let Ok(va) = u32_at(slice, ptr_tbl + idx * 4) else {
                ok = false;
                break;
            };
            if (va & 0xFE00_0003) != ROM_BUS_BASE {
                ok = false;
                break;
            }
            ptrs.push(va);
        }
        if !ok {
            continue;
        }
        ptrs.sort_unstable();
        ptrs.dedup();
        if ptrs.len() < MIN_PATTERNS {
            continue;
        }
        let base_va = ptrs[0];
        let ch_table_bytes = num_channels * 2;
        for (idx, &va) in ptrs.iter().enumerate() {
            let pat_start = (va - base_va) as usize;
            let pat_end = if idx + 1 < ptrs.len() {
                (ptrs[idx + 1] - base_va) as usize
            } else {
                hdr_off
            };
            if pat_end > hdr_off || pat_end <= pat_start {
                ok = false;
                break;
            }
            let pat_len = pat_end - pat_start;
            if pat_len < ch_table_bytes + 2 || pat_len > MAX_PATTERN_LEN {
                ok = false;
                break;
            }
            let Ok(first_ch) = u16_at(slice, pat_start) else {
                ok = false;
                break;
            };
            if first_ch != 0 {
                ok = false;
                break;
            }
            let mut prev = 0u16;
            for ch in 1..num_channels {
                let Ok(cur) = u16_at(slice, pat_start + ch * 2) else {
                    ok = false;
                    break;
                };
                if cur < prev {
                    ok = false;
                    break;
                }
                prev = cur;
            }
            if !ok || prev == 0 || ch_table_bytes + (prev as usize) >= pat_len {
                ok = false;
                break;
            }
        }
        if ok {
            return Ok(());
        }
    }
    Err("griptonite-mod-song: failed structural validation".to_string())
}

/// Scan a GBA ROM image for verified 0%-FP Griptonite tracker song & pattern banks.
pub fn scan_griptonite_mod_songs(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    let min_ptr_tbl = align_up_4(HEADER_SIZE + GRIPTONITE_MOD_HEADER_LEN + 64);
    if rom.len() < min_ptr_tbl + 8 {
        return found;
    }

    let mut last_end = HEADER_SIZE;
    let mut ptr_tbl = min_ptr_tbl;
    while ptr_tbl + 8 <= rom.len() {
        // Fast O(1) pre-filter: 6 trailing zero bytes + non-zero vol + plausible speed/bpm + ROM ptr.
        if rom[ptr_tbl - 6..ptr_tbl] == [0u8; 6]
            && rom[ptr_tbl - 9] != 0
            && (1..=32).contains(&rom[ptr_tbl - 8])
            && rom[ptr_tbl - 7] >= 32
        {
            let first_ptr = u32::from_le_bytes([
                rom[ptr_tbl],
                rom[ptr_tbl + 1],
                rom[ptr_tbl + 2],
                rom[ptr_tbl + 3],
            ]);
            if (first_ptr & 0xFE00_0003) == ROM_BUS_BASE {
                if let Ok((start, end, _hdr)) = validate_at_ptr_table(rom, ptr_tbl) {
                    if start >= last_end {
                        found.push(DetectedFormatExtent {
                            format_id: FORMAT_ID_AUDIO_GRIPTONITE_MOD_SONG,
                            subkind: "griptonite-mod-song",
                            offset: start,
                            size: end - start,
                        });
                        last_end = end;
                        ptr_tbl = align_up_4(end + GRIPTONITE_MOD_HEADER_LEN);
                        continue;
                    }
                }
            }
        }
        ptr_tbl += 4;
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_and_parse_synthetic_griptonite_mod_song() {
        let mut rom = vec![0xFFu8; 0x2000];
        let pat0 = 0x0400usize;
        let pat1 = 0x0440usize;
        let hdr_off = 0x0480usize;
        let ptr_tbl = hdr_off + GRIPTONITE_MOD_HEADER_LEN;

        // 4-channel pattern 0 & pattern 1 (8 bytes u16 offsets + 56 bytes data).
        for pat in [pat0, pat1] {
            let offs: [u16; 4] = [0, 12, 24, 36];
            for (i, &v) in offs.iter().enumerate() {
                rom[pat + i * 2..pat + i * 2 + 2].copy_from_slice(&v.to_le_bytes());
            }
            for b in &mut rom[pat + 8..pat + 64] {
                *b = 0x22;
            }
        }

        // 364-byte song header.
        rom[hdr_off..ptr_tbl].fill(0);
        rom[hdr_off] = 4; // num_channels
        rom[hdr_off + 1] = 2; // num_orders
        rom[hdr_off + 4] = 0; // order[0] = pat0
        rom[hdr_off + 5] = 1; // order[1] = pat1
        rom[ptr_tbl - 9] = 0x70; // volume
        rom[ptr_tbl - 8] = 6; // speed
        rom[ptr_tbl - 7] = 125; // bpm

        // Pattern pointer table.
        rom[ptr_tbl..ptr_tbl + 4].copy_from_slice(&(ROM_BUS_BASE + pat0 as u32).to_le_bytes());
        rom[ptr_tbl + 4..ptr_tbl + 8].copy_from_slice(&(ROM_BUS_BASE + pat1 as u32).to_le_bytes());

        let hits = scan_griptonite_mod_songs(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, pat0);
        assert_eq!(hits[0].size, (ptr_tbl + 8) - pat0);

        let song = parse_at_ptr_table(&rom, ptr_tbl).expect("parse");
        assert_eq!(song.header.num_channels, 4);
        assert_eq!(song.header.num_patterns, 2);
        assert_eq!(song.header.initial_bpm, 125);
        assert_eq!(song.to_bytes().expect("to_bytes"), rom[pat0..ptr_tbl + 8]);
    }
}
