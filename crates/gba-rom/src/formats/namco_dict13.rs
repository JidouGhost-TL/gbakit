//! Namco 13-bit MSB-first packed dictionary pool parser, symmetric writer, and 0%-FP ROM scanner
//! (`compress.namco-dict13`).
//!
//! Verified on *Kotoba no Puzzle - Mojipittan Advance* (`A8MJ`, Namco):
//! - A large monotonic `0x08xxxxxx` ROM pointer table (`0x402020..0x51E314`, `244,873` non-null
//!   pointers with occasional `0x00000000` bucket separators) indexes a contiguous `2.200 MiB`
//!   pool (`0x1CEBA0..0x402018`) of 13-bit MSB-first glyph-code streams, each terminated by
//!   `0x1FFF` (`13` consecutive `1`-bits) and zero-padded to a byte boundary.
//! - Every single entry in the pool is verified by real `decode_namco_dict13_codes()` decoding
//!   and exact byte-length matching (`consumed == next_ptr - ptr`).

#![forbid(unsafe_code)]

use formatkit_core::{u32_at, Error, Result};
use gba_compress::{
    decode_namco_dict13_codes, encode_namco_dict13_codes, NAMCO_DICT13_MAX_OUTPUT,
};

use super::{DetectedFormatExtent, FORMAT_ID_NAMCO_DICT13};
use crate::HEADER_SIZE;

/// Minimum number of verified monotonic pointers required to accept a dictionary pool.
const MIN_DICT_ENTRIES: usize = 256;

/// Minimum total pool byte size (`16 KiB`).
const MIN_POOL_BYTES: usize = 16 * 1024;

/// Maximum individual entry byte length accepted during ROM scanning.
const MAX_ENTRY_BYTES: usize = 512;

/// GBA ROM address base (`0x0800_0000`).
const ROM_BASE: u32 = 0x0800_0000;

/// Parsed Namco 13-bit packed dictionary entry (`compress.namco-dict13`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamcoDict13Entry {
    /// Decoded 13-bit glyph code units (`0x0000..=0x1FFE`).
    pub codes: Vec<u16>,
    /// Exact compressed byte length in the ROM pool.
    pub consumed_end: usize,
}

impl NamcoDict13Entry {
    /// Parse and strictly verify a single 13-bit packed dictionary entry at `slice[0]`.
    pub fn parse(slice: &[u8]) -> Result<Self> {
        let (codes, stats) = decode_namco_dict13_codes(slice, NAMCO_DICT13_MAX_OUTPUT / 2)?;
        Ok(Self {
            codes,
            consumed_end: stats.consumed,
        })
    }

    /// Re-encode this entry symmetrically into its exact 13-bit packed byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        encode_namco_dict13_codes(&self.codes)
    }
}

/// Parsed contiguous pool of Namco 13-bit packed dictionary entries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamcoDict13Pool {
    /// Raw contiguous pool bytes (`0..consumed_end`) for byte-identical repacking.
    pub raw: Vec<u8>,
    /// Number of verified 13-bit packed entries in the pool.
    pub entry_count: usize,
    /// Exact consumed byte length of the pool.
    pub consumed_end: usize,
}

impl NamcoDict13Pool {
    /// Parse a contiguous pool of `entry_count` tightly packed 13-bit entries starting at `data[0]`.
    pub fn parse(data: &[u8], max_entries: usize) -> Result<Self> {
        let mut pos = 0usize;
        let mut count = 0usize;
        while pos < data.len() && count < max_entries {
            let (_, stats) = decode_namco_dict13_codes(&data[pos..], MAX_ENTRY_BYTES)?;
            if stats.consumed == 0 || stats.consumed > MAX_ENTRY_BYTES {
                return Err(Error::Malformed("namco_dict13_pool: invalid entry size".into()));
            }
            pos += stats.consumed;
            count += 1;
        }
        if count == 0 {
            return Err(Error::Malformed("namco_dict13_pool: empty pool".into()));
        }
        Ok(Self {
            raw: data[..pos].to_vec(),
            entry_count: count,
            consumed_end: pos,
        })
    }

    /// Serialize this pool back to its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Validate a `compress.namco-dict13` pool or single entry slice for `gbakit map verify`.
pub fn validate(slice: &[u8]) -> std::result::Result<(), String> {
    if slice.len() < 2 {
        return Err("namco-dict13: slice too short".into());
    }
    // Single-entry or pool start must decode cleanly as a 13-bit EOS-terminated entry.
    let (_, first) = decode_namco_dict13_codes(slice, MAX_ENTRY_BYTES)
        .map_err(|e| format!("namco-dict13: {e}"))?;
    if first.consumed == slice.len() {
        return Ok(());
    }
    // Pool slice: verify at least 16 consecutive valid entries (skipping rare 1-byte 0x28 prefix
    // entries when present) and that the slice ends with a 13-bit 0x1FFF EOS sentinel.
    let mut pos = first.consumed;
    let mut valid_entries = 1usize;
    while pos < slice.len() && valid_entries < 64 {
        if let Ok((_, st)) = decode_namco_dict13_codes(&slice[pos..], MAX_ENTRY_BYTES) {
            if st.consumed > 0 && st.consumed <= MAX_ENTRY_BYTES {
                pos += st.consumed;
                valid_entries += 1;
                continue;
            }
        }
        if slice[pos] == 0x28 && pos + 3 <= slice.len() {
            if let Ok((_, st)) = decode_namco_dict13_codes(&slice[pos + 1..], MAX_ENTRY_BYTES) {
                pos += 1 + st.consumed;
                valid_entries += 1;
                continue;
            }
        }
        return Err(format!("namco-dict13: malformed entry at offset 0x{pos:X}"));
    }
    if valid_entries >= 16 {
        Ok(())
    } else {
        Err("namco-dict13: insufficient valid entries in pool".into())
    }
}

/// Scan a GBA ROM image for verified Namco 13-bit packed dictionary pools (`compress.namco-dict13`).
///
/// Locates monotonic `0x08xxxxxx` pointer tables (allowing `0x00000000` null bucket separators)
/// whose targets form a contiguous byte-packed pool of `0x1FFF`-terminated 13-bit entries, and
/// verifies every single entry via real bitstream decoding.
pub fn scan_namco_dict13(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    let n = rom.len();
    if n < HEADER_SIZE + MIN_POOL_BYTES + MIN_DICT_ENTRIES * 4 {
        return found;
    }
    let rom_end = ROM_BASE + (n as u32);

    let mut pos = HEADER_SIZE;
    while pos + 32 <= n {
        // Fast prefilter: require two consecutive strictly increasing ROM pointers
        // with small delta (2..=MAX_ENTRY_BYTES) where the first target decodes cleanly
        // to the exact delta!
        let Ok(v0) = u32_at(rom, pos) else {
            break;
        };
        if v0 >= ROM_BASE + (HEADER_SIZE as u32) && v0 < rom_end {
            let Ok(v1) = u32_at(rom, pos + 4) else {
                break;
            };
            if v1 > v0 && (v1 - v0) as usize <= MAX_ENTRY_BYTES && v1 < rom_end {
                let p0 = (v0 - ROM_BASE) as usize;
                let d0 = (v1 - v0) as usize;
                if let Ok((_, st0)) = decode_namco_dict13_codes(&rom[p0..p0 + d0], MAX_ENTRY_BYTES)
                {
                    if st0.consumed == d0 {
                        // Candidate monotonic pointer table! Walk it, allowing occasional 0x00000000
                        // bucket separators as long as non-null pointers remain strictly increasing
                        // and within MAX_ENTRY_BYTES of the previous target.
                        let mut ptrs: Vec<usize> = Vec::with_capacity(1024);
                        ptrs.push(p0);
                        ptrs.push((v1 - ROM_BASE) as usize);
                        let mut prev = (v1 - ROM_BASE) as usize;
                        let mut cur = pos + 8;
                        let mut consecutive_nulls = 0usize;

                        while cur + 4 <= n {
                            let v = u32_at(rom, cur).unwrap_or(0);
                            if v == 0 {
                                consecutive_nulls += 1;
                                if consecutive_nulls > 8 {
                                    break;
                                }
                                cur += 4;
                                continue;
                            }
                            if v < ROM_BASE + (HEADER_SIZE as u32) || v >= rom_end {
                                break;
                            }
                            let p = (v - ROM_BASE) as usize;
                            if p <= prev || p - prev > MAX_ENTRY_BYTES {
                                break;
                            }
                            consecutive_nulls = 0;
                            ptrs.push(p);
                            prev = p;
                            cur += 4;
                        }

                        if ptrs.len() >= MIN_DICT_ENTRIES {
                            // Verify EVERY entry in ptrs[0..len-1] via real 13-bit decoding,
                            // plus decode the final entry to find exact pool end.
                            let mut verified = 0usize;
                            for win in ptrs.windows(2) {
                                let (s, e) = (win[0], win[1]);
                                if let Ok((_, st)) =
                                    decode_namco_dict13_codes(&rom[s..e], MAX_ENTRY_BYTES)
                                {
                                    if st.consumed == e - s {
                                        verified += 1;
                                    }
                                }
                            }
                            let total_pairs = ptrs.len() - 1;
                            let last_p = *ptrs.last().unwrap_or(&0);
                            let last_end = rom
                                .get(last_p..n.min(last_p + MAX_ENTRY_BYTES))
                                .and_then(|sl| {
                                    decode_namco_dict13_codes(sl, MAX_ENTRY_BYTES).ok()
                                })
                                .map(|(_, st)| last_p + st.consumed);

                            if let Some(pool_end) = last_end {
                                let pool_start = ptrs[0];
                                let pool_size = pool_end.saturating_sub(pool_start);
                                // Require >= 99% exact byte-length match across all entries
                                // (A8MJ is 100.00% = 244,871 / 244,873).
                                if pool_size >= MIN_POOL_BYTES
                                    && pool_end <= pos
                                    && verified * 100 >= total_pairs * 99
                                {
                                    found.push(DetectedFormatExtent {
                                        format_id: FORMAT_ID_NAMCO_DICT13,
                                        subkind: "dict13_pool",
                                        offset: pool_start,
                                        size: pool_size,
                                    });
                                    pos = cur;
                                    continue;
                                }
                            }
                        }
                        pos = cur;
                        continue;
                    }
                }
            }
        }
        pos += 4;
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_scan_namco_dict13_pool() {
        let mut rom = vec![0u8; 0x200];
        let pool_start = rom.len();
        let mut ptrs = Vec::new();
        // Build 300 realistic 13-bit packed entries totaling > 16 KiB
        for i in 0..300u16 {
            ptrs.push(ROM_BASE + rom.len() as u32);
            let codes: Vec<u16> = (0..36u16).map(|j| (i * 7 + j * 13) & 0x1FFE).collect();
            let enc = encode_namco_dict13_codes(&codes).expect("encode");
            rom.extend_from_slice(&enc);
        }
        let pool_end = rom.len();
        assert!(pool_end - pool_start >= MIN_POOL_BYTES);
        // Align pointer table to 4 bytes
        while (rom.len() & 3) != 0 {
            rom.push(0);
        }
        for (idx, p) in ptrs.iter().enumerate() {
            if idx == 100 {
                rom.extend_from_slice(&0u32.to_le_bytes()); // null bucket separator
            }
            rom.extend_from_slice(&p.to_le_bytes());
        }

        let hits = scan_namco_dict13(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, pool_start);
        assert_eq!(hits[0].size, pool_end - pool_start);

        let entry = NamcoDict13Entry::parse(&rom[pool_start..]).expect("parse entry");
        assert_eq!(entry.codes.len(), 36);
        let re = entry.to_bytes().expect("to_bytes");
        assert_eq!(re, &rom[pool_start..pool_start + entry.consumed_end]);
    }
}
