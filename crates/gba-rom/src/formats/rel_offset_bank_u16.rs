//! Self-Sized 2-Byte-Aligned Relative-Offset Archive parser, validator, symmetric writer,
//! and 0%-FP ROM scanner (`studio.rel-offset-bank-u16`).
//!
//! ## Ghidra Verification
//! Verified from retail GBA decompilations:
//! - *Sakura Momoko no UkiUki Carnival* (`ACLJ-r0-9c5e...`): `FUN_08004018` resolves
//!   `*(int *)(param_1 * 4 + _DAT_08004050) + _DAT_08004050` across 20+ script/dialogue banks
//!   with 2-byte-aligned payload offsets (`0x234, 0x242, 0x30c, 0x392, ...`).
//! - Also verified across *BB Ball* (`A8LJ`), *Summon Night: Craft Sword Monogatari 3* (`B3CJ`),
//!   *Tactics Ogre: The Knight of Lodis* (`ATOE`), and *CT Special Forces 2 & 3* (`A9CE`/`BC3P`).
//!
//! ## Binary Layout (little-endian, 4-byte aligned at `base`)
//! - `N` contiguous `u32` base-relative offsets (`20 <= N <= 16_384`), where:
//!   - `offs[0] == 4 * N` (payload 0 immediately follows the offset table).
//!   - Every `offs[k]` is **2-byte aligned** (`(offs[k] & 1) == 0`), monotonically non-decreasing,
//!     `<= slice.len()`, and `offs[k] - offs[k - 1] <= 4 MiB`.
//!   - At least one `offs[k]` has `(offs[k] & 3) == 2` (100% disjoint from `studio.rel-offset-bank`).
//!   - At least 75% of consecutive pairs strictly increase, with `>= 4` distinct non-zero strides.
//!   - Rejects packed `(u16, u16)` coordinate tables (`>= 1/3` transitions with `step >= 0xF000`
//!     and `(cur & 0xFFFF) < 0x1000`) and synthetic arithmetic/quadratic/power-of-2 LUTs.
//! - Conservative bank extent is `0..offs[N - 1]`.

use formatkit_core::{u32_at, Error, Result};

use super::rel_offset_bank::is_synthetic_lut_sequence;
use super::{DetectedFormatExtent, FORMAT_ID_REL_OFFSET_BANK_U16};

/// Minimum number of `u32` offset entries in a valid 2-byte-aligned self-sized bank.
pub const MIN_ENTRIES: usize = 20;
/// Maximum number of `u32` offset entries in a valid bank.
pub const MAX_ENTRIES: usize = 16_384;
/// Maximum byte stride between two consecutive entries (`4 MiB`).
pub const MAX_ENTRY_STRIDE: usize = 0x0040_0000;
/// Minimum payload span (`offs[N - 1] - offs[0]`) emitted by the ROM scanner (`16 KiB`).
pub const MIN_SCAN_PAYLOAD_SPAN: usize = 16_384;

/// Parsed self-sized 2-byte-aligned relative-offset archive (`studio.rel-offset-bank-u16`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelOffsetBankU16 {
    /// Base-relative 2-byte-aligned byte offsets (`offs[0] == 4 * offs.len()`).
    pub offsets: Vec<u32>,
    /// Raw verbatim bank bytes (`0..consumed_end`) for byte-identical repacking.
    pub raw: Vec<u8>,
    /// Exact conservative byte length (`offsets[offsets.len() - 1]`).
    pub consumed_end: usize,
}

impl RelOffsetBankU16 {
    /// Exact consumed byte length of this bank.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Number of offset slots in the header table.
    #[must_use]
    pub const fn entry_count(&self) -> usize {
        self.offsets.len()
    }

    /// Borrow the raw payload slice for entry `index` (`0..entry_count() - 1`).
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

pub(crate) fn is_packed_u16_table(offsets: &[u32]) -> bool {
    if offsets.len() < 4 {
        return false;
    }
    let transitions = offsets.len() - 1;
    let mut hi_jumps = 0usize;
    for w in offsets.windows(2) {
        let step = w[1].saturating_sub(w[0]);
        if step >= 0xF000 && (w[1] & 0xFFFF) < 0x1000 {
            hi_jumps += 1;
        }
    }
    hi_jumps * 3 >= transitions
}

fn validate_at(slice: &[u8], min_span: usize) -> Option<(Vec<u32>, usize)> {
    if slice.len() < MIN_ENTRIES * 4 {
        return None;
    }
    let off0 = u32_at(slice, 0).ok()? as usize;
    if (off0 & 3) != 0 {
        return None;
    }
    let n = off0 / 4;
    if !(MIN_ENTRIES..=MAX_ENTRIES).contains(&n) || off0 >= slice.len() {
        return None;
    }

    let mut offsets = Vec::with_capacity(n);
    let mut prev = off0;
    offsets.push(off0 as u32);

    let mut has_odd_halfword = false;
    let mut strict_increases = 0usize;
    let mut non_zero_steps = Vec::with_capacity(n.min(16));

    for k in 1..n {
        let cur = u32_at(slice, k * 4).ok()? as usize;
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

    // Must be strictly disjoint from 4-byte-aligned `studio.rel-offset-bank`.
    if !has_odd_halfword {
        return None;
    }

    let payload_span = prev.checked_sub(off0)?;
    if payload_span < min_span {
        return None;
    }
    if strict_increases * 4 < (n - 1) * 3 {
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

    Some((offsets, prev))
}

/// Parse a self-sized 2-byte-aligned relative-offset bank from the start of `slice`.
pub fn parse(slice: &[u8]) -> Result<RelOffsetBankU16> {
    let (offsets, consumed_end) = validate_at(slice, 64).ok_or(Error::InvalidField {
        what: "studio.rel-offset-bank-u16 offset table",
        value: slice.len() as u64,
    })?;
    Ok(RelOffsetBankU16 {
        offsets,
        raw: slice[..consumed_end].to_vec(),
        consumed_end,
    })
}

/// Fast-path probe returning `true` when `slice` begins with a valid 2-byte-aligned bank.
#[must_use]
pub fn is_rel_offset_bank_u16(slice: &[u8]) -> bool {
    validate_at(slice, 64).is_some()
}

/// Scan a GBA ROM for self-sized 2-byte-aligned relative-offset archives (`0%` FP).
#[must_use]
pub fn scan_rel_offset_banks_u16(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    let min_len = MIN_ENTRIES * 4;
    if rom.len() < min_len + MIN_SCAN_PAYLOAD_SPAN {
        return found;
    }

    let mut off = 0usize;
    let limit = rom.len() - min_len;
    while off <= limit {
        let off0 = u32::from_le_bytes([rom[off], rom[off + 1], rom[off + 2], rom[off + 3]]) as usize;
        if (off0 & 3) == 0 && (MIN_ENTRIES * 4..=MAX_ENTRIES * 4).contains(&off0) {
            if let Some((_, consumed_end)) = validate_at(&rom[off..], MIN_SCAN_PAYLOAD_SPAN) {
                found.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_REL_OFFSET_BANK_U16,
                    subkind: "rel-offset-bank-u16",
                    offset: off,
                    size: consumed_end,
                });
                off = (off + consumed_end + 3) & !3;
                continue;
            }
        }
        off += 4;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_bank_u16(sizes: &[usize]) -> Vec<u8> {
        let n = sizes.len();
        let off0 = n * 4;
        let mut out = Vec::new();
        let mut cursor = off0;
        for &sz in sizes {
            out.extend_from_slice(&(cursor as u32).to_le_bytes());
            cursor += sz;
        }
        for (idx, &sz) in sizes.iter().enumerate() {
            if idx + 1 < n {
                out.extend(std::iter::repeat_n((idx as u8).wrapping_mul(13).wrapping_add(1), sz));
            }
        }
        out
    }

    #[test]
    fn parse_roundtrip_and_scan_u16_bank() {
        let sizes = [
            0x202, 0x31E, 0x456, 0x1A2, 0x604, 0x2CE, 0x510, 0x382, 0x246, 0x4B0, 0x31A, 0x552,
            0x1F4, 0x40A, 0x286, 0x392, 0x504, 0x2D6, 0x33A, 0x412, 0x294,
        ];
        let blob = build_bank_u16(&sizes);
        let parsed = parse(&blob).expect("u16 rel-offset bank parses");
        assert_eq!(parsed.entry_count(), sizes.len());
        assert_eq!(parsed.consumed_end(), blob.len());
        assert_eq!(parsed.entry_bytes(0).unwrap().len(), 0x202);
        assert_eq!(parsed.to_bytes().unwrap(), blob);

        let mut rom = vec![0xFFu8; 0x80];
        rom.extend_from_slice(&blob);
        rom.extend_from_slice(&[0xFFu8; 0x80]);
        let hits = scan_rel_offset_banks_u16(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, 0x80);
        assert_eq!(hits[0].size, blob.len());
        assert_eq!(hits[0].format_id, FORMAT_ID_REL_OFFSET_BANK_U16);
    }

    #[test]
    fn rejects_all_4byte_aligned_bank_and_packed_u16_coords() {
        // Pure 4-byte-aligned bank belongs to `studio.rel-offset-bank`, not `-u16`.
        let sizes4 = [
            0x200, 0x320, 0x450, 0x1A0, 0x600, 0x2C0, 0x510, 0x380, 0x240, 0x4B0, 0x310, 0x550,
            0x1F0, 0x400, 0x280, 0x390, 0x500, 0x2D0, 0x330, 0x410, 0x290,
        ];
        let blob4 = build_bank_u16(&sizes4);
        assert!(parse(&blob4).is_err());

        // Packed (u16, u16) coordinate table must be rejected.
        let mut fake = Vec::new();
        fake.extend_from_slice(&80u32.to_le_bytes());
        for k in 1u32..20 {
            fake.extend_from_slice(&((k << 16) | (k * 2)).to_le_bytes());
        }
        fake.resize(0x200000, 0);
        assert!(parse(&fake).is_err());
    }
}
