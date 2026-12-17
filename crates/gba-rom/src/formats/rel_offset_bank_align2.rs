//! 2-Byte-Aligned & Small-Count Self-Sized Relative-Offset Archive parser, structural validator,
//! symmetric writer, and 0%-FP ROM scanner (`studio.rel-offset-bank-align2`).
//!
//! Complements `studio.rel-offset-bank` (which requires `N >= 20`, 4-byte alignment, and
//! `>= 16 KiB` span) with two clean, disjoint, self-sized relative-offset archive layouts:
//! 1. **2-byte-aligned banks** (`N >= 16`, `offs[0] == 4 * N`, every offset 2-byte aligned with
//!    at least one odd-halfword offset, `>= 75%` strictly increasing, `>= 8 KiB` payload span;
//!    e.g. *Hamster Monogatari 3EX 4 Special* `BHSJ`, *BIVP*).
//! 2. **Small-count 4-byte-aligned banks** (`8 <= N < 20`, `offs[0] == 4 * N`, every offset
//!    4-byte aligned, `>= 75%` strictly increasing, `>= 4 KiB` payload span; e.g. *Broken Sword*
//!    `ABJE`, *Super Robot Taisen OG* `AOGE`).
//!
//! Applies strict anti-LUT (`is_synthetic_lut_sequence` on both `offs[0..]` and `offs[1..]`)
//! and anti-16-bit-tilemap (`hi16`/`lo16` monotonicity) guards so sequential GBA screenblock
//! tilemaps (`0x0001_0000, 0x0003_0002, ...`) and arithmetic tables incur `0` false positives.

#![forbid(unsafe_code)]

use formatkit_core::{u32_at, Error, Result};

use super::rel_offset_bank::is_synthetic_lut_sequence;
use super::{DetectedFormatExtent, FORMAT_ID_REL_OFFSET_BANK_ALIGN2};
use crate::{HEADER_SIZE, MAX_ROM_SIZE};

/// Minimum entry count for small-count 4-byte-aligned banks.
pub const MIN_SMALL_ENTRIES: usize = 8;
/// Exclusive upper bound for small-count 4-byte-aligned banks (`studio.rel-offset-bank` owns `>= 20`).
pub const MAX_SMALL_ENTRIES: usize = 20;
/// Minimum entry count for 2-byte-aligned banks.
pub const MIN_ALIGN2_ENTRIES: usize = 16;
/// Maximum entry count.
pub const MAX_ENTRIES: usize = 16_384;
/// Maximum byte stride between two consecutive entries (`512 KiB`).
pub const MAX_ENTRY_STRIDE: usize = 512 * 1024;
/// Minimum payload span for small-count 4-byte-aligned banks (`4 KiB`).
pub const MIN_SMALL_PAYLOAD_SPAN: usize = 4_096;
/// Minimum payload span for 2-byte-aligned banks (`8 KiB`).
pub const MIN_ALIGN2_PAYLOAD_SPAN: usize = 8_192;

/// Parsed 2-byte-aligned or small-count self-sized relative-offset archive
/// (`studio.rel-offset-bank-align2`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelOffsetBankAlign2 {
    /// Base-relative byte offsets (`offs[0] == 4 * offs.len()`).
    pub offsets: Vec<u32>,
    /// Verbatim bank bytes (`0..consumed_end`) for exact byte-identical repacking.
    pub raw: Vec<u8>,
    /// Exact conservative byte length (`offsets[offsets.len() - 1]`).
    pub consumed_end: usize,
}

impl RelOffsetBankAlign2 {
    /// Exact consumed byte length of this bank.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Serialize this bank back to its exact original bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Reject 16-bit screenblock tilemaps or packed `(u16, u16)` monotonic tables misread as `u32`
/// offsets (e.g. `[0xd0, 0x0001_0000, 0x0003_0002, 0x0005_0004, ...]`).
fn is_packed_u16_tilemap(offs: &[u32]) -> bool {
    if offs.len() < 4 {
        return false;
    }
    for sub in [offs, &offs[1..]] {
        if sub.len() < 4 {
            continue;
        }
        let mut hi_non_dec = true;
        let mut lo_small_inc = true;
        for w in sub.windows(2) {
            let h0 = w[0] >> 16;
            let h1 = w[1] >> 16;
            let l0 = w[0] & 0xFFFF;
            let l1 = w[1] & 0xFFFF;
            if h1 < h0 {
                hi_non_dec = false;
                break;
            }
            if l1 < l0 || l1 - l0 > 16 {
                lo_small_inc = false;
            }
        }
        let h_span = (sub[sub.len() - 1] >> 16).saturating_sub(sub[0] >> 16);
        if hi_non_dec && lo_small_inc && h_span >= 2 {
            return true;
        }
    }
    false
}

fn looks_like_code_region(slice: &[u8]) -> bool {
    if slice.len() < 64 {
        return false;
    }
    let sample_len = slice.len().min(4096);
    let sample = &slice[..sample_len];
    let mut prologues = 0usize;
    let mut i = 0usize;
    while i + 2 <= sample.len() {
        let lo = sample[i];
        let hi = sample[i + 1];
        if (hi == 0xB5 && (lo & 0xF0) != 0)
            || (i + 4 <= sample.len()
                && sample[i + 3] == 0xE9
                && sample[i + 2] == 0x2D
                && (sample[i + 1] & 0x40) != 0)
        {
            prologues += 1;
        }
        i += 2;
    }
    prologues * 1024 >= sample_len * 4
}

fn validate_at(slice: &[u8]) -> Option<(Vec<u32>, usize, bool)> {
    if slice.len() < MIN_SMALL_ENTRIES * 4 + MIN_SMALL_PAYLOAD_SPAN {
        return None;
    }
    let off0 = u32_at(slice, 0).ok()? as usize;
    if !off0.is_multiple_of(4) {
        return None;
    }
    let n = off0 / 4;
    if !(MIN_SMALL_ENTRIES..=MAX_ENTRIES).contains(&n) || off0 >= slice.len() {
        return None;
    }

    let mut offsets = Vec::with_capacity(n);
    offsets.push(off0 as u32);
    let mut prev = off0;
    let mut strict_inc = 0usize;
    let mut all_align4 = true;

    for k in 1..n {
        let v = u32_at(slice, k * 4).ok()? as usize;
        if (v & 1) != 0 || v < prev || v > slice.len() || v - prev > MAX_ENTRY_STRIDE {
            return None;
        }
        if (v & 3) != 0 {
            all_align4 = false;
        }
        if v > prev {
            strict_inc += 1;
        }
        offsets.push(v as u32);
        prev = v;
    }

    if strict_inc * 4 < (n - 1) * 3 {
        return None;
    }
    if is_synthetic_lut_sequence(&offsets)
        || (offsets.len() >= 5 && is_synthetic_lut_sequence(&offsets[1..]))
        || is_packed_u16_tilemap(&offsets)
    {
        return None;
    }

    let payload_span = prev.saturating_sub(off0);
    if all_align4 {
        // Disjoint from studio.rel-offset-bank (which owns N >= 20, span >= 16 KiB)
        if !(MIN_SMALL_ENTRIES..MAX_SMALL_ENTRIES).contains(&n)
            || payload_span < MIN_SMALL_PAYLOAD_SPAN
        {
            return None;
        }
        Some((offsets, prev, false))
    } else {
        if n < MIN_ALIGN2_ENTRIES || payload_span < MIN_ALIGN2_PAYLOAD_SPAN {
            return None;
        }
        Some((offsets, prev, true))
    }
}

/// Parse and structurally validate a [`RelOffsetBankAlign2`] starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<RelOffsetBankAlign2> {
    let (offsets, consumed_end, _) = validate_at(slice).ok_or(Error::InvalidField {
        what: "rel_offset_bank_align2",
        value: slice.len() as u64,
    })?;
    Ok(RelOffsetBankAlign2 {
        offsets,
        raw: slice[..consumed_end].to_vec(),
        consumed_end,
    })
}

/// Scan a GBA ROM image for verified 2-byte-aligned and small-count self-sized relative-offset
/// archives (`studio.rel-offset-bank-align2`).
pub fn scan_rel_offset_banks_align2(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let rom_len = rom.len().min(MAX_ROM_SIZE);
    if rom_len < HEADER_SIZE + MIN_SMALL_ENTRIES * 4 + MIN_SMALL_PAYLOAD_SPAN {
        return Vec::new();
    }

    let mut out = Vec::new();
    let mut off = HEADER_SIZE;
    let limit = rom_len - MIN_SMALL_ENTRIES * 4;

    while off < limit {
        let w0 = u32::from_le_bytes([rom[off], rom[off + 1], rom[off + 2], rom[off + 3]]) as usize;
        if (MIN_SMALL_ENTRIES * 4..=MAX_ENTRIES * 4).contains(&w0) && (w0 & 3) == 0 {
            if let Some((_, sz, is_align2)) = validate_at(&rom[off..rom_len]) {
                if !looks_like_code_region(&rom[off..off + sz]) {
                    out.push(DetectedFormatExtent {
                        offset: off,
                        size: sz,
                        format_id: FORMAT_ID_REL_OFFSET_BANK_ALIGN2,
                        subkind: if is_align2 {
                            "rel_offset_bank_align2"
                        } else {
                            "rel_offset_bank_small"
                        },
                    });
                    off += (sz + 3) & !3;
                    continue;
                }
            }
        }
        off += 4;
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_scans_align2_relative_offset_bank() {
        let mut rom = vec![0u8; 0x200];
        let base = rom.len();
        let strides: [u32; 16] = [
            514, 770, 642, 1026, 522, 802, 602, 902, 518, 766, 638, 1022, 526, 798, 598, 898,
        ];
        let n = strides.len() + 1;
        let mut cur = (n * 4) as u32;
        rom.extend_from_slice(&cur.to_le_bytes());
        for &s in &strides {
            cur += s;
            rom.extend_from_slice(&cur.to_le_bytes());
        }
        let pay_len: usize = strides.iter().map(|&s| s as usize).sum();
        for i in 0..pay_len {
            rom.push(((i * 41) ^ 0x6D) as u8);
        }
        let end = rom.len();
        rom.extend_from_slice(&[0xFF; 64]);

        let hits = scan_rel_offset_banks_align2(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, base);
        assert_eq!(hits[0].size, end - base);
        assert_eq!(hits[0].subkind, "rel_offset_bank_align2");

        let parsed = parse(&rom[base..end]).expect("should parse");
        assert_eq!(parsed.offsets.len(), n);
        assert_eq!(parsed.to_bytes().unwrap(), rom[base..end]);
    }

    #[test]
    fn rejects_packed_u16_tilemap_sequence() {
        let mut rom = vec![0u8; 0x200];
        let base = rom.len();
        // Classic false-positive shape: 0x60 followed by 0x0001_0000, 0x0003_0002, ...
        rom.extend_from_slice(&0x60u32.to_le_bytes());
        for i in 0..23u32 {
            let val = ((2 * i + 1) << 16) | (2 * i);
            rom.extend_from_slice(&val.to_le_bytes());
        }
        rom.resize(base + 0x0030_0000, 0x11);
        assert!(scan_rel_offset_banks_align2(&rom).is_empty());
    }
}
