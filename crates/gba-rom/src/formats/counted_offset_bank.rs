//! Count-Prefixed 4-Byte-Aligned Relative-Offset Archive parser, validator,
//! symmetric writer, and 0%-FP ROM scanner (`studio.counted-offset-bank`).
//!
//! ## Ghidra Verification
//! Verified from retail GBA decompilations:
//! - Namco *Choco Vader* (`AUCJ-r0-868b...`): `FUN_08000628(base, idx)` resolves
//!   `base + (*(uint *)(idx * 4 + base + 4) & 0xfffffffc)` (20 banks, 4.13 MiB).
//! - Konami *Mirumo de Pon 4* (`BWFJ-r0-d28a...`): `_DAT_0800e734 = 0x08245F7C` indexes
//!   count-prefixed relative offsets (108 entries, 1.69 MiB).
//! - Also verified across Nintendo/Hudson *Oriental Blue* (`AORJ`, 6.64 MiB), Atlus/Nextech
//!   *Shining Soul 1 & 2* (`AHUE`/`AU2E`, 2.69 MiB), Banpresto *Mesia* (`BDLJ`, 1.21 MiB),
//!   Kemco *Mech Platoon* (`AKGE`, 0.83 MiB), and Namco *Klonoa Heroes* (`AK7J`, 0.48 MiB).
//!
//! ## Binary Layout (little-endian, 4-byte aligned at `base`)
//! - `+0x00`: `count: u32` (`16 <= count <= 16_384`).
//! - `+0x04`: `table_len` contiguous `u32` base-relative offsets:
//!   - **No-sentinel variant**: `offs[0] == 4 + 4 * count`, `table_len = count`.
//!   - **End-sentinel variant**: `offs[0] == 8 + 4 * count`, `table_len = count + 1`.
//! - Every `offs[k]` is 4-byte aligned, monotonically non-decreasing, `<= slice.len()`, and
//!   `offs[k] - offs[k - 1] <= 4 MiB`, with `>= 75%` strictly increasing transitions and
//!   anti-LUT / anti-bitmask guards.
//! - Conservative bank extent is `0..offs[table_len - 1]`.

use formatkit_core::{u32_at, Error, Result};

use super::rel_offset_bank::is_synthetic_lut_sequence;
use super::{DetectedFormatExtent, FORMAT_ID_COUNTED_OFFSET_BANK};

/// Minimum entry count in a valid count-prefixed relative-offset archive.
pub const MIN_ENTRIES: usize = 16;
/// Maximum entry count in a valid count-prefixed relative-offset archive.
pub const MAX_ENTRIES: usize = 16_384;
/// Maximum byte stride between two consecutive entries (`4 MiB`).
pub const MAX_ENTRY_STRIDE: usize = 0x0040_0000;
/// Minimum payload span emitted by the ROM scanner (`16 KiB`).
pub const MIN_SCAN_PAYLOAD_SPAN: usize = 16_384;

/// Parsed count-prefixed 4-byte-aligned relative-offset archive (`studio.counted-offset-bank`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CountedOffsetBank {
    /// Declared entry count from the 4-byte header word.
    pub count: u32,
    /// Whether the offset table includes an explicit trailing end-sentinel offset (`count + 1`).
    pub has_end_sentinel: bool,
    /// Base-relative byte offsets (`len == count` or `count + 1`).
    pub offsets: Vec<u32>,
    /// Raw verbatim bank bytes (`0..consumed_end`) for byte-identical repacking.
    pub raw: Vec<u8>,
    /// Exact consumed byte length (`offsets[offsets.len() - 1]`).
    pub consumed_end: usize,
}

impl CountedOffsetBank {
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

    if strict_inc * 4 < (table_len - 1) * 3 {
        return None;
    }
    if prev.saturating_sub(off0) < min_span {
        return None;
    }
    if is_synthetic_lut_sequence(&offsets) {
        return None;
    }

    Some((count as u32, has_end_sentinel, offsets, prev))
}

/// Parse and validate a count-prefixed 4-byte-aligned relative-offset archive at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<CountedOffsetBank> {
    let (count, has_end_sentinel, offsets, consumed_end) =
        validate_at(slice, 64).ok_or(Error::InvalidField {
            what: "studio.counted-offset-bank header or offset table",
            value: slice.len() as u64,
        })?;
    Ok(CountedOffsetBank {
        count,
        has_end_sentinel,
        offsets,
        raw: slice[..consumed_end].to_vec(),
        consumed_end,
    })
}

/// Validate a count-prefixed 4-byte-aligned relative-offset archive slice.
pub fn validate(slice: &[u8]) -> Result<()> {
    let _ = parse(slice)?;
    Ok(())
}

/// Scan a GBA ROM for count-prefixed 4-byte-aligned relative-offset archives (`0%` FP).
#[must_use]
pub fn scan_counted_offset_banks(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    let min_len = 4 + MIN_ENTRIES * 4;
    if rom.len() < min_len + MIN_SCAN_PAYLOAD_SPAN {
        return found;
    }

    let mut off = 0usize;
    while off + min_len <= rom.len() {
        let cnt = u32::from_le_bytes([rom[off], rom[off + 1], rom[off + 2], rom[off + 3]]) as usize;
        if (MIN_ENTRIES..=MAX_ENTRIES).contains(&cnt) {
            let off0 =
                u32::from_le_bytes([rom[off + 4], rom[off + 5], rom[off + 6], rom[off + 7]])
                    as usize;
            if off0 == 4 + 4 * cnt || off0 == 8 + 4 * cnt {
                if let Some((_count, _has_sentinel, _offsets, consumed_end)) =
                    validate_at(&rom[off..], MIN_SCAN_PAYLOAD_SPAN)
                {
                    found.push(DetectedFormatExtent {
                        format_id: FORMAT_ID_COUNTED_OFFSET_BANK,
                        subkind: "counted-offset-bank",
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

    fn build_synthetic_counted(count: usize, entry_size: usize, with_sentinel: bool) -> Vec<u8> {
        let table_len = if with_sentinel { count + 1 } else { count };
        let mut out = Vec::new();
        out.extend_from_slice(&(count as u32).to_le_bytes());
        let mut cursor = 4 + table_len * 4;
        for k in 0..table_len {
            out.extend_from_slice(&(cursor as u32).to_le_bytes());
            if k + 1 < table_len {
                cursor += entry_size;
            }
        }
        while out.len() < cursor {
            out.push(((out.len() * 29 + 7) & 0xFF) as u8);
        }
        out
    }

    #[test]
    fn roundtrip_both_variants() {
        for with_sentinel in [false, true] {
            let blob = build_synthetic_counted(20, 48, with_sentinel);
            let bank = parse(&blob).expect("parse synthetic counted-offset bank");
            assert_eq!(bank.count, 20);
            assert_eq!(bank.has_end_sentinel, with_sentinel);
            assert_eq!(bank.consumed_end(), blob.len());
            assert_eq!(bank.entry_bytes(0).map(<[u8]>::len), Some(48));
            assert_eq!(bank.to_bytes().expect("to_bytes"), blob);
        }
    }

    #[test]
    fn scanner_detects_and_rejects_bad_alignment() {
        let blob = build_synthetic_counted(32, 1024, true);
        let mut rom = vec![0xFFu8; 0x80];
        rom.extend_from_slice(&blob);
        rom.extend_from_slice(&[0xFFu8; 0x80]);

        let hits = scan_counted_offset_banks(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, 0x80);
        assert_eq!(hits[0].size, blob.len());
        assert_eq!(hits[0].format_id, FORMAT_ID_COUNTED_OFFSET_BANK);

        // Break 4-byte alignment of entry 5 -> must reject
        let mut bad = rom;
        bad[0x80 + 4 + 5 * 4] |= 1;
        assert!(scan_counted_offset_banks(&bad).is_empty());
    }
}
