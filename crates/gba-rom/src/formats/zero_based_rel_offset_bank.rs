//! Zero-Based Uncounted Relative-Offset Archive parser, validator,
//! symmetric writer, and 0%-FP ROM scanner (`studio.zero-based-rel-offset-bank`).
//!
//! ## Binary Layout (little-endian, 4-byte aligned at `table_start`)
//! - No leading count word: starts directly with `offs[0] == 0 < offs[1] <= ... <= offs[N - 1]`.
//! - `N` (`12 <= N <= 16_384`) is inferred as the maximal contiguous run of 4-byte-aligned,
//!   monotonically non-decreasing `u32` offsets with `offs[k] - offs[k - 1] <= 4 MiB`.
//! - Payload starts immediately at `table_end = table_start + N * 4`, with conservative bank
//!   extent `0..N * 4 + offs[N - 1]`.
//!
//! ## Zero-FP Invariants
//! - `N >= 12`, `>= 75%` strictly increasing transitions, payload span `>= 8 KiB` (scanner).
//! - Rejects powers-of-2 bitmask tables, quadratic LUTs, 16-bit tilemap ramps,
//!   constant-stride arithmetic LUTs (e.g. XP/score tables), trivial `0x00`/`0xFF` payloads,
//!   and ARM/Thumb code prologues / `BX rN` call-via stubs.

use formatkit_core::{u32_at, Error, Result};

use super::rel_offset_bank::{
    has_arm_thumb_code_prologues, is_constant_stride_lut, is_synthetic_lut_sequence,
    is_u16_ramp_table, payload_is_non_trivial,
};
use super::{DetectedFormatExtent, FORMAT_ID_ZERO_BASED_REL_OFFSET_BANK};

/// Minimum number of `u32` offset entries in a zero-based uncounted offset bank.
pub const MIN_ENTRIES: usize = 12;
/// Maximum number of `u32` offset entries in a zero-based uncounted offset bank.
pub const MAX_ENTRIES: usize = 16_384;
/// Maximum byte stride between two consecutive entries (`4 MiB`).
pub const MAX_ENTRY_STRIDE: usize = 0x0040_0000;
/// Minimum payload span emitted by the ROM scanner (`8 KiB`).
pub const MIN_SCAN_PAYLOAD_SPAN: usize = 8_192;

/// Parsed zero-based uncounted relative-offset archive (`studio.zero-based-rel-offset-bank`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZeroBasedRelOffsetBank {
    /// Table-end-relative byte offsets (`offsets[0] == 0`).
    pub offsets: Vec<u32>,
    /// Raw verbatim bytes (`0..consumed_end`) for byte-identical repacking.
    pub raw: Vec<u8>,
    /// Exact conservative byte length (`offsets.len() * 4 + offsets[offsets.len() - 1]`).
    pub consumed_end: usize,
}

impl ZeroBasedRelOffsetBank {
    /// Exact consumed byte length of this bank.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Number of offset slots in the table.
    #[must_use]
    pub const fn entry_count(&self) -> usize {
        self.offsets.len()
    }

    /// Borrow the raw payload slice for entry `index` (`0..entry_count() - 1`).
    #[must_use]
    pub fn entry_bytes(&self, index: usize) -> Option<&[u8]> {
        let tbl_end = self.offsets.len() * 4;
        let start = tbl_end.checked_add(*self.offsets.get(index)? as usize)?;
        let end = tbl_end.checked_add(*self.offsets.get(index + 1)? as usize)?;
        if end < start {
            return None;
        }
        self.raw.get(start..end)
    }

    /// Serialize back to exact original bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

fn validate_at(slice: &[u8], min_span: usize) -> Option<(Vec<u32>, usize)> {
    if slice.len() < MIN_ENTRIES * 4 {
        return None;
    }
    if u32_at(slice, 0).ok()? != 0 {
        return None;
    }
    let w1 = u32_at(slice, 4).ok()? as usize;
    if w1 == 0 || !w1.is_multiple_of(4) || w1 > MAX_ENTRY_STRIDE {
        return None;
    }

    let mut offsets = Vec::with_capacity(32);
    offsets.push(0u32);
    offsets.push(w1 as u32);
    let mut prev = w1;
    let mut strict_inc = 1usize;

    let max_k = MAX_ENTRIES.min(slice.len() / 4);
    for k in 2..max_k {
        let v = u32_at(slice, k * 4).ok()? as usize;
        if !v.is_multiple_of(4) || v < prev || v - prev > MAX_ENTRY_STRIDE {
            break;
        }
        if v > prev {
            strict_inc += 1;
        }
        offsets.push(v as u32);
        prev = v;
    }

    let n = offsets.len();
    if n < MIN_ENTRIES || strict_inc * 4 < (n - 1) * 3 || prev < min_span {
        return None;
    }

    let tbl_end = n * 4;
    let consumed_end = tbl_end.checked_add(prev)?;
    if consumed_end > slice.len() {
        return None;
    }

    if is_synthetic_lut_sequence(&offsets)
        || is_u16_ramp_table(&offsets)
        || is_constant_stride_lut(&offsets)
    {
        return None;
    }

    let payload = &slice[tbl_end..consumed_end];
    if !payload_is_non_trivial(payload) || has_arm_thumb_code_prologues(payload) {
        return None;
    }

    Some((offsets, consumed_end))
}

/// Parse and validate a zero-based uncounted relative-offset archive at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<ZeroBasedRelOffsetBank> {
    let (offsets, consumed_end) = validate_at(slice, 64).ok_or(Error::InvalidField {
        what: "studio.zero-based-rel-offset-bank offset table",
        value: slice.len() as u64,
    })?;
    Ok(ZeroBasedRelOffsetBank {
        offsets,
        raw: slice[..consumed_end].to_vec(),
        consumed_end,
    })
}

/// Validate a zero-based uncounted relative-offset archive slice.
pub fn validate(slice: &[u8]) -> Result<()> {
    let _ = parse(slice)?;
    Ok(())
}

/// Scan a GBA ROM for verified 0%-FP `studio.zero-based-rel-offset-bank` archives.
#[must_use]
pub fn scan_zero_based_rel_offset_banks(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    let min_len = MIN_ENTRIES * 4;
    if rom.len() < min_len + MIN_SCAN_PAYLOAD_SPAN {
        return found;
    }

    let mut off = 0usize;
    while off + min_len <= rom.len() {
        let w0 = u32::from_le_bytes([rom[off], rom[off + 1], rom[off + 2], rom[off + 3]]);
        if w0 == 0 {
            let w1 =
                u32::from_le_bytes([rom[off + 4], rom[off + 5], rom[off + 6], rom[off + 7]])
                    as usize;
            if w1 > 0 && w1.is_multiple_of(4) && w1 <= MAX_ENTRY_STRIDE {
                if let Some((_offsets, consumed_end)) =
                    validate_at(&rom[off..], MIN_SCAN_PAYLOAD_SPAN)
                {
                    found.push(DetectedFormatExtent {
                        format_id: FORMAT_ID_ZERO_BASED_REL_OFFSET_BANK,
                        subkind: "zero-based-rel-offset-bank",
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

    fn build_synthetic_zero_based(count: usize) -> Vec<u8> {
        let mut out = Vec::new();
        let mut cursor = 0usize;
        for k in 0..count {
            out.extend_from_slice(&(cursor as u32).to_le_bytes());
            if k + 1 < count {
                cursor += 1024 + (k % 5) * 96;
            }
        }
        // Start payload with a non-4B-aligned / non-monotonic word so table terminates cleanly.
        let mut pay = Vec::with_capacity(cursor);
        for i in 0..cursor {
            pay.push(((i.wrapping_mul(23).wrapping_add(1)) & 0x7F) as u8);
        }
        if pay.len() >= 4 {
            pay[0] = 0x55;
            pay[1] = 0xAA;
            pay[2] = 0x33;
            pay[3] = 0x77;
        }
        out.extend_from_slice(&pay);
        out
    }

    #[test]
    fn roundtrip_and_scan() {
        let blob = build_synthetic_zero_based(16);
        let bank = parse(&blob).expect("parse zero-based rel-offset bank");
        assert_eq!(bank.entry_count(), 16);
        assert_eq!(bank.consumed_end(), blob.len());
        assert_eq!(bank.entry_bytes(0).map(<[u8]>::len), Some(1024));
        assert_eq!(bank.to_bytes().expect("to_bytes"), blob);

        let mut rom = vec![0xFFu8; 0x100];
        rom.extend_from_slice(&blob);
        rom.extend_from_slice(&[0xFFu8; 0x100]);
        let hits = scan_zero_based_rel_offset_banks(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, 0x100);
        assert_eq!(hits[0].size, blob.len());
        assert_eq!(hits[0].format_id, FORMAT_ID_ZERO_BASED_REL_OFFSET_BANK);
    }

    #[test]
    fn rejects_constant_stride_xp_table_and_bx_stubs() {
        // Dragon Quest style constant-stride 100,000 * k table
        let mut xp = Vec::new();
        for k in 0..32u32 {
            xp.extend_from_slice(&(k * 100_000).to_le_bytes());
        }
        xp.resize(4 * 1024 * 1024, 0x42);
        assert!(scan_zero_based_rel_offset_banks(&xp).is_empty());

        // Valid table whose payload contains ARM __call_via_r0..r3 stubs (`0xE12FFF10..13`)
        let mut blob = build_synthetic_zero_based(16);
        let stub_pos = blob.len() - 64;
        blob[stub_pos..stub_pos + 4].copy_from_slice(&0xE12F_FF10u32.to_le_bytes());
        blob[stub_pos + 4..stub_pos + 8].copy_from_slice(&0xE12F_FF11u32.to_le_bytes());
        assert!(parse(&blob).is_err());
    }
}
