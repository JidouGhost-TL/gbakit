//! Brownie Brown Wrapping-u16 Offset-Table Archive parser, extractor,
//! byte-identical writer, and pointer-anchored ROM scanner (`studio.brownie-u16-bank`).
//!
//! Verified via clean-room disassembly of *Sword of Mana* (`AVSE`, `_DAT_08003eb0`),
//! *Magical Vacation* (`AMVJ`), and *Mother 3* (`A3UJ`).
//!
//! ## Binary Layout (little-endian)
//! Two mutually exclusive 4-byte header variants followed by an identical wrapping-u16
//! offset array:
//! - **Variant A (`FlagsZeroCount16`)**: `+0x00: u16 flags (0)`, `+0x02: u16 count (4..=20000)`.
//!   Used for the main 16-bit dialogue/script banks in *Sword of Mana* (`0xCAF6F0`, 4,372 entries,
//!   `603,599 B`) and *Magical Vacation* (`0x629A2C`, 6,000 entries, `455,788 B`).
//! - **Variant B (`Count32`)**: `+0x00: u32 count (4..=20000)` (`u16[0] >= 4`, `u16[1] == 0`).
//!   Used for sub-banks in *Sword of Mana* and *Mother 3*.
//! - `+0x04`: `u16 wrapped_offsets[count + 1]`:
//!   - `wrapped_offsets[0] == ((4 + (count + 1) * 2) & 0xFFFF) as u16`
//!   - Walking `i = 1..=count`, whenever `wrapped_offsets[i] < wrapped_offsets[i - 1]`,
//!     the 16-bit carry counter increments by `0x10000`.
//!   - Absolute relative offset of entry `i` is `(wraps_i << 16) + wrapped_offsets[i]`.
//!   - Exact archive byte length is `end_offset = (wraps_count << 16) + wrapped_offsets[count]`.

#![forbid(unsafe_code)]

use std::collections::BTreeSet;

use formatkit_core::{u16_at, u32_at, Error, Result};

use super::{DetectedFormatExtent, FORMAT_ID_BROWNIE_U16_BANK};
use crate::{HEADER_SIZE, ROM_BUS_BASE};

/// Minimum number of entries in a valid Brownie Brown wrapping-u16 bank.
pub const MIN_COUNT: usize = 4;

/// Maximum number of entries in a valid Brownie Brown wrapping-u16 bank.
pub const MAX_COUNT: usize = 20_000;

/// Maximum total archive byte length (`4 MiB`).
pub const MAX_TOTAL_LEN: usize = 0x0040_0000;

/// Header layout variant for `studio.brownie-u16-bank`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrownieU16HeaderKind {
    /// `+0x00: u16 flags (0)`, `+0x02: u16 count`.
    FlagsZeroCount16,
    /// `+0x00: u32 count`.
    Count32,
}

/// A single extracted entry slice from a `studio.brownie-u16-bank` archive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BrownieU16Entry<'a> {
    /// Logical entry index (`0..count`).
    pub index: usize,
    /// Unwrapped relative byte offset from the start of the bank.
    pub rel_offset: usize,
    /// Raw entry payload slice.
    pub data: &'a [u8],
}

/// Parsed `studio.brownie-u16-bank` archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrownieU16Bank {
    /// Header layout variant.
    pub header_kind: BrownieU16HeaderKind,
    /// Unwrapped relative byte offsets (`len == count + 1`, last element == `consumed_end`).
    pub offsets: Vec<usize>,
    /// Number of 64 KiB wrap-arounds observed across the u16 offset table.
    pub wrap_count: usize,
    /// Exact raw archive bytes (`len == consumed_end`).
    pub raw: Vec<u8>,
    /// Exact consumed byte length.
    pub consumed_end: usize,
}

impl BrownieU16Bank {
    /// Exact consumed byte length of this archive.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Number of logical entries (`offsets.len() - 1`).
    #[must_use]
    pub fn count(&self) -> usize {
        self.offsets.len().saturating_sub(1)
    }

    /// Extract all entries as `(index, rel_offset, data)` slices.
    #[must_use]
    pub fn extract_entries(&self) -> Vec<BrownieU16Entry<'_>> {
        let cnt = self.count();
        let mut out = Vec::with_capacity(cnt);
        for i in 0..cnt {
            let start = self.offsets[i];
            let end = self.offsets[i + 1];
            out.push(BrownieU16Entry {
                index: i,
                rel_offset: start,
                data: &self.raw[start..end],
            });
        }
        out
    }

    /// Re-serialize this archive into its exact byte representation.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let cnt = self.count();
        let hdr_end = 4 + (cnt + 1) * 2;
        let mut out = Vec::with_capacity(self.consumed_end);
        match self.header_kind {
            BrownieU16HeaderKind::FlagsZeroCount16 => {
                out.extend_from_slice(&0u16.to_le_bytes());
                out.extend_from_slice(&(cnt as u16).to_le_bytes());
            }
            BrownieU16HeaderKind::Count32 => {
                out.extend_from_slice(&(cnt as u32).to_le_bytes());
            }
        }
        for &off in &self.offsets {
            out.extend_from_slice(&((off & 0xFFFF) as u16).to_le_bytes());
        }
        out.extend_from_slice(&self.raw[hdr_end..self.consumed_end]);
        out
    }
}

/// Parse and structurally verify a `studio.brownie-u16-bank` archive at `data[0..]`.
pub fn parse(data: &[u8]) -> Result<BrownieU16Bank> {
    if data.len() < 12 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 12,
            available: data.len(),
        });
    }
    let w0 = u16_at(data, 0)?;
    let w1 = u16_at(data, 2)?;
    let (header_kind, count) = if w0 == 0 && (MIN_COUNT..=MAX_COUNT).contains(&(w1 as usize)) {
        (BrownieU16HeaderKind::FlagsZeroCount16, w1 as usize)
    } else if w1 == 0 && (MIN_COUNT..=MAX_COUNT).contains(&(w0 as usize)) {
        (BrownieU16HeaderKind::Count32, w0 as usize)
    } else {
        return Err(Error::InvalidField {
            what: "brownie_u16_bank.header",
            value: (u64::from(w1) << 16) | u64::from(w0),
        });
    };

    let hdr_end = 4 + (count + 1) * 2;
    if data.len() < hdr_end {
        return Err(Error::Truncated {
            offset: 4,
            needed: (count + 1) * 2,
            available: data.len().saturating_sub(4),
        });
    }

    let o0 = u16_at(data, 4)?;
    if o0 != (hdr_end & 0xFFFF) as u16 {
        return Err(Error::InvalidField {
            what: "brownie_u16_bank.offset0",
            value: u64::from(o0),
        });
    }

    let mut wraps = hdr_end >> 16;
    let mut prev = o0;
    let mut offsets = Vec::with_capacity(count + 1);
    offsets.push(hdr_end);

    let mut non_empty = 0usize;
    for i in 1..=count {
        let v = u16_at(data, 4 + i * 2)?;
        if v < prev {
            wraps += 1;
        }
        let abs = (wraps << 16) + usize::from(v);
        if abs > offsets[i - 1] {
            non_empty += 1;
        }
        offsets.push(abs);
        prev = v;
    }

    let total_len = offsets[count];
    if total_len <= hdr_end || total_len > MAX_TOTAL_LEN || total_len > data.len() {
        return Err(Error::InvalidField {
            what: "brownie_u16_bank.total_len",
            value: total_len as u64,
        });
    }
    if non_empty < 2 {
        return Err(Error::InvalidField {
            what: "brownie_u16_bank.non_empty",
            value: non_empty as u64,
        });
    }
    let max_wraps = count / 2 + 2;
    if wraps > max_wraps {
        return Err(Error::InvalidField {
            what: "brownie_u16_bank.wrap_count",
            value: wraps as u64,
        });
    }
    let payload_len = total_len - hdr_end;
    if payload_len < count * 2 || payload_len > count * 4096 {
        return Err(Error::InvalidField {
            what: "brownie_u16_bank.avg_entry_len",
            value: (payload_len / count) as u64,
        });
    }

    Ok(BrownieU16Bank {
        header_kind,
        offsets,
        wrap_count: wraps,
        raw: data[..total_len].to_vec(),
        consumed_end: total_len,
    })
}

/// Scan a GBA ROM image for pointer-anchored `studio.brownie-u16-bank` archives.
pub fn scan_brownie_u16_banks(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let n = rom.len();
    if n < HEADER_SIZE + 64 {
        return Vec::new();
    }
    let rom_end_addr = ROM_BUS_BASE + n as u32;

    // Collect all 4-byte aligned ROM bus pointers (`0x0800_0000 + off`).
    let mut ptr_targets: BTreeSet<usize> = BTreeSet::new();
    let mut pos = HEADER_SIZE;
    while pos + 4 <= n {
        let v = u32_at(rom, pos).unwrap_or(0);
        if v >= ROM_BUS_BASE + HEADER_SIZE as u32 && v < rom_end_addr && (v & 3) == 0 {
            ptr_targets.insert((v - ROM_BUS_BASE) as usize);
        }
        pos += 4;
    }

    let mut raw_hits: Vec<DetectedFormatExtent> = Vec::new();
    for off in ptr_targets {
        if let Ok(bank) = parse(&rom[off..]) {
            raw_hits.push(DetectedFormatExtent {
                offset: off,
                size: bank.consumed_end(),
                format_id: FORMAT_ID_BROWNIE_U16_BANK,
                subkind: match bank.header_kind {
                    BrownieU16HeaderKind::FlagsZeroCount16 => "brownie_u16_flags0",
                    BrownieU16HeaderKind::Count32 => "brownie_u16_count32",
                },
            });
        }
    }

    raw_hits.sort_by(|a, b| a.offset.cmp(&b.offset).then_with(|| b.size.cmp(&a.size)));
    let mut dedup: Vec<DetectedFormatExtent> = Vec::with_capacity(raw_hits.len());
    let mut last_end = 0usize;
    for h in raw_hits {
        if h.offset >= last_end {
            last_end = h.offset + h.size;
            dedup.push(h);
        }
    }
    dedup
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_flags_zero_wrapping_u16_bank() {
        // Build a synthetic bank that wraps past 64 KiB!
        let count = 20usize;
        let hdr_end = 4 + (count + 1) * 2; // 46
        let entry_len = 4000usize; // 20 * 4000 = 80,000 > 65,536 -> wraps once!
        let total_len = hdr_end + count * entry_len;
        let mut buf = vec![0u8; total_len];
        buf[0..2].copy_from_slice(&0u16.to_le_bytes());
        buf[2..4].copy_from_slice(&(count as u16).to_le_bytes());
        for i in 0..=count {
            let abs = hdr_end + i * entry_len;
            buf[4 + i * 2..6 + i * 2].copy_from_slice(&((abs & 0xFFFF) as u16).to_le_bytes());
        }
        for i in 0..count {
            let start = hdr_end + i * entry_len;
            buf[start] = (i as u8) + 1;
        }

        let bank = parse(&buf).unwrap();
        assert_eq!(bank.header_kind, BrownieU16HeaderKind::FlagsZeroCount16);
        assert_eq!(bank.count(), count);
        assert_eq!(bank.wrap_count, 1);
        assert_eq!(bank.consumed_end(), total_len);
        assert_eq!(bank.to_bytes(), buf);
        let entries = bank.extract_entries();
        assert_eq!(entries.len(), count);
        assert_eq!(entries[9].data[0], 10);

        let mut rom = vec![0u8; total_len + 0x2000];
        let bank_off = 0x1000usize;
        rom[0x200..0x204].copy_from_slice(&(ROM_BUS_BASE + bank_off as u32).to_le_bytes());
        rom[bank_off..bank_off + total_len].copy_from_slice(&buf);
        let hits = scan_brownie_u16_banks(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, bank_off);
        assert_eq!(hits[0].size, total_len);
    }
}
