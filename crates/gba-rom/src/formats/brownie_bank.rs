//! Brownie Brown / GBA Sentinel-Terminated Relative Offset-Table Archive parser,
//! extractor, symmetric writer, and pointer-anchored ROM scanner
//! (`studio.brownie-offset-bank`).
//!
//! Binary layout at 4-byte aligned ROM offset `bank_off`:
//! - `+0x00`: `u32 count` (`4..=20000`)
//! - `+0x04`: `u32 offsets[count]` (relative to `bank_off`; `0` = empty slot; 4-byte aligned)
//! - `+4 + 4*count`: `u32 end_offset` (sentinel total byte size of the bank; 4-byte aligned)
//! - `+4 * (count + 2)`: concatenated 4-byte aligned sub-asset payload
//!   (first non-zero offset equals `4 * (count + 2)`).
//!
//! Detection is pointer-anchored: a candidate `bank_off` must be referenced by at
//! least one 4-byte aligned GBA ROM bus pointer (`0x0800_0000 + bank_off`).

use formatkit_core::{u32_at, Endian, Error, Result};
use formatkit_layout::{
    pack_counted_offset_array, CountedOffsetArraySpec, IntWidth, OffsetOrderPolicy, PackPolicy,
};

use super::{DetectedFormatExtent, FORMAT_ID_BROWNIE_OFFSET_BANK};

/// GBA Wait State 0 ROM bus base address.
const ROM_BASE: u32 = 0x0800_0000;
/// Minimum number of logical entry slots in a valid offset bank.
pub const MIN_COUNT: u32 = 4;
/// Maximum number of logical entry slots in a valid offset bank.
pub const MAX_COUNT: u32 = 20_000;
/// Minimum number of non-empty entry slots required.
pub const MIN_NON_EMPTY: usize = 2;

/// A single extracted non-empty entry from a `studio.brownie-offset-bank` archive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BrownieBankEntry<'a> {
    /// Logical slot index (`0..count`).
    pub index: usize,
    /// Relative byte offset from the start of the bank.
    pub rel_offset: usize,
    /// Raw entry payload slice.
    pub data: &'a [u8],
}

/// Parsed `studio.brownie-offset-bank` archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrownieOffsetBank {
    /// Relative entry offsets (`0` = empty slot; length = `count`).
    pub offsets: Vec<u32>,
    /// Sentinel total byte length of the bank (`end_offset`).
    pub end_offset: u32,
    /// Raw payload bytes covering `[header_size..end_offset]`.
    pub payload: Vec<u8>,
    /// Exact consumed byte length (`end_offset as usize`).
    pub consumed_end: usize,
}

impl BrownieOffsetBank {
    /// Exact consumed byte length of this archive.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Total number of logical entry slots (including empty slots).
    #[must_use]
    pub fn count(&self) -> usize {
        self.offsets.len()
    }

    /// Number of non-empty entry slots (`offset != 0`).
    #[must_use]
    pub fn non_empty_count(&self) -> usize {
        self.offsets.iter().filter(|&&o| o != 0).count()
    }

    /// Header + offset table + sentinel byte size (`4 * (count + 2)`).
    #[must_use]
    pub fn header_size(&self) -> usize {
        4 * (self.offsets.len() + 2)
    }

    /// Extract all non-empty entries as `(index, rel_offset, data)` slices.
    #[must_use]
    pub fn extract_entries(&self) -> Vec<BrownieBankEntry<'_>> {
        let hdr = self.header_size();
        let cnt = self.offsets.len();
        let mut entries = Vec::new();
        for i in 0..cnt {
            let o = self.offsets[i] as usize;
            if o == 0 {
                continue;
            }
            let mut nxt = self.end_offset as usize;
            for &later in &self.offsets[i + 1..] {
                if later != 0 {
                    nxt = later as usize;
                    break;
                }
            }
            let start = o.saturating_sub(hdr);
            let end = nxt.saturating_sub(hdr).min(self.payload.len());
            let data = if start <= end {
                &self.payload[start..end]
            } else {
                &[]
            };
            entries.push(BrownieBankEntry {
                index: i,
                rel_offset: o,
                data,
            });
        }
        entries
    }

    /// Serialize back to its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let cnt = self.offsets.len();
        if cnt < MIN_COUNT as usize || cnt > MAX_COUNT as usize {
            return Err(Error::InvalidField {
                what: "brownie offset-bank entry count",
                value: cnt as u64,
            });
        }
        let hdr = self.header_size();
        let expected_end = hdr.checked_add(self.payload.len()).ok_or(Error::InvalidField {
            what: "brownie offset-bank size overflow",
            value: self.payload.len() as u64,
        })?;
        if self.end_offset as usize != expected_end || (self.end_offset & 3) != 0 {
            return Err(Error::InvalidField {
                what: "brownie offset-bank end_offset mismatch",
                value: self.end_offset as u64,
            });
        }
        let mut payloads: Vec<&[u8]> = vec![&[]; cnt];
        for entry in self.extract_entries() {
            payloads[entry.index] = entry.data;
        }
        let spec = brownie_offset_spec(cnt);
        let header = (cnt as u32).to_le_bytes();
        let mut out = pack_counted_offset_array(&spec, &PackPolicy::TIGHT, &header, &payloads)
            .map_err(|_| Error::InvalidField {
                what: "brownie offset-bank pack_counted_offset_array",
                value: cnt as u64,
            })?;
        // Preserve empty (`0`) slots verbatim in the offset array.
        for (i, &off) in self.offsets.iter().enumerate() {
            if off == 0 {
                let p = 4 + i * 4;
                out[p..p + 4].copy_from_slice(&0u32.to_le_bytes());
            }
        }
        Ok(out)
    }
}

#[inline]
const fn brownie_offset_spec(count: usize) -> CountedOffsetArraySpec {
    CountedOffsetArraySpec::new(
        4,
        count,
        IntWidth::U32,
        Endian::Little,
        MAX_COUNT as usize + 1,
    )
    .with_count_adjust(1)
    .with_has_eof_sentinel(true)
    .with_skip_zero_entries(true)
    .with_order_policy(OffsetOrderPolicy::RequireMonotonic)
}

#[inline]
fn read_u32_le(data: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([data[off], data[off + 1], data[off + 2], data[off + 3]])
}

/// Validate a candidate offset bank at `data[off..]` and return `Some((cnt, hdr, end_off))`.
fn validate_header_at(data: &[u8], off: usize) -> Option<(usize, usize, usize)> {
    if off.checked_add(24)? > data.len() {
        return None;
    }
    let cnt_u32 = read_u32_le(data, off);
    if !(MIN_COUNT..=MAX_COUNT).contains(&cnt_u32) {
        return None;
    }
    let cnt = cnt_u32 as usize;
    let hdr = 4usize.checked_mul(cnt.checked_add(2)?)?;
    if off.checked_add(hdr)? >= data.len() {
        return None;
    }
    let end_off = read_u32_le(data, off + 4 + cnt * 4) as usize;
    if end_off <= hdr || off.checked_add(end_off)? > data.len() || (end_off & 3) != 0 {
        return None;
    }

    let spans = brownie_offset_spec(cnt)
        .parse(&data[off..off + end_off])
        .ok()?;
    if spans.len() < MIN_NON_EMPTY {
        return None;
    }
    let first_nz = spans[0].offset as usize;
    let last_nz = spans.last()?.offset as usize;
    if first_nz != hdr || last_nz == first_nz || spans.iter().any(|s| (s.offset & 3) != 0) {
        return None;
    }
    Some((cnt, hdr, end_off))
}

/// Parse a `studio.brownie-offset-bank` archive starting at byte 0 of `slice`.
pub fn parse(slice: &[u8]) -> Result<BrownieOffsetBank> {
    let (cnt, hdr, end_off) = validate_header_at(slice, 0).ok_or(Error::InvalidField {
        what: "brownie offset-bank header validation failed",
        value: slice.len() as u64,
    })?;
    let mut offsets = Vec::with_capacity(cnt);
    for i in 0..cnt {
        offsets.push(u32_at(slice, 4 + i * 4)?);
    }
    let payload = slice[hdr..end_off].to_vec();
    Ok(BrownieOffsetBank {
        offsets,
        end_offset: end_off as u32,
        payload,
        consumed_end: end_off,
    })
}

/// Scan a GBA ROM image for pointer-anchored `studio.brownie-offset-bank` archives.
#[must_use]
pub fn scan_brownie_offset_banks(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let n = rom.len();
    if n < 24 {
        return Vec::new();
    }
    let hi = ROM_BASE.saturating_add(n.min(0x0200_0000) as u32);

    // 1. Collect all unique 4-byte aligned ROM pointer targets.
    let mut ptrs = Vec::new();
    let u32_end = n & !3;
    let mut pos = 0usize;
    while pos < u32_end {
        let v = read_u32_le(rom, pos);
        if v > ROM_BASE && v < hi && (v & 3) == 0 {
            ptrs.push((v - ROM_BASE) as usize);
        }
        pos += 4;
    }
    ptrs.sort_unstable();
    ptrs.dedup();

    // 2. Validate each pointer-anchored candidate.
    let mut found = Vec::new();
    for off in ptrs {
        if let Some((_, _, end_off)) = validate_header_at(rom, off) {
            found.push(DetectedFormatExtent {
                format_id: FORMAT_ID_BROWNIE_OFFSET_BANK,
                subkind: "brownie_offset_bank",
                offset: off,
                size: end_off,
            });
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_synthetic_bank(entries: &[Option<&[u8]>]) -> Vec<u8> {
        let cnt = entries.len();
        let hdr = 4 * (cnt + 2);
        let mut offsets = Vec::with_capacity(cnt);
        let mut payload = Vec::new();
        for entry in entries {
            match entry {
                None => offsets.push(0u32),
                Some(bytes) => {
                    offsets.push((hdr + payload.len()) as u32);
                    payload.extend_from_slice(bytes);
                    while payload.len() % 4 != 0 {
                        payload.push(0);
                    }
                }
            }
        }
        let end_off = (hdr + payload.len()) as u32;
        let mut out = Vec::with_capacity(end_off as usize);
        out.extend_from_slice(&(cnt as u32).to_le_bytes());
        for o in offsets {
            out.extend_from_slice(&o.to_le_bytes());
        }
        out.extend_from_slice(&end_off.to_le_bytes());
        out.extend_from_slice(&payload);
        out
    }

    #[test]
    fn scan_parse_extract_and_roundtrip_synthetic_bank() {
        let bank = build_synthetic_bank(&[
            Some(&[0x10, 0x04, 0x00, 0x00, 0xAA, 0xBB, 0xCC, 0xDD]),
            None,
            Some(&[0x01, 0x02, 0x03, 0x04]),
            Some(&[0xDE, 0xAD, 0xBE, 0xEF, 0x11, 0x22, 0x33, 0x44]),
            None,
        ]);

        let bank_off = 0x200usize;
        let mut rom = vec![0u8; bank_off];
        // Write ROM pointer to bank_off at 0x40
        rom[0x40..0x44].copy_from_slice(&(ROM_BASE + bank_off as u32).to_le_bytes());
        rom.extend_from_slice(&bank);
        rom.extend_from_slice(&[0xFFu8; 0x80]);

        let found = scan_brownie_offset_banks(&rom);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].format_id, FORMAT_ID_BROWNIE_OFFSET_BANK);
        assert_eq!(found[0].offset, bank_off);
        assert_eq!(found[0].size, bank.len());

        let slice = &rom[found[0].offset..found[0].offset + found[0].size];
        let parsed = parse(slice).expect("parse synthetic brownie bank");
        assert_eq!(parsed.count(), 5);
        assert_eq!(parsed.non_empty_count(), 3);
        assert_eq!(parsed.consumed_end(), bank.len());
        assert_eq!(parsed.to_bytes().expect("repack"), slice);

        let extracted = parsed.extract_entries();
        assert_eq!(extracted.len(), 3);
        assert_eq!(extracted[0].index, 0);
        assert_eq!(
            extracted[0].data,
            &[0x10, 0x04, 0x00, 0x00, 0xAA, 0xBB, 0xCC, 0xDD]
        );
        assert_eq!(extracted[1].index, 2);
        assert_eq!(extracted[1].data, &[0x01, 0x02, 0x03, 0x04]);
        assert_eq!(extracted[2].index, 3);
        assert_eq!(
            extracted[2].data,
            &[0xDE, 0xAD, 0xBE, 0xEF, 0x11, 0x22, 0x33, 0x44]
        );
    }

    #[test]
    fn unreferenced_bank_not_detected_by_scanner() {
        let bank = build_synthetic_bank(&[
            Some(&[1, 2, 3, 4]),
            Some(&[5, 6, 7, 8]),
            Some(&[9, 10, 11, 12]),
            None,
        ]);
        let mut rom = vec![0u8; 0x200];
        rom.extend_from_slice(&bank);
        // No 0x0800_0200 pointer in rom -> scanner must return empty
        assert!(scan_brownie_offset_banks(&rom).is_empty());
    }

    #[test]
    fn rejects_invalid_counts_and_non_monotonic_offsets() {
        // Count < 4 rejected
        let small = build_synthetic_bank(&[Some(&[1, 2, 3, 4]), Some(&[5, 6, 7, 8])]);
        assert!(parse(&small).is_err());

        // Non-monotonic offsets rejected
        let mut bad = build_synthetic_bank(&[
            Some(&[1, 2, 3, 4]),
            Some(&[5, 6, 7, 8]),
            Some(&[9, 10, 11, 12]),
            Some(&[13, 14, 15, 16]),
        ]);
        // Swap offsets[1] and offsets[2]
        let o1 = bad[8..12].to_vec();
        let o2 = bad[12..16].to_vec();
        bad[8..12].copy_from_slice(&o2);
        bad[12..16].copy_from_slice(&o1);
        assert!(parse(&bad).is_err());

        // Unaligned end_offset rejected
        let mut unaligned = build_synthetic_bank(&[
            Some(&[1, 2, 3, 4]),
            Some(&[5, 6, 7, 8]),
            Some(&[9, 10, 11, 12]),
            Some(&[13, 14, 15, 16]),
        ]);
        let end_pos = 4 + 4 * 4;
        let bad_end = u32::from_le_bytes(unaligned[end_pos..end_pos + 4].try_into().unwrap()) - 1;
        unaligned[end_pos..end_pos + 4].copy_from_slice(&bad_end.to_le_bytes());
        assert!(parse(&unaligned).is_err());
    }
}
