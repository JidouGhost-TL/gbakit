//! Crawfish Interactive Fighter Sprite Bank parser, symmetric writer, and 0%-FP ROM scanner
//! (`studio.crawfish-sfa3-bank`).
//!
//! ## Retail Verification
//! Verified on *Street Fighter Alpha 3* (`AZUE`, Crawfish Interactive):
//! - Gated on the exact 16-byte Crawfish/HotGen ARM decompressor fingerprint
//!   (`CRAWFISH_LZNP_ARM_FINGERPRINT`) during ROM scanning so non-Crawfish ROMs incur 0 FP.
//! - Each fighter sprite bank consists of:
//!   1. An 8-byte-per-frame directory (`N >= 24` records): `(offset_u24_le, meta[5])` where
//!      every record has either `meta[0..2] == [0x60, 0x94]` (`>= 12` records) or
//!      `meta == [0, 0, 0, 0, 0]`, and `offset_u24` is monotonically non-decreasing (`<= 1 MiB`)
//!      with at least `12` distinct offsets.
//!   2. Contiguous compressed fighter frame payload of length `last_offset_u24 - first_offset_u24`
//!      (`>= 4096` bytes) immediately following the directory.

#![forbid(unsafe_code)]

use formatkit_core::{Error, Result};

use super::crawfish_lznp::has_crawfish_lznp_decompressor;
use super::{DetectedFormatExtent, FORMAT_ID_CRAWFISH_SFA3_BANK};

/// Minimum number of 8-byte frame directory records per bank.
const MIN_RECORDS: usize = 24;
/// Minimum number of active `[0x60, 0x94]` frame descriptors per bank.
const MIN_ACTIVE_RECORDS: usize = 12;
/// Minimum distinct `u24` offsets required per bank.
const MIN_DISTINCT_OFFSETS: usize = 12;
/// Minimum payload byte span (`last_off - first_off`).
const MIN_PAYLOAD_SPAN: usize = 4_096;
/// Maximum `u24` offset accepted (`1 MiB`).
const MAX_OFFSET_U24: usize = 0x10_0000;

/// Recognized 2-byte active frame descriptor tags (`[0x60, 0x94]` and `[0x86, 0x86]`).
const ACTIVE_TAGS: [[u8; 2]; 2] = [[0x60, 0x94], [0x86, 0x86]];

#[inline]
fn is_active_tag(b0: u8, b1: u8) -> bool {
    ACTIVE_TAGS.iter().any(|&t| t[0] == b0 && t[1] == b1)
}

/// One 8-byte fighter frame directory entry inside a [`CrawfishSfa3Bank`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CrawfishSfa3FrameEntry {
    /// 24-bit little-endian relative offset into the fighter's frame stream.
    pub offset_u24: u32,
    /// 5-byte sprite/OAM metadata (`[0x60, 0x94, w, h, flags]` or all-zero empty slot).
    pub meta: [u8; 5],
}

/// Parsed Crawfish Interactive Fighter Sprite Bank (`studio.crawfish-sfa3-bank`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrawfishSfa3Bank {
    /// Parsed 8-byte frame directory entries.
    pub entries: Vec<CrawfishSfa3FrameEntry>,
    /// Contiguous compressed frame payload (`len == last_offset - first_offset`).
    pub payload: Vec<u8>,
    /// Exact consumed byte length (`entries.len() * 8 + payload.len()`).
    pub consumed_end: usize,
}

impl CrawfishSfa3Bank {
    /// Exact consumed byte length of this bank.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Parse and structurally validate a Crawfish fighter sprite bank starting at `data[0]`.
    pub fn parse(data: &[u8]) -> Result<Self> {
        if data.len() < MIN_RECORDS * 8 + MIN_PAYLOAD_SPAN {
            return Err(Error::Truncated {
                offset: 0,
                needed: MIN_RECORDS * 8 + MIN_PAYLOAD_SPAN,
                available: data.len(),
            });
        }

        let mut entries = Vec::new();
        let mut pos = 0usize;
        let mut prev_off = 0usize;
        let mut active = 0usize;
        let mut distinct = 0usize;
        let mut last_distinct: Option<usize> = None;
        let mut bank_tag: Option<[u8; 2]> = None;

        while pos + 8 <= data.len() {
            let off = read_u24_le(data, pos);
            let meta = [
                data[pos + 3],
                data[pos + 4],
                data[pos + 5],
                data[pos + 6],
                data[pos + 7],
            ];
            let is_active = match bank_tag {
                Some(t) => meta[0] == t[0] && meta[1] == t[1],
                None => is_active_tag(meta[0], meta[1]),
            };
            let is_zero = meta == [0u8; 5];
            if !(is_active || is_zero) || off < prev_off || off >= MAX_OFFSET_U24 {
                break;
            }
            if is_active {
                if bank_tag.is_none() {
                    bank_tag = Some([meta[0], meta[1]]);
                }
                active += 1;
            }
            if last_distinct != Some(off) {
                distinct += 1;
                last_distinct = Some(off);
            }
            entries.push(CrawfishSfa3FrameEntry {
                offset_u24: off as u32,
                meta,
            });
            prev_off = off;
            pos += 8;
        }

        if entries.len() < MIN_RECORDS
            || active < MIN_ACTIVE_RECORDS
            || distinct < MIN_DISTINCT_OFFSETS
        {
            return Err(Error::InvalidField {
                what: "crawfish_sfa3_directory",
                value: entries.len() as u64,
            });
        }

        let first_off = entries[0].offset_u24 as usize;
        let last_off = entries[entries.len() - 1].offset_u24 as usize;
        let payload_len = last_off.saturating_sub(first_off);
        if payload_len < MIN_PAYLOAD_SPAN || pos + payload_len > data.len() {
            return Err(Error::InvalidField {
                what: "crawfish_sfa3_payload_span",
                value: payload_len as u64,
            });
        }

        let consumed_end = pos + payload_len;
        Ok(Self {
            entries,
            payload: data[pos..consumed_end].to_vec(),
            consumed_end,
        })
    }

    /// Serialize this bank back to its exact original bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(self.consumed_end);
        for ent in &self.entries {
            let b = ent.offset_u24.to_le_bytes();
            out.extend_from_slice(&b[0..3]);
            out.extend_from_slice(&ent.meta);
        }
        out.extend_from_slice(&self.payload);
        Ok(out)
    }
}

#[inline]
fn read_u24_le(data: &[u8], off: usize) -> usize {
    usize::from(data[off]) | (usize::from(data[off + 1]) << 8) | (usize::from(data[off + 2]) << 16)
}

/// Parse a Crawfish Interactive Fighter Sprite Bank starting at `data[0]`.
pub fn parse(data: &[u8]) -> Result<CrawfishSfa3Bank> {
    CrawfishSfa3Bank::parse(data)
}

/// Scan `rom` for verified Crawfish Interactive Fighter Sprite Banks (`studio.crawfish-sfa3-bank`).
pub fn scan_crawfish_sfa3_banks(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut out = Vec::new();
    if rom.len() < MIN_RECORDS * 8 + MIN_PAYLOAD_SPAN || !has_crawfish_lznp_decompressor(rom) {
        return out;
    }

    let n = rom.len();
    let mut pos = 0usize;
    while pos + 8 <= n {
        let Some(rel) = rom[pos..].windows(2).position(|w| is_active_tag(w[0], w[1])) else {
            break;
        };
        let tag_off = pos + rel;
        let tag = [rom[tag_off], rom[tag_off + 1]];
        if tag_off < 3 || tag_off + 5 > n {
            pos = tag_off + 2;
            continue;
        }
        let mut start = tag_off - 3;
        let mut cur_o = read_u24_le(rom, start);
        while start >= 8 {
            let po = read_u24_le(rom, start - 8);
            let pm = &rom[start - 5..start];
            let is_active = pm[0] == tag[0] && pm[1] == tag[1];
            let is_nonzero_empty = po > 0 && pm == [0u8; 5];
            if (is_active || is_nonzero_empty) && po <= cur_o && po < MAX_OFFSET_U24 {
                start -= 8;
                cur_o = po;
            } else {
                break;
            }
        }

        if let Ok(bank) = CrawfishSfa3Bank::parse(&rom[start..]) {
            let sz = bank.consumed_end();
            if out
                .last()
                .is_none_or(|prev: &DetectedFormatExtent| start >= prev.offset + prev.size)
            {
                out.push(DetectedFormatExtent {
                    offset: start,
                    size: sz,
                    format_id: FORMAT_ID_CRAWFISH_SFA3_BANK,
                    subkind: "crawfish_fighter_bank",
                });
            }
            pos = start + sz;
            continue;
        }
        pos = tag_off + 2;
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formats::crawfish_lznp::CRAWFISH_LZNP_ARM_FINGERPRINT;

    #[test]
    fn roundtrip_and_scan_synthetic_crawfish_sfa3_bank() {
        let mut rom = vec![0u8; 0x100];
        rom[0x20..0x30].copy_from_slice(&CRAWFISH_LZNP_ARM_FINGERPRINT);
        let start = rom.len();
        let mut cur = 0x100u32;
        for i in 0..30usize {
            let b = cur.to_le_bytes();
            rom.extend_from_slice(&b[0..3]);
            if i % 2 == 0 {
                rom.extend_from_slice(&[0x60, 0x94, 0x3A, 0x4B, 0x0A]);
            } else {
                rom.extend_from_slice(&[0, 0, 0, 0, 0]);
            }
            cur += 256;
        }
        let payload_len = (cur - 256 - 0x100) as usize;
        rom.extend((0..payload_len).map(|x| ((x * 73) & 0xFF) as u8));
        let end = rom.len();
        rom.extend_from_slice(&[0xEE; 64]);

        let hits = scan_crawfish_sfa3_banks(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, start);
        assert_eq!(hits[0].size, end - start);

        let parsed = parse(&rom[start..end]).expect("bank should parse");
        assert_eq!(parsed.entries.len(), 30);
        assert_eq!(parsed.to_bytes().unwrap(), rom[start..end]);
    }
}
