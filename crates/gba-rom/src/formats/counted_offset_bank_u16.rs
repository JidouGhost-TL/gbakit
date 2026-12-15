//! Count-Prefixed 2-Byte-Aligned Relative-Offset Archive parser, validator, symmetric writer,
//! and 0%-FP ROM scanner (`studio.counted-offset-bank-u16`).
//!
//! ## Ghidra Verification
//! Verified from retail Light & Shadow Productions (LSP) GBA titles in `comm-003`:
//! - *CT Special Forces 2: Back in the Trenches* (`A9CE-r0-f568...`): 7 banks (`0.67 MiB`, e.g.
//!   `@0x0688EB0`, `count = 0x483`, `offs[0] = 0x1210 = 4 + 4 * 0x483`, 2-byte-aligned entries
//!   `0x1210, 0x121c, 0x125e, 0x12a0, 0x12de, ...`).
//! - *CT Special Forces 3: Bioterror* (`BC3P-r0-fb90...`): 6 banks (`0.45 MiB`).
//!
//! ## Binary Layout (little-endian, 4-byte aligned at `base`)
//! - `+0x00`: `count: u32` (`16 <= count <= 16_384`).
//! - `+0x04`: `table_len` contiguous `u32` base-relative offsets:
//!   - **No-sentinel variant**: `offs[0] == 4 + 4 * count`, `table_len = count`.
//!   - **End-sentinel variant**: `offs[0] == 8 + 4 * count`, `table_len = count + 1`.
//! - Every `offs[k]` is **2-byte aligned** (`(offs[k] & 1) == 0`), monotonically non-decreasing,
//!   `<= slice.len()`, and `offs[k] - offs[k - 1] <= 4 MiB`.
//! - At least one `offs[k]` has `(offs[k] & 3) == 2` (100% disjoint from
//!   `studio.counted-offset-bank`).
//! - Conservative bank extent is `0..offs[table_len - 1]`.

use formatkit_core::{u32_at, Error, Result};

use super::rel_offset_bank::is_synthetic_lut_sequence;
use super::rel_offset_bank_u16::is_packed_u16_table;
use super::{DetectedFormatExtent, FORMAT_ID_COUNTED_OFFSET_BANK_U16};

/// Minimum entry count in a valid 2-byte-aligned count-prefixed relative-offset archive.
pub const MIN_ENTRIES: usize = 16;
/// Maximum entry count in a valid archive.
pub const MAX_ENTRIES: usize = 16_384;
/// Maximum byte stride between two consecutive entries (`4 MiB`).
pub const MAX_ENTRY_STRIDE: usize = 0x0040_0000;
/// Minimum payload span emitted by the ROM scanner (`16 KiB`).
pub const MIN_SCAN_PAYLOAD_SPAN: usize = 16_384;

/// Parsed count-prefixed 2-byte-aligned relative-offset archive (`studio.counted-offset-bank-u16`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CountedOffsetBankU16 {
    /// Declared entry count from the 4-byte header word.
    pub count: u32,
    /// Whether the offset table includes an explicit trailing end-sentinel offset (`count + 1`).
    pub has_end_sentinel: bool,
    /// Base-relative 2-byte-aligned byte offsets (`len == count` or `count + 1`).
    pub offsets: Vec<u32>,
    /// Raw verbatim bank bytes (`0..consumed_end`) for byte-identical repacking.
    pub raw: Vec<u8>,
    /// Exact consumed byte length (`offsets[offsets.len() - 1]`).
    pub consumed_end: usize,
}

impl CountedOffsetBankU16 {
    /// Exact consumed byte length of this bank.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Borrow the raw payload slice for entry `index`.
    #[must_use]
    pub fn entry_bytes(&self, index: usize) -> Option<&[u8]> {
        let start = *self.offsets.get(index)? as usize;
        let end = *self.offsets.get(index + 1)? as usize;
        if end < start {
            return None;
        }
        self.raw.get(start..end)
    }

    /// Serialize this bank back to its exact original bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

fn validate_at(slice: &[u8], min_span: usize) -> Option<(u32, bool, Vec<u32>, usize)> {
    if slice.len() < 4 + MIN_ENTRIES * 4 {
        return None;
    }
    let count = u32_at(slice, 0).ok()? as usize;
    if !(MIN_ENTRIES..=MAX_ENTRIES).contains(&count) {
        return None;
    }

    let off0 = u32_at(slice, 4).ok()? as usize;
    let no_sentinel_off0 = 4 + 4 * count;
    let sentinel_off0 = 8 + 4 * count;
    let (has_end_sentinel, table_len) = if off0 == no_sentinel_off0 {
        (false, count)
    } else if off0 == sentinel_off0 {
        (true, count + 1)
    } else {
        return None;
    };

    if off0 >= slice.len() || 4 + table_len * 4 > slice.len() {
        return None;
    }

    let mut offsets = Vec::with_capacity(table_len);
    let mut prev = off0;
    offsets.push(off0 as u32);

    let mut has_odd_halfword = false;
    let mut strict_increases = 0usize;
    let mut non_zero_steps = Vec::with_capacity(table_len.min(16));

    for k in 1..table_len {
        let cur = u32_at(slice, 4 + k * 4).ok()? as usize;
        if cur < prev || (cur & 1) != 0 || cur > slice.len() {
            return None;
        }
        if (cur & 3) == 2 {
            has_odd_halfword = true;
        }
        let step = cur - prev;
        if step > MAX_ENTRY_STRIDE {
            return None;
        }
        if step > 0 {
            strict_increases += 1;
            if non_zero_steps.len() < 16 {
                non_zero_steps.push(step);
            }
        }
        offsets.push(cur as u32);
        prev = cur;
    }

    // Must be strictly disjoint from 4-byte-aligned `studio.counted-offset-bank`.
    if !has_odd_halfword {
        return None;
    }

    let payload_span = prev.checked_sub(off0)?;
    if payload_span < min_span {
        return None;
    }
    if strict_increases * 4 < (table_len - 1) * 3 {
        return None;
    }
    if is_packed_u16_table(&offsets) || is_synthetic_lut_sequence(&offsets) {
        return None;
    }

    let mut uniq = non_zero_steps;
    uniq.sort_unstable();
    uniq.dedup();
    if uniq.len() < 4 {
        return None;
    }

    Some((count as u32, has_end_sentinel, offsets, prev))
}

/// Parse a count-prefixed 2-byte-aligned relative-offset archive from the start of `slice`.
pub fn parse(slice: &[u8]) -> Result<CountedOffsetBankU16> {
    let (count, has_end_sentinel, offsets, consumed_end) =
        validate_at(slice, 64).ok_or(Error::InvalidField {
            what: "studio.counted-offset-bank-u16 header or offset table",
            value: slice.len() as u64,
        })?;
    Ok(CountedOffsetBankU16 {
        count,
        has_end_sentinel,
        offsets,
        raw: slice[..consumed_end].to_vec(),
        consumed_end,
    })
}

/// Fast-path probe returning `true` when `slice` begins with a valid 2-byte-aligned counted bank.
#[must_use]
pub fn is_counted_offset_bank_u16(slice: &[u8]) -> bool {
    validate_at(slice, 64).is_some()
}

/// Scan a GBA ROM for count-prefixed 2-byte-aligned relative-offset archives (`0%` FP).
#[must_use]
pub fn scan_counted_offset_banks_u16(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    let min_len = 4 + MIN_ENTRIES * 4;
    if rom.len() < min_len + MIN_SCAN_PAYLOAD_SPAN {
        return found;
    }

    let mut off = 0usize;
    let limit = rom.len() - min_len;
    while off <= limit {
        let count = u32::from_le_bytes([rom[off], rom[off + 1], rom[off + 2], rom[off + 3]]) as usize;
        if (MIN_ENTRIES..=MAX_ENTRIES).contains(&count) {
            let off0 = u32::from_le_bytes([rom[off + 4], rom[off + 5], rom[off + 6], rom[off + 7]])
                as usize;
            if off0 == 4 + 4 * count || off0 == 8 + 4 * count {
                if let Some((_, _, _, consumed_end)) =
                    validate_at(&rom[off..], MIN_SCAN_PAYLOAD_SPAN)
                {
                    found.push(DetectedFormatExtent {
                        format_id: FORMAT_ID_COUNTED_OFFSET_BANK_U16,
                        subkind: "counted-offset-bank-u16",
                        offset: off,
                        size: consumed_end,
                    });
                    off = (off + consumed_end + 3) & !3;
                    continue;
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

    fn build_counted_u16(sizes: &[usize], with_sentinel: bool) -> Vec<u8> {
        let count = sizes.len();
        let table_len = if with_sentinel { count + 1 } else { count };
        let off0 = 4 + table_len * 4;
        let mut out = Vec::new();
        out.extend_from_slice(&(count as u32).to_le_bytes());
        let mut cursor = off0;
        for &sz in sizes {
            out.extend_from_slice(&(cursor as u32).to_le_bytes());
            cursor += sz;
        }
        if with_sentinel {
            out.extend_from_slice(&(cursor as u32).to_le_bytes());
        }
        for (idx, &sz) in sizes.iter().enumerate() {
            if with_sentinel || idx + 1 < count {
                out.extend(std::iter::repeat_n((idx as u8).wrapping_mul(19).wrapping_add(5), sz));
            }
        }
        out
    }

    #[test]
    fn parse_roundtrip_and_scan_counted_u16() {
        let sizes = [
            0x302, 0x41E, 0x526, 0x212, 0x604, 0x3CE, 0x450, 0x282, 0x346, 0x5B0, 0x21A, 0x652,
            0x3F4, 0x50A, 0x486, 0x292, 0x504,
        ];
        let blob = build_counted_u16(&sizes, true);
        let parsed = parse(&blob).expect("counted u16 bank parses");
        assert_eq!(parsed.count, sizes.len() as u32);
        assert!(parsed.has_end_sentinel);
        assert_eq!(parsed.consumed_end(), blob.len());
        assert_eq!(parsed.entry_bytes(0).unwrap().len(), 0x302);
        assert_eq!(parsed.to_bytes().unwrap(), blob);

        let mut rom = vec![0xFFu8; 0x80];
        rom.extend_from_slice(&blob);
        rom.extend_from_slice(&[0xFFu8; 0x80]);
        let hits = scan_counted_offset_banks_u16(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, 0x80);
        assert_eq!(hits[0].size, blob.len());
        assert_eq!(hits[0].format_id, FORMAT_ID_COUNTED_OFFSET_BANK_U16);
    }

    #[test]
    fn rejects_all_4byte_aligned_counted_bank() {
        let sizes4 = [
            0x300, 0x420, 0x520, 0x210, 0x600, 0x3C0, 0x450, 0x280, 0x340, 0x5B0, 0x210, 0x650,
            0x3F0, 0x500, 0x480, 0x290, 0x500,
        ];
        let blob4 = build_counted_u16(&sizes4, true);
        assert!(parse(&blob4).is_err());
    }
}
