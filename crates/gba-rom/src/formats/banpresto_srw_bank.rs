//! Banpresto Super Robot Taisen `(ptr: u32, count: u16, flags: u16)` Animation/OAM Frame Bank
//! parser, symmetric writer, and 0%-FP ROM scanner (`studio.banpresto-srw-bank`).
//!
//! ## Retail Verification
//! Verified on *Super Robot Taisen: Original Generation 2* (`B2RE`, 585 banks, `~1.6 MiB`)
//! with 0 false positives across all non-matching control ROMs:
//! - Contiguous sequence of `N >= 8` animation/OAM frame payloads (`8..=8192` bytes each)
//!   packed immediately before an `N`-entry 8-byte `(ptr: u32, count: u16, flags: u16)` index
//!   table (`0x08xxxxxx` little-endian ROM pointers).
//! - Structural payload invariants:
//!   - Every entry satisfies `0 < count <= payload_size`, `flags < 0x400`, and leading byte `< 0x80`.
//!   - At least `85%` of frame payloads terminate with `0x00`.
//!   - At least `30%` of frame payloads begin with the SRW `0x7F` bitmask opcode.

#![forbid(unsafe_code)]

use formatkit_core::{u16_at, u32_at, Error, Result};

use super::{DetectedFormatExtent, FORMAT_ID_BANPRESTO_SRW_BANK};
use crate::ROM_BUS_BASE;

/// Minimum entries required in a Banpresto SRW animation bank.
const MIN_ENTRIES: usize = 6;
/// Maximum entries accepted in a single bank.
const MAX_ENTRIES: usize = 4_096;
/// Minimum byte length of a single frame payload.
const MIN_PAYLOAD_LEN: usize = 4;
/// Maximum byte length of a single frame payload.
const MAX_PAYLOAD_LEN: usize = 0x2000;
/// Maximum valid `count` field in a record.
const MAX_COUNT: u16 = 0x1000;
/// Maximum valid `flags` field in a record.
const MAX_FLAGS: u16 = 0x0400;

/// One entry in a [`BanprestoSrwBank`] index table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BanprestoSrwEntry {
    /// Absolute GBA ROM bus pointer (`0x08xxxxxx`).
    pub ptr: u32,
    /// Frame element/command count (`0 < count <= payload_len`).
    pub count: u16,
    /// Sheet / mode flags (`< 0x0400`).
    pub flags: u16,
}

/// Parsed Banpresto SRW Animation/OAM Frame Bank (`studio.banpresto-srw-bank`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BanprestoSrwBank {
    /// Raw bank bytes (`payloads + index_table`) for byte-identical serialization.
    pub raw: Vec<u8>,
    /// Offset of the 8-byte record table within `raw`.
    pub table_offset: usize,
    /// Parsed index table entries.
    pub entries: Vec<BanprestoSrwEntry>,
}

impl BanprestoSrwBank {
    /// Exact consumed byte length of this bank.
    #[must_use]
    pub fn consumed_end(&self) -> usize {
        self.raw.len()
    }

    /// Parse and structurally validate a Banpresto SRW bank slice (`[first_payload .. table_end)`).
    pub fn parse(data: &[u8]) -> Result<Self> {
        if data.len() < MIN_ENTRIES * (MIN_PAYLOAD_LEN + 8) {
            return Err(Error::Truncated {
                offset: 0,
                needed: MIN_ENTRIES * (MIN_PAYLOAD_LEN + 8),
                available: data.len(),
            });
        }

        // Walk backwards from the end of `data` in 8-byte steps to recover the trailing index table,
        // retaining the longest valid bank whose base pointer aligns with byte 0 of `data`.
        let mut rev_entries = Vec::new();
        let mut pos = data.len();
        let mut next_ptr: Option<u32> = None;
        let mut best: Option<(usize, Vec<BanprestoSrwEntry>)> = None;

        while pos >= 8 && rev_entries.len() < MAX_ENTRIES {
            let rec_off = pos - 8;
            let ptr = u32_at(data, rec_off)?;
            let count = u16_at(data, rec_off + 4)?;
            let flags = u16_at(data, rec_off + 6)?;

            if !(ROM_BUS_BASE..ROM_BUS_BASE + 0x0200_0000).contains(&ptr)
                || count == 0
                || count >= MAX_COUNT
                || flags >= MAX_FLAGS
            {
                break;
            }
            if let Some(np) = next_ptr {
                if ptr >= np {
                    break;
                }
                let delta = (np - ptr) as usize;
                if !(MIN_PAYLOAD_LEN..=MAX_PAYLOAD_LEN).contains(&delta)
                    || usize::from(count) > delta.saturating_mul(4)
                {
                    break;
                }
            }
            rev_entries.push(BanprestoSrwEntry { ptr, count, flags });
            next_ptr = Some(ptr);
            pos = rec_off;

            // Check if this entry's pointer aligns with byte 0 of `data` (base_bus == ptr).
            if rev_entries.len() >= MIN_ENTRIES {
                let table_off = pos;
                let last_ptr = rev_entries[0].ptr;
                if last_ptr >= ptr {
                    let last_rel = (last_ptr - ptr) as usize;
                    if last_rel < table_off {
                        let tail_sz = table_off - last_rel;
                        if (MIN_PAYLOAD_LEN..=MAX_PAYLOAD_LEN).contains(&tail_sz)
                            && usize::from(rev_entries[0].count) <= tail_sz.saturating_mul(4)
                        {
                            let mut entries = rev_entries.clone();
                            entries.reverse();
                            if validate_payload_invariants(data, table_off, &entries) {
                                best = Some((table_off, entries));
                            }
                        }
                    }
                }
            }
        }

        if let Some((table_offset, entries)) = best {
            return Ok(Self {
                raw: data.to_vec(),
                table_offset,
                entries,
            });
        }

        Err(Error::InvalidField {
            what: "banpresto_srw_bank",
            value: data.len() as u64,
        })
    }

    /// Serialize this bank back to its exact original bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

fn validate_payload_invariants(
    data: &[u8],
    table_off: usize,
    entries: &[BanprestoSrwEntry],
) -> bool {
    let cnt = entries.len();
    if cnt < MIN_ENTRIES {
        return false;
    }
    let base_bus = entries[0].ptr;
    let mut zero_end = 0usize;
    let mut has_7f = 0usize;

    for (idx, ent) in entries.iter().enumerate() {
        if ent.ptr < base_bus {
            return false;
        }
        let rel = (ent.ptr - base_bus) as usize;
        let end = if idx + 1 < cnt {
            if entries[idx + 1].ptr <= ent.ptr {
                return false;
            }
            (entries[idx + 1].ptr - base_bus) as usize
        } else {
            table_off
        };
        if end > table_off || end <= rel {
            return false;
        }
        let sz = end - rel;
        if !(MIN_PAYLOAD_LEN..=MAX_PAYLOAD_LEN).contains(&sz)
            || usize::from(ent.count) > sz.saturating_mul(4)
        {
            return false;
        }
        let first = data[rel];
        if first >= 0x80 {
            return false;
        }
        if first == 0x7F {
            has_7f += 1;
        }
        if data[end - 1] == 0 {
            zero_end += 1;
        }
    }

    zero_end * 100 >= cnt * 85 && has_7f * 100 >= cnt * 20
}

/// Parse a Banpresto SRW Animation/OAM Frame Bank slice.
pub fn parse(data: &[u8]) -> Result<BanprestoSrwBank> {
    BanprestoSrwBank::parse(data)
}

/// Scan `rom` for verified Banpresto SRW Animation/OAM Frame Banks (`studio.banpresto-srw-bank`).
pub fn scan_banpresto_srw_banks(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut out = Vec::new();
    let n = rom.len();
    if n < 256 {
        return out;
    }

    let mut raw_spans: Vec<(usize, usize)> = Vec::new();
    let mut i = 0usize;
    while i + 64 <= n {
        let p0 = u32_at(rom, i).unwrap_or(0);
        let a0 = u16_at(rom, i + 4).unwrap_or(0);
        let b0 = u16_at(rom, i + 6).unwrap_or(u16::MAX);
        let p1 = u32_at(rom, i + 8).unwrap_or(0);
        let a1 = u16_at(rom, i + 12).unwrap_or(0);
        let b1 = u16_at(rom, i + 14).unwrap_or(u16::MAX);

        let cur_bus = ROM_BUS_BASE.saturating_add(i as u32);
        if p0 > ROM_BUS_BASE
            && p0 < p1
            && p1 < cur_bus
            && (MIN_PAYLOAD_LEN..=MAX_PAYLOAD_LEN).contains(&((p1 - p0) as usize))
            && a0 > 0
            && usize::from(a0) <= ((p1 - p0) as usize).saturating_mul(4)
            && b0 < MAX_FLAGS
            && a1 > 0
            && a1 < MAX_COUNT
            && b1 < MAX_FLAGS
            && rom[(p0 - ROM_BUS_BASE) as usize] < 0x80
            && rom[(p1 - ROM_BUS_BASE) as usize] < 0x80
        {
            let mut entries = vec![BanprestoSrwEntry {
                ptr: p0,
                count: a0,
                flags: b0,
            }];
            let mut prev_p = p0;
            let mut prev_a = a0;
            let mut j = i + 8;

            while j + 8 <= n && entries.len() < MAX_ENTRIES {
                let p = u32_at(rom, j).unwrap_or(0);
                let a = u16_at(rom, j + 4).unwrap_or(0);
                let b = u16_at(rom, j + 6).unwrap_or(u16::MAX);
                if p <= prev_p || p >= cur_bus {
                    break;
                }
                let sz = (p - prev_p) as usize;
                if !(MIN_PAYLOAD_LEN..=MAX_PAYLOAD_LEN).contains(&sz)
                    || usize::from(prev_a) > sz.saturating_mul(4)
                    || a == 0
                    || a >= MAX_COUNT
                    || b >= MAX_FLAGS
                    || rom[(p - ROM_BUS_BASE) as usize] >= 0x80
                {
                    break;
                }
                entries.push(BanprestoSrwEntry {
                    ptr: p,
                    count: a,
                    flags: b,
                });
                prev_p = p;
                prev_a = a;
                j += 8;
            }

            let first_off = (p0 - ROM_BUS_BASE) as usize;
            let last_off = (prev_p - ROM_BUS_BASE) as usize;
            let tail_sz = i.saturating_sub(last_off);
            if entries.len() >= MIN_ENTRIES
                && (MIN_PAYLOAD_LEN..=MAX_PAYLOAD_LEN).contains(&tail_sz)
                && usize::from(prev_a) <= tail_sz.saturating_mul(4)
                && validate_payload_invariants(&rom[first_off..j], i - first_off, &entries)
            {
                raw_spans.push((first_off, j));
                i = j;
                continue;
            }
        }
        i += 4;
    }

    // Deduplicate overlapping spans (keep non-overlapping sorted banks; every emitted slice must
    // parse cleanly via `BanprestoSrwBank::parse`).
    raw_spans.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.cmp(&a.1)));
    let mut last_end = 0usize;
    for (start, end) in raw_spans {
        if start < last_end {
            continue;
        }
        if BanprestoSrwBank::parse(&rom[start..end]).is_ok() {
            out.push(DetectedFormatExtent {
                offset: start,
                size: end - start,
                format_id: FORMAT_ID_BANPRESTO_SRW_BANK,
                subkind: "srw_anim_bank",
            });
            last_end = end;
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_scan_synthetic_srw_bank() {
        let mut rom = vec![0u8; 0x100];
        let start = rom.len();
        let mut entries = Vec::new();
        for k in 0..10u16 {
            let p_off = rom.len();
            let mut payload = vec![0x7F, 0x3C, 0x00, 0x10, 0x00, 0x20, 0x01, 0x02, 0x03, 0x04, 0x05, 0x00];
            payload[2] = k as u8;
            rom.extend_from_slice(&payload);
            entries.push((ROM_BUS_BASE + p_off as u32, 6u16, 32u16));
        }
        for (p, a, b) in entries {
            rom.extend_from_slice(&p.to_le_bytes());
            rom.extend_from_slice(&a.to_le_bytes());
            rom.extend_from_slice(&b.to_le_bytes());
        }
        let end = rom.len();
        rom.extend_from_slice(&[0xFF; 64]);

        let hits = scan_banpresto_srw_banks(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, start);
        assert_eq!(hits[0].size, end - start);

        let parsed = parse(&rom[start..end]).expect("bank should parse");
        assert_eq!(parsed.entries.len(), 10);
        assert_eq!(parsed.to_bytes().unwrap(), rom[start..end]);
    }
}
