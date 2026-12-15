//! MTO GT-Advance / Advance Rally Extended Counted Relative-Offset Bank parser,
//! validator, symmetric writer, and 0%-FP ROM scanner (`studio.mto-gta-bank`).
//!
//! ## Ghidra Verification
//! Verified from retail MTO GBA decompilations:
//! - MTO *GT Advance: Championship Racing* (`ACAE-r0-8401...`):
//!   - `FUN_08004372` / `FUN_08004374` resolve
//!     `param_1 + *(int *)(param_1 + iVar1 + param_2 * 4 + 4)`.
//!   - `FUN_080043a2` / `FUN_080043a4` resolve
//!     `param_1 + 8 + *(int *)(param_1 + iVar1 + param_2 * 4 + 4)`.
//! - Verified across 8+ retail ROMs in `comm-001` and `comm-002`:
//!   *GT Advance: Championship Racing* (`ACAE`), *Advance GTA* (`AG7J`),
//!   *GT Advance 2: Rally Racing* (`AGWE`), *Advance Rally* (`AR7J`),
//!   *GT Advance 3: Pro Concept Racing* (`A2GE`), *4 Games on One Game Pak (Racing)* (`BI4E`),
//!   *4 Games on One Game Pak (Nicktoons)* (`BI7E`), and *2 Games in 1: Moto GP + GT Advance 3* (`BARP`).
//!
//! ## Binary Layout (little-endian, 4-byte aligned at `base`)
//! Two closely related MTO engine variants share the same count-prefixed base-relative offset table
//! with an explicit trailer between the offset table and payload 0:
//! - **Variant A (`ZeroTerminated12`)**:
//!   - `+0x00`: `count: u32` (`8 <= count <= 16_384`).
//!   - `+0x04`: `count` contiguous 4-byte-aligned `u32` base-relative offsets with
//!     `offs[0] == 12 + 4 * count`.
//!   - `+(4 + 4 * count)`: `0u32` zero terminator.
//!   - `+(8 + 4 * count)`: `trailer_word: u32` (typically alignment/flags such as `0x04` or `0x0808`).
//!   - `+(12 + 4 * count)..offs[count - 1]`: concatenated member payloads.
//! - **Variant B (`Trailer16`)**:
//!   - `+0x00`: `count: u32` (`12 <= count <= 16_384`).
//!   - `+0x04`: `count` contiguous 4-byte-aligned `u32` base-relative offsets with
//!     `offs[0] == 16 + 4 * count`.
//!   - `+(4 + 4 * count)..+(16 + 4 * count)`: 12-byte (3-word) metadata trailer.
//!   - `+(16 + 4 * count)..offs[count - 1]`: concatenated member payloads.

use formatkit_core::{u32_at, Error, Result};

use super::rel_offset_bank::is_synthetic_lut_sequence;
use super::{DetectedFormatExtent, FORMAT_ID_MTO_GTA_BANK};

/// Minimum entry count for `ZeroTerminated12` banks.
pub const MIN_ENTRIES_ZPAD12: usize = 8;
/// Minimum entry count for `Trailer16` banks.
pub const MIN_ENTRIES_TRAILER16: usize = 12;
/// Maximum entry count supported by the validator.
pub const MAX_ENTRIES: usize = 16_384;
/// Maximum byte stride between two consecutive entries (`4 MiB`).
pub const MAX_ENTRY_STRIDE: usize = 0x0040_0000;
/// Minimum payload span for `ZeroTerminated12` ROM scanner hits (`4 KiB`).
pub const MIN_SCAN_SPAN_ZPAD12: usize = 4_096;
/// Minimum payload span for `Trailer16` ROM scanner hits (`32 KiB`).
pub const MIN_SCAN_SPAN_TRAILER16: usize = 32_768;

/// Structural variant of an MTO GT-Advance extended counted offset bank.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MtoGtaBankVariant {
    /// `offs[0] == 12 + 4 * count`, followed by a `0u32` terminator and a 4-byte trailer word.
    ZeroTerminated12,
    /// `offs[0] == 16 + 4 * count`, followed by a 12-byte metadata trailer.
    Trailer16,
}

/// Parsed MTO GT-Advance extended counted relative-offset bank (`studio.mto-gta-bank`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MtoGtaBank {
    /// Header/trailer structural variant.
    pub variant: MtoGtaBankVariant,
    /// Declared entry count from the 4-byte header word.
    pub count: u32,
    /// Base-relative 4-byte-aligned offsets (`len == count`).
    pub offsets: Vec<u32>,
    /// Raw verbatim bank bytes (`0..consumed_end`) for byte-identical repacking.
    pub raw: Vec<u8>,
    /// Exact conservative byte length (`offsets[offsets.len() - 1]`).
    pub consumed_end: usize,
}

impl MtoGtaBank {
    /// Exact consumed byte length of this bank.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Borrow the raw payload slice for entry `index` (`0..offsets.len() - 1`).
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

fn validate_at(
    slice: &[u8],
    min_span_zpad12: usize,
    min_span_trailer16: usize,
) -> Option<(MtoGtaBankVariant, u32, Vec<u32>, usize)> {
    if slice.len() < 12 + MIN_ENTRIES_ZPAD12 * 4 {
        return None;
    }
    let count = u32_at(slice, 0).ok()? as usize;
    if !(MIN_ENTRIES_ZPAD12..=MAX_ENTRIES).contains(&count) {
        return None;
    }

    let off0 = u32_at(slice, 4).ok()? as usize;
    let zpad12_off0 = 12usize.checked_add(count.checked_mul(4)?)?;
    let trailer16_off0 = 16usize.checked_add(count.checked_mul(4)?)?;

    let (variant, min_span, require_distinct_steps) = if off0 == zpad12_off0 {
        let zero_term_off = 4 + count * 4;
        if zero_term_off + 8 > slice.len() {
            return None;
        }
        if u32_at(slice, zero_term_off).ok()? != 0 {
            return None;
        }
        (MtoGtaBankVariant::ZeroTerminated12, min_span_zpad12, 2usize)
    } else if off0 == trailer16_off0 && count >= MIN_ENTRIES_TRAILER16 {
        if trailer16_off0 > slice.len() {
            return None;
        }
        (MtoGtaBankVariant::Trailer16, min_span_trailer16, 4usize)
    } else {
        return None;
    };

    if off0 >= slice.len() {
        return None;
    }

    let mut offsets = Vec::with_capacity(count);
    let mut prev = off0;
    offsets.push(off0 as u32);

    let mut strict_increases = 0usize;
    let mut non_zero_steps = Vec::with_capacity(count.min(16));

    for k in 1..count {
        let cur = u32_at(slice, 4 + k * 4).ok()? as usize;
        if cur < prev || (cur & 3) != 0 || cur > slice.len() {
            return None;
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

    let payload_span = prev.checked_sub(off0)?;
    if payload_span < min_span {
        return None;
    }

    // At least 75% of transitions must strictly advance.
    if strict_increases * 4 < (count - 1) * 3 {
        return None;
    }

    // Require distinct step diversity for Trailer16 (and reject synthetic LUTs when enough steps).
    if require_distinct_steps > 2 {
        let mut uniq = non_zero_steps.clone();
        uniq.sort_unstable();
        uniq.dedup();
        if uniq.len() < require_distinct_steps {
            return None;
        }
    }
    if is_synthetic_lut_sequence(&offsets) {
        return None;
    }

    Some((variant, count as u32, offsets, prev))
}

/// Parse an MTO GT-Advance extended counted relative-offset bank from the start of `slice`.
pub fn parse(slice: &[u8]) -> Result<MtoGtaBank> {
    let (variant, count, offsets, consumed_end) =
        validate_at(slice, 64, 64).ok_or(Error::InvalidField {
            what: "studio.mto-gta-bank header or offset table",
            value: slice.len() as u64,
        })?;
    Ok(MtoGtaBank {
        variant,
        count,
        offsets,
        raw: slice[..consumed_end].to_vec(),
        consumed_end,
    })
}

/// Fast-path probe returning `true` when `slice` begins with a valid MTO GT-Advance bank.
#[must_use]
pub fn is_mto_gta_bank(slice: &[u8]) -> bool {
    validate_at(slice, 64, 64).is_some()
}

/// Scan a GBA ROM for MTO GT-Advance extended counted relative-offset banks (`0%` FP).
#[must_use]
pub fn scan_mto_gta_banks(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    let min_len = 12 + MIN_ENTRIES_ZPAD12 * 4;
    if rom.len() < min_len + MIN_SCAN_SPAN_ZPAD12 {
        return found;
    }

    let mut off = 0usize;
    let limit = rom.len() - min_len;
    while off <= limit {
        let count = u32::from_le_bytes([rom[off], rom[off + 1], rom[off + 2], rom[off + 3]]) as usize;
        if (MIN_ENTRIES_ZPAD12..=MAX_ENTRIES).contains(&count) {
            let off0 = u32::from_le_bytes([rom[off + 4], rom[off + 5], rom[off + 6], rom[off + 7]])
                as usize;
            let zpad12 = 12 + count * 4;
            let trailer16 = 16 + count * 4;
            if off0 == zpad12 || (off0 == trailer16 && count >= MIN_ENTRIES_TRAILER16) {
                if let Some((variant, _, _, consumed_end)) =
                    validate_at(&rom[off..], MIN_SCAN_SPAN_ZPAD12, MIN_SCAN_SPAN_TRAILER16)
                {
                    let subkind = match variant {
                        MtoGtaBankVariant::ZeroTerminated12 => "mto-gta-zpad12",
                        MtoGtaBankVariant::Trailer16 => "mto-gta-trailer16",
                    };
                    found.push(DetectedFormatExtent {
                        format_id: FORMAT_ID_MTO_GTA_BANK,
                        subkind,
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

    fn build_zpad12_bank(sizes: &[usize]) -> Vec<u8> {
        let count = sizes.len();
        let off0 = 12 + count * 4;
        let mut out = Vec::new();
        out.extend_from_slice(&(count as u32).to_le_bytes());
        let mut cursor = off0;
        for &sz in sizes {
            out.extend_from_slice(&(cursor as u32).to_le_bytes());
            cursor += sz;
        }
        out.extend_from_slice(&0u32.to_le_bytes()); // zero terminator
        out.extend_from_slice(&4u32.to_le_bytes()); // trailer word
        for (idx, &sz) in sizes.iter().enumerate() {
            if idx + 1 < count {
                out.extend(std::iter::repeat_n((idx as u8).wrapping_mul(17).wrapping_add(3), sz));
            }
        }
        out
    }

    fn build_trailer16_bank(sizes: &[usize]) -> Vec<u8> {
        let count = sizes.len();
        let off0 = 16 + count * 4;
        let mut out = Vec::new();
        out.extend_from_slice(&(count as u32).to_le_bytes());
        let mut cursor = off0;
        for &sz in sizes {
            out.extend_from_slice(&(cursor as u32).to_le_bytes());
            cursor += sz;
        }
        out.extend_from_slice(&0x10u32.to_le_bytes());
        out.extend_from_slice(&0x14u32.to_le_bytes());
        out.extend_from_slice(&0x15u32.to_le_bytes());
        for (idx, &sz) in sizes.iter().enumerate() {
            if idx + 1 < count {
                out.extend(std::iter::repeat_n((idx as u8).wrapping_mul(29).wrapping_add(7), sz));
            }
        }
        out
    }

    #[test]
    fn parse_roundtrip_and_scan_zpad12() {
        let sizes = [
            0x200, 0x340, 0x180, 0x520, 0x440, 0x280, 0x3C0, 0x600, 0x1C0, 0x480,
        ];
        let blob = build_zpad12_bank(&sizes);
        let parsed = parse(&blob).expect("zpad12 bank parses");
        assert_eq!(parsed.variant, MtoGtaBankVariant::ZeroTerminated12);
        assert_eq!(parsed.count, sizes.len() as u32);
        assert_eq!(parsed.consumed_end(), blob.len());
        assert_eq!(parsed.to_bytes().unwrap(), blob);
        assert_eq!(parsed.entry_bytes(0).unwrap().len(), 0x200);

        let mut rom = vec![0xFFu8; 0x80];
        rom.extend_from_slice(&blob);
        rom.extend_from_slice(&[0xFFu8; 0x80]);
        let hits = scan_mto_gta_banks(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, 0x80);
        assert_eq!(hits[0].size, blob.len());
        assert_eq!(hits[0].format_id, FORMAT_ID_MTO_GTA_BANK);
    }

    #[test]
    fn parse_roundtrip_and_scan_trailer16() {
        let sizes = [
            0x1200, 0x1800, 0x0C00, 0x2400, 0x1400, 0x0E00, 0x1A00, 0x2000, 0x1600, 0x1000,
            0x2200, 0x1C00, 0x0800,
        ];
        let blob = build_trailer16_bank(&sizes);
        let parsed = parse(&blob).expect("trailer16 bank parses");
        assert_eq!(parsed.variant, MtoGtaBankVariant::Trailer16);
        assert_eq!(parsed.count, sizes.len() as u32);
        assert_eq!(parsed.consumed_end(), blob.len());
        assert_eq!(parsed.to_bytes().unwrap(), blob);

        let mut rom = vec![0x00u8; 0x40];
        rom.extend_from_slice(&blob);
        rom.extend_from_slice(&[0x00u8; 0x40]);
        let hits = scan_mto_gta_banks(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, 0x40);
        assert_eq!(hits[0].size, blob.len());
    }

    #[test]
    fn rejects_missing_zero_terminator_for_zpad12() {
        let sizes = [
            0x200, 0x340, 0x180, 0x520, 0x440, 0x280, 0x3C0, 0x600, 0x1C0, 0x480,
        ];
        let mut blob = build_zpad12_bank(&sizes);
        let zpos = 4 + sizes.len() * 4;
        blob[zpos..zpos + 4].copy_from_slice(&1u32.to_le_bytes());
        assert!(parse(&blob).is_err());
    }
}
