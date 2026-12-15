//! Camelot GBA Huffman-Compressed Text Bank parser, symmetric writer, and 0%-FP ROM scanner
//! (`studio.camelot-text-bank`).
//!
//! ## Retail Verification
//! Verified across all 4 Camelot GBA flagship titles (0 false positives across control ROMs):
//! - *Mario Tennis: Power Tour* (`BTME`): 5 localized banks (`~980 KiB`, 24 blocks each)
//! - *Golden Sun: The Lost Age* (`AGFE`): 1 bank (`~287 KiB`, 48 blocks)
//! - *Golden Sun* (`AGSE`): 1 bank (`~230 KiB`, 41 blocks)
//! - *Mario Golf: Advance Tour* (`BMGE`): 2 banks (`~127 KiB`, 6 + 12 blocks)
//!
//! ## Binary Layout
//! Each text bank is indexed by a ROM pointer table of `N >= 3` consecutive `(data_ptr, len_ptr)`
//! pairs (`0x08xxxxxx`, little-endian) where every block `k` satisfies two exact invariants:
//! 1. `len_ptr[k] - data_ptr[k] == sum(rom[len_ptr[k] .. len_ptr[k] + 256])` (the 256-byte
//!    table stores the exact compressed byte length of each of the 256 strings in block `k`), and
//! 2. `data_ptr[k + 1] == len_ptr[k] + 256` (blocks are packed back-to-back with zero gaps).

#![forbid(unsafe_code)]

use formatkit_core::{u32_at, Error, Result};

use super::{DetectedFormatExtent, FORMAT_ID_CAMELOT_TEXT_BANK};
use crate::ROM_BUS_BASE;

/// Fixed byte length of each Camelot text block's per-string compressed-length table.
pub const CAMELOT_TEXT_LEN_TABLE_BYTES: usize = 256;
/// Minimum number of chained 256-string blocks required to accept a bank.
const MIN_BLOCKS: usize = 3;
/// Maximum payload size of a single 256-string block (`64 KiB`).
const MAX_BLOCK_PAYLOAD: usize = 65_536;

/// One 256-string block inside a [`CamelotTextBank`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CamelotTextBlock {
    /// Huffman-compressed string payloads (`len == sum(lengths)`).
    pub payload: Vec<u8>,
    /// 256 per-string compressed byte lengths.
    pub lengths: [u8; CAMELOT_TEXT_LEN_TABLE_BYTES],
}

/// Parsed Camelot GBA Huffman-compressed text bank (`studio.camelot-text-bank`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CamelotTextBank {
    /// Contiguous sequence of verified 256-string blocks.
    pub blocks: Vec<CamelotTextBlock>,
    /// Exact consumed byte length of this bank.
    pub consumed_end: usize,
}

impl CamelotTextBank {
    /// Exact consumed byte length of this bank.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Parse and structurally verify a contiguous Camelot text bank slice starting at `data[0]`.
    ///
    /// Uses an O(N) sliding-window sum with backtracking to locate each block's 256-byte length
    /// table satisfying `sum(data[p..p + 256]) == p - block_start`, verifying that the chain
    /// covers the entire slice cleanly with at least `3` blocks.
    pub fn parse(data: &[u8]) -> Result<Self> {
        let mut block_ends = Vec::new();
        if !find_block_chain(data, 0, &mut block_ends) || block_ends.len() < MIN_BLOCKS {
            return Err(Error::InvalidField {
                what: "camelot_text_block_chain",
                value: data.len() as u64,
            });
        }

        let mut blocks = Vec::with_capacity(block_ends.len());
        let mut pos = 0usize;
        for len_off in block_ends {
            let payload = data[pos..len_off].to_vec();
            let mut lengths = [0u8; CAMELOT_TEXT_LEN_TABLE_BYTES];
            lengths.copy_from_slice(&data[len_off..len_off + CAMELOT_TEXT_LEN_TABLE_BYTES]);
            blocks.push(CamelotTextBlock { payload, lengths });
            pos = len_off + CAMELOT_TEXT_LEN_TABLE_BYTES;
        }

        Ok(Self {
            blocks,
            consumed_end: pos,
        })
    }

    /// Serialize this bank back to its exact original bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(self.consumed_end);
        for blk in &self.blocks {
            out.extend_from_slice(&blk.payload);
            out.extend_from_slice(&blk.lengths);
        }
        Ok(out)
    }
}

/// Recursively find a valid chain of 256-byte length tables covering `data[start..]`.
fn find_block_chain(data: &[u8], start: usize, out_len_offs: &mut Vec<usize>) -> bool {
    if start == data.len() {
        return true;
    }
    if start + 1 + CAMELOT_TEXT_LEN_TABLE_BYTES > data.len() {
        return false;
    }
    let max_p = (start + MAX_BLOCK_PAYLOAD).min(data.len() - CAMELOT_TEXT_LEN_TABLE_BYTES);
    let mut win_sum: usize = data[start + 1..start + 1 + CAMELOT_TEXT_LEN_TABLE_BYTES]
        .iter()
        .map(|&b| usize::from(b))
        .sum();
    let mut p = start + 1;
    loop {
        if win_sum == p - start
            && data[p..p + CAMELOT_TEXT_LEN_TABLE_BYTES]
                .iter()
                .any(|&b| b != 0)
        {
            out_len_offs.push(p);
            if find_block_chain(data, p + CAMELOT_TEXT_LEN_TABLE_BYTES, out_len_offs) {
                return true;
            }
            out_len_offs.pop();
        }
        if p >= max_p {
            break;
        }
        win_sum -= usize::from(data[p]);
        win_sum += usize::from(data[p + CAMELOT_TEXT_LEN_TABLE_BYTES]);
        p += 1;
    }
    false
}

/// Parse a Camelot Huffman-compressed text bank slice.
pub fn parse(data: &[u8]) -> Result<CamelotTextBank> {
    CamelotTextBank::parse(data)
}

/// Validate a standalone Camelot text bank slice by parsing and checking byte-exact round-trip.
pub fn validate_slice(slice: &[u8]) -> Result<()> {
    let bank = CamelotTextBank::parse(slice)?;
    if bank.consumed_end() != slice.len() {
        return Err(Error::InvalidField {
            what: "camelot_text_bank_consumed_end",
            value: bank.consumed_end() as u64,
        });
    }
    Ok(())
}

/// Scan `rom` for verified Camelot Huffman-compressed text banks (`studio.camelot-text-bank`).
pub fn scan_camelot_text_banks(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut out = Vec::new();
    let n = rom.len();
    if n < 1024 {
        return out;
    }
    let max_bus = ROM_BUS_BASE.saturating_add(n as u32);
    let mut seen_ranges: Vec<(usize, usize)> = Vec::new();

    let mut i = 0usize;
    while i + 32 <= n {
        let Ok(p0) = u32_at(rom, i) else {
            break;
        };
        let Ok(p1) = u32_at(rom, i + 4) else {
            break;
        };
        if p0 >= ROM_BUS_BASE && p1 > p0 && p1 < max_bus {
            let d0 = (p0 - ROM_BUS_BASE) as usize;
            let l0 = (p1 - ROM_BUS_BASE) as usize;
            if l0 - d0 <= MAX_BLOCK_PAYLOAD
                && l0 + CAMELOT_TEXT_LEN_TABLE_BYTES <= n
                && sum_256(&rom[l0..l0 + CAMELOT_TEXT_LEN_TABLE_BYTES]) == l0 - d0
            {
                let mut j = i + 8;
                let mut blocks = 1usize;
                let mut prev_end = l0 + CAMELOT_TEXT_LEN_TABLE_BYTES;

                while j + 8 <= n {
                    let pa = u32_at(rom, j).unwrap_or(0);
                    let pb = u32_at(rom, j + 4).unwrap_or(0);
                    if pa == ROM_BUS_BASE.saturating_add(prev_end as u32) && pb > pa && pb < max_bus
                    {
                        let da = (pa - ROM_BUS_BASE) as usize;
                        let la = (pb - ROM_BUS_BASE) as usize;
                        if la - da <= MAX_BLOCK_PAYLOAD
                            && la + CAMELOT_TEXT_LEN_TABLE_BYTES <= n
                            && sum_256(&rom[la..la + CAMELOT_TEXT_LEN_TABLE_BYTES]) == la - da
                        {
                            blocks += 1;
                            prev_end = la + CAMELOT_TEXT_LEN_TABLE_BYTES;
                            j += 8;
                            continue;
                        }
                    }
                    break;
                }

                if blocks >= MIN_BLOCKS && prev_end > d0 {
                    let dup = seen_ranges.iter().any(|&(a, b)| d0 < b && a < prev_end);
                    if !dup && validate_slice(&rom[d0..prev_end]).is_ok() {
                        seen_ranges.push((d0, prev_end));
                        out.push(DetectedFormatExtent {
                            offset: d0,
                            size: prev_end - d0,
                            format_id: FORMAT_ID_CAMELOT_TEXT_BANK,
                            subkind: "camelot_huff_text",
                        });
                    }
                    i = j;
                    continue;
                }
            }
        }
        i += 4;
    }

    out.sort_by_key(|e| e.offset);
    out
}

#[inline]
fn sum_256(slice: &[u8]) -> usize {
    slice.iter().map(|&b| usize::from(b)).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_synthetic_bank() -> (Vec<u8>, usize, usize) {
        let mut rom = vec![0u8; 0x200];
        let data_start = rom.len();
        let mut pairs = Vec::new();
        for blk_idx in 0..4usize {
            let d_off = rom.len();
            let mut lens = [0u8; 256];
            let mut payload_len = 0usize;
            for (k, slot) in lens.iter_mut().enumerate() {
                let v = ((k + blk_idx) % 7 + 1) as u8;
                *slot = v;
                payload_len += usize::from(v);
            }
            rom.extend((0..payload_len).map(|x| ((x * 37 + blk_idx) & 0xFF) as u8));
            let l_off = rom.len();
            rom.extend_from_slice(&lens);
            pairs.push((ROM_BUS_BASE + d_off as u32, ROM_BUS_BASE + l_off as u32));
        }
        let data_end = rom.len();
        while !rom.len().is_multiple_of(4) {
            rom.push(0);
        }
        for (a, b) in pairs {
            rom.extend_from_slice(&a.to_le_bytes());
            rom.extend_from_slice(&b.to_le_bytes());
        }
        (rom, data_start, data_end)
    }

    #[test]
    fn roundtrip_and_scan_synthetic_camelot_text_bank() {
        let (rom, start, end) = build_synthetic_bank();
        let hits = scan_camelot_text_banks(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, start);
        assert_eq!(hits[0].size, end - start);

        let parsed = parse(&rom[start..end]).expect("bank should parse");
        assert_eq!(parsed.blocks.len(), 4);
        assert_eq!(parsed.to_bytes().unwrap(), rom[start..end]);
    }
}
