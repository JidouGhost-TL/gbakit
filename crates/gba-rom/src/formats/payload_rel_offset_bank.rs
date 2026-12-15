//! Payload-Relative & Small-Count 4-Byte-Aligned Relative-Offset Archive parser,
//! validator, symmetric writer, and 0%-FP ROM scanner (`studio.payload-rel-offset-bank`).
//!
//! ## Supported Binary Layouts (little-endian, 4-byte aligned at `base`)
//! 1. **Count-prefixed `table_end`-relative (`CountedRelEnd`)**:
//!    - `+0x00`: `count: u32` (`8 <= count <= 16_384`).
//!    - `+0x04`: `table_len` (`count + 1` end-sentinel or `count`) 4B-aligned `u32` offsets
//!      relative to `table_end = base + 4 + table_len * 4`, with `offs[0] == 0`.
//! 2. **Count-prefixed `table_start`-relative (`CountedRelStart`)**:
//!    - `+0x00`: `count: u32` (`8 <= count <= 16_384`).
//!    - `+0x04`: `table_len` (`count` or `count + 1`) 4B-aligned `u32` offsets relative to `base`,
//!      with `offs[0] == 4 + table_len * 4` (covers `8..15` entries and `8..16 KiB` spans below
//!      `studio.counted-offset-bank`).
//! 3. **Self-sized `table_start`-relative (`SelfSizedRelStart`)**:
//!    - `N` (`8 <= N <= 16_384`) 4B-aligned `u32` offsets relative to `base`, with
//!      `offs[0] == N * 4` (covers `8..19` entries and `8..16 KiB` spans below
//!      `studio.rel-offset-bank`).
//!
//! ## Zero-FP Invariants
//! - Every offset is 4-byte aligned, monotonically non-decreasing, `<= 4 MiB` stride,
//!   and `>= 75%` of consecutive transitions strictly increase.
//! - Rejects powers-of-2 bitmask tables, quadratic LUTs, 16-bit tilemap ramps,
//!   constant-stride arithmetic LUTs, trivial `0x00`/`0xFF` payloads, and ARM/Thumb code.

use formatkit_core::{u32_at, Error, Result};

use super::rel_offset_bank::{
    has_arm_thumb_code_prologues, is_constant_stride_lut, is_synthetic_lut_sequence,
    is_u16_ramp_table, payload_is_non_trivial,
};
use super::{DetectedFormatExtent, FORMAT_ID_PAYLOAD_REL_OFFSET_BANK};

/// Minimum entry count in a valid payload-relative offset bank.
pub const MIN_ENTRIES: usize = 8;
/// Maximum entry count in a valid payload-relative offset bank.
pub const MAX_ENTRIES: usize = 16_384;
/// Maximum byte stride between two consecutive entries (`4 MiB`).
pub const MAX_ENTRY_STRIDE: usize = 0x0040_0000;
/// Minimum payload span emitted by the ROM scanner (`8 KiB`).
pub const MIN_SCAN_PAYLOAD_SPAN: usize = 8_192;

/// Header layout of a parsed `studio.payload-rel-offset-bank`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PayloadRelBankKind {
    /// `u32 count` + `table_len` offsets relative to `table_end` (`offs[0] == 0`).
    CountedRelEnd { count: u32, has_end_sentinel: bool },
    /// `u32 count` + `table_len` offsets relative to `table_start` (`offs[0] == 4 + 4*table_len`).
    CountedRelStart { count: u32, has_end_sentinel: bool },
    /// Self-sized `N` offsets relative to `table_start` (`offs[0] == 4*N`).
    SelfSizedRelStart,
}

/// Parsed payload-relative or small-count offset bank (`studio.payload-rel-offset-bank`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PayloadRelOffsetBank {
    /// Detected header layout variant.
    pub kind: PayloadRelBankKind,
    /// Offset table entries.
    pub offsets: Vec<u32>,
    /// Raw verbatim bytes (`0..consumed_end`) for byte-identical repacking.
    pub raw: Vec<u8>,
    /// Exact conservative byte length of the bank.
    pub consumed_end: usize,
}

impl PayloadRelOffsetBank {
    /// Exact consumed byte length.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Number of offset slots in the header table.
    #[must_use]
    pub const fn entry_count(&self) -> usize {
        self.offsets.len()
    }

    /// Serialize back to exact original bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

fn validate_counted_rel_end(
    slice: &[u8],
    min_span: usize,
) -> Option<(PayloadRelBankKind, Vec<u32>, usize)> {
    if slice.len() < 4 + MIN_ENTRIES * 4 {
        return None;
    }
    let cnt = u32_at(slice, 0).ok()? as usize;
    if !(MIN_ENTRIES..=MAX_ENTRIES).contains(&cnt) {
        return None;
    }
    if u32_at(slice, 4).ok()? != 0 {
        return None;
    }

    for (has_end_sentinel, table_len) in [(true, cnt + 1), (false, cnt)] {
        let tbl_end = match 4usize.checked_add(table_len * 4) {
            Some(v) if v <= slice.len() => v,
            _ => continue,
        };
        let mut offsets = Vec::with_capacity(table_len);
        offsets.push(0);
        let mut prev = 0usize;
        let mut strict_inc = 0usize;
        let mut ok = true;
        for k in 1..table_len {
            let v = match u32_at(slice, 4 + k * 4) {
                Ok(x) => x as usize,
                Err(_) => {
                    ok = false;
                    break;
                }
            };
            if !v.is_multiple_of(4)
                || v < prev
                || v - prev > MAX_ENTRY_STRIDE
                || tbl_end.checked_add(v).is_none_or(|e| e > slice.len())
            {
                ok = false;
                break;
            }
            if v > prev {
                strict_inc += 1;
            }
            offsets.push(v as u32);
            prev = v;
        }
        if !ok
            || strict_inc * 4 < (table_len - 1) * 3
            || prev < min_span
            || is_synthetic_lut_sequence(&offsets)
            || is_u16_ramp_table(&offsets)
            || is_constant_stride_lut(&offsets)
        {
            continue;
        }
        let consumed_end = tbl_end + prev;
        let payload = &slice[tbl_end..consumed_end];
        if !payload_is_non_trivial(payload) || has_arm_thumb_code_prologues(payload) {
            continue;
        }
        return Some((
            PayloadRelBankKind::CountedRelEnd {
                count: cnt as u32,
                has_end_sentinel,
            },
            offsets,
            consumed_end,
        ));
    }

    None
}

fn validate_counted_rel_start(
    slice: &[u8],
    min_span: usize,
) -> Option<(PayloadRelBankKind, Vec<u32>, usize)> {
    if slice.len() < 4 + MIN_ENTRIES * 4 {
        return None;
    }
    let cnt = u32_at(slice, 0).ok()? as usize;
    if !(MIN_ENTRIES..=MAX_ENTRIES).contains(&cnt) {
        return None;
    }
    let off0 = u32_at(slice, 4).ok()? as usize;
    let (has_end_sentinel, table_len) = if off0 == 4 + 4 * cnt {
        (false, cnt)
    } else if off0 == 8 + 4 * cnt {
        (true, cnt + 1)
    } else {
        return None;
    };
    if off0 >= slice.len() || 4 + table_len * 4 > slice.len() {
        return None;
    }

    let mut offsets = Vec::with_capacity(table_len);
    offsets.push(off0 as u32);
    let mut prev = off0;
    let mut strict_inc = 0usize;
    for k in 1..table_len {
        let v = u32_at(slice, 4 + k * 4).ok()? as usize;
        if !v.is_multiple_of(4) || v < prev || v > slice.len() || v - prev > MAX_ENTRY_STRIDE {
            return None;
        }
        if v > prev {
            strict_inc += 1;
        }
        offsets.push(v as u32);
        prev = v;
    }

    if strict_inc * 4 < (table_len - 1) * 3
        || prev.saturating_sub(off0) < min_span
        || is_synthetic_lut_sequence(&offsets)
        || is_u16_ramp_table(&offsets)
        || is_constant_stride_lut(&offsets)
    {
        return None;
    }
    let payload = &slice[off0..prev];
    if !payload_is_non_trivial(payload) || has_arm_thumb_code_prologues(payload) {
        return None;
    }

    Some((
        PayloadRelBankKind::CountedRelStart {
            count: cnt as u32,
            has_end_sentinel,
        },
        offsets,
        prev,
    ))
}

fn validate_self_sized_rel_start(
    slice: &[u8],
    min_span: usize,
) -> Option<(PayloadRelBankKind, Vec<u32>, usize)> {
    if slice.len() < MIN_ENTRIES * 4 {
        return None;
    }
    let off0 = u32_at(slice, 0).ok()? as usize;
    if !(MIN_ENTRIES * 4..=MAX_ENTRIES * 4).contains(&off0)
        || !off0.is_multiple_of(4)
        || off0 >= slice.len()
    {
        return None;
    }
    let count = off0 / 4;
    let mut offsets = Vec::with_capacity(count);
    offsets.push(off0 as u32);
    let mut prev = off0;
    let mut strict_inc = 0usize;
    for k in 1..count {
        let v = u32_at(slice, k * 4).ok()? as usize;
        if !v.is_multiple_of(4) || v < prev || v > slice.len() || v - prev > MAX_ENTRY_STRIDE {
            return None;
        }
        if v > prev {
            strict_inc += 1;
        }
        offsets.push(v as u32);
        prev = v;
    }

    if strict_inc * 4 < (count - 1) * 3
        || prev.saturating_sub(off0) < min_span
        || is_synthetic_lut_sequence(&offsets)
        || is_u16_ramp_table(&offsets)
        || is_constant_stride_lut(&offsets)
    {
        return None;
    }
    let payload = &slice[off0..prev];
    if !payload_is_non_trivial(payload) || has_arm_thumb_code_prologues(payload) {
        return None;
    }

    Some((PayloadRelBankKind::SelfSizedRelStart, offsets, prev))
}

/// Parse and validate a `studio.payload-rel-offset-bank` archive at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<PayloadRelOffsetBank> {
    if let Some((kind, offsets, consumed_end)) = validate_counted_rel_end(slice, 64) {
        return Ok(PayloadRelOffsetBank {
            kind,
            offsets,
            raw: slice[..consumed_end].to_vec(),
            consumed_end,
        });
    }
    if let Some((kind, offsets, consumed_end)) = validate_counted_rel_start(slice, 64) {
        return Ok(PayloadRelOffsetBank {
            kind,
            offsets,
            raw: slice[..consumed_end].to_vec(),
            consumed_end,
        });
    }
    if let Some((kind, offsets, consumed_end)) = validate_self_sized_rel_start(slice, 64) {
        return Ok(PayloadRelOffsetBank {
            kind,
            offsets,
            raw: slice[..consumed_end].to_vec(),
            consumed_end,
        });
    }
    Err(Error::InvalidField {
        what: "studio.payload-rel-offset-bank header or offset table",
        value: slice.len() as u64,
    })
}

/// Validate a `studio.payload-rel-offset-bank` archive slice.
pub fn validate(slice: &[u8]) -> Result<()> {
    let _ = parse(slice)?;
    Ok(())
}

/// Scan a GBA ROM for verified 0%-FP `studio.payload-rel-offset-bank` archives.
#[must_use]
pub fn scan_payload_rel_offset_banks(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    let min_len = MIN_ENTRIES * 4;
    if rom.len() < min_len + MIN_SCAN_PAYLOAD_SPAN {
        return found;
    }

    let mut off = 0usize;
    while off + min_len + 4 <= rom.len() {
        let w0 = u32::from_le_bytes([rom[off], rom[off + 1], rom[off + 2], rom[off + 3]]) as usize;
        let w1 =
            u32::from_le_bytes([rom[off + 4], rom[off + 5], rom[off + 6], rom[off + 7]]) as usize;

        // 1. CountedRelEnd: `count` followed by `0`.
        if (MIN_ENTRIES..=MAX_ENTRIES).contains(&w0) && w1 == 0 {
            if let Some((_kind, _offs, consumed_end)) =
                validate_counted_rel_end(&rom[off..], MIN_SCAN_PAYLOAD_SPAN)
            {
                found.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_PAYLOAD_REL_OFFSET_BANK,
                    subkind: "payload-rel-offset-counted",
                    offset: off,
                    size: consumed_end,
                });
                off = (off + consumed_end + 3) & !3;
                continue;
            }
        }

        // 2. CountedRelStart: `count` followed by `4 + 4*count` or `8 + 4*count`.
        if (MIN_ENTRIES..=MAX_ENTRIES).contains(&w0) && (w1 == 4 + 4 * w0 || w1 == 8 + 4 * w0) {
            if let Some((_kind, _offs, consumed_end)) =
                validate_counted_rel_start(&rom[off..], MIN_SCAN_PAYLOAD_SPAN)
            {
                found.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_PAYLOAD_REL_OFFSET_BANK,
                    subkind: "payload-rel-offset-start",
                    offset: off,
                    size: consumed_end,
                });
                off = (off + consumed_end + 3) & !3;
                continue;
            }
        }

        // 3. SelfSizedRelStart: `off0 == 4 * N` (covers `8..19` entries and `8..16 KiB` spans).
        if (MIN_ENTRIES * 4..=MAX_ENTRIES * 4).contains(&w0)
            && w0.is_multiple_of(4)
            && w1 >= w0
            && w1.is_multiple_of(4)
            && w1 <= rom.len() - off
        {
            if let Some((_kind, _offs, consumed_end)) =
                validate_self_sized_rel_start(&rom[off..], MIN_SCAN_PAYLOAD_SPAN)
            {
                found.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_PAYLOAD_REL_OFFSET_BANK,
                    subkind: "payload-rel-offset-self",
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

    fn build_counted_rel_end(count: usize, with_sentinel: bool) -> Vec<u8> {
        let table_len = if with_sentinel { count + 1 } else { count };
        let mut out = Vec::new();
        out.extend_from_slice(&(count as u32).to_le_bytes());
        let mut cursor = 0usize;
        for k in 0..table_len {
            out.extend_from_slice(&(cursor as u32).to_le_bytes());
            if k + 1 < table_len {
                // Non-constant entry sizes to avoid constant-stride LUT rejection.
                cursor += 1024 + (k % 3) * 128;
            }
        }
        for i in 0..cursor {
            out.push(((i.wrapping_mul(19).wrapping_add(5)) & 0x7F) as u8);
        }
        out
    }

    #[test]
    fn roundtrip_counted_rel_end_variants() {
        for with_sentinel in [false, true] {
            let blob = build_counted_rel_end(10, with_sentinel);
            let bank = parse(&blob).expect("parse counted_rel_end");
            assert_eq!(bank.consumed_end(), blob.len());
            assert_eq!(bank.to_bytes().expect("to_bytes"), blob);
            assert_eq!(
                bank.kind,
                PayloadRelBankKind::CountedRelEnd {
                    count: 10,
                    has_end_sentinel: with_sentinel
                }
            );
        }
    }

    #[test]
    fn scanner_rejects_u16_tilemap_ramp() {
        // Classic 16-bit tilemap misread as u32 offsets: 0x20, 0x00010000, 0x00030002...
        let mut rom = vec![0u8; 0x100];
        rom.extend_from_slice(&0x0000_0020u32.to_le_bytes());
        for k in 0..7u32 {
            let v = ((2 * k + 1) << 16) | (2 * k);
            rom.extend_from_slice(&v.to_le_bytes());
        }
        rom.resize(0x0020_0000, 0x55);
        assert!(scan_payload_rel_offset_banks(&rom).is_empty());
    }

    #[test]
    fn scanner_detects_small_self_sized_bank() {
        let count = 12usize;
        let mut blob = Vec::new();
        let mut cursor = count * 4;
        for k in 0..count {
            blob.extend_from_slice(&(cursor as u32).to_le_bytes());
            if k + 1 < count {
                cursor += 1024 + (k % 4) * 64;
            }
        }
        while blob.len() < cursor {
            blob.push(((blob.len() * 13 + 9) & 0x7F) as u8);
        }

        let mut rom = vec![0xFFu8; 0x80];
        rom.extend_from_slice(&blob);
        rom.extend_from_slice(&[0xFFu8; 0x80]);

        let hits = scan_payload_rel_offset_banks(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, 0x80);
        assert_eq!(hits[0].size, blob.len());
        assert_eq!(hits[0].format_id, FORMAT_ID_PAYLOAD_REL_OFFSET_BANK);
    }
}
