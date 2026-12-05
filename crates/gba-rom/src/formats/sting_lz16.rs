//! Sting 16-bit split-stream LZ16 asset parser, symmetric writer, and pointer-table ROM scanner
//! (`studio.sting-lz16`).
//!
//! Because raw Sting LZ16 streams begin with a 16-bit `token_count` rather than a 4-byte magic
//! signature, ROM scanning locates contiguous 4-byte-aligned ROM pointer tables (`>= 4` valid
//! 2-byte-aligned `0x08xxxxxx` pointers) where `>= 75%` of distinct targets decode cleanly as
//! LZ16 streams (`>= 32` output bytes, `>= 1` back-reference token, strictly compressed) and
//! `>= 3` consecutive entries exhibit tight adjacency (`0..=8` byte inter-entry gap).

use std::collections::HashSet;

use formatkit_core::{u32_at, Error, Result};
use gba_compress::{
    decode_sting_lz16_with_stats, encode_sting_lz16, StingLz16Stats, STING_LZ16_MAX_OUTPUT,
};

use super::{DetectedFormatExtent, FORMAT_ID_STING_LZ16};

const GBA_ROM_BASE: u32 = 0x0800_0000;
const MIN_DECODED_BYTES: usize = 32;
const MIN_TABLE_PTRS: usize = 4;
const MIN_ADJACENT_PAIRS: usize = 3;
const MAX_ADJACENCY_GAP: usize = 8;
const MIN_HARVESTED_TOKENS: u16 = 4;
const MAX_HARVESTED_TOKENS: u16 = 8192;
const MIN_HARVESTED_BACKREFS: usize = 4;

/// Parsed Sting 16-bit split-stream LZ16 asset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StingLz16Asset {
    /// Raw encoded LZ16 bytes (verbatim for exact byte-identical repacking).
    pub raw: Vec<u8>,
    /// Token-level statistics from decoding.
    pub stats: StingLz16Stats,
    /// Exact consumed byte length.
    pub consumed_end: usize,
}

impl StingLz16Asset {
    /// Exact consumed byte length of this LZ16 stream.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Decompress this LZ16 stream into raw bytes.
    pub fn decode(&self) -> Result<Vec<u8>> {
        let (outcome, _) = decode_sting_lz16_with_stats(&self.raw, STING_LZ16_MAX_OUTPUT)?;
        Ok(outcome.bytes)
    }

    /// Encode uncompressed bytes into a new [`StingLz16Asset`].
    pub fn from_uncompressed(data: &[u8]) -> Result<Self> {
        let raw = encode_sting_lz16(data)?;
        parse(&raw)
    }

    /// Serialize this asset back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Parse and validate a Sting LZ16 stream starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<StingLz16Asset> {
    let (outcome, stats) = decode_sting_lz16_with_stats(slice, STING_LZ16_MAX_OUTPUT)?;
    if stats.decoded_len < MIN_DECODED_BYTES || stats.backref_tokens == 0 {
        return Err(Error::InvalidField {
            what: "Sting LZ16 decoded size or backref count",
            value: stats.decoded_len as u64,
        });
    }
    Ok(StingLz16Asset {
        raw: slice[..outcome.consumed].to_vec(),
        stats,
        consumed_end: outcome.consumed,
    })
}

/// Scan a GBA ROM image for Sting LZ16 streams indexed by verified ROM pointer tables.
pub fn scan_sting_lz16(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let rom_end = GBA_ROM_BASE.saturating_add(rom.len() as u32);
    let mut found = Vec::new();
    let mut seen_offsets: HashSet<usize> = HashSet::new();

    let mut pos = 0x100usize;
    while pos + MIN_TABLE_PTRS * 4 <= rom.len() {
        let Ok(p0) = u32_at(rom, pos) else {
            break;
        };
        if !(GBA_ROM_BASE..rom_end).contains(&p0) || (p0 & 1) != 0 {
            pos += 4;
            continue;
        }

        // Collect contiguous run of valid 2-byte-aligned ROM pointers.
        let mut end = pos;
        let mut ptrs: Vec<usize> = Vec::new();
        while end + 4 <= rom.len() {
            let Ok(p) = u32_at(rom, end) else {
                break;
            };
            if (GBA_ROM_BASE..rom_end).contains(&p) && (p & 1) == 0 {
                ptrs.push((p - GBA_ROM_BASE) as usize);
                end += 4;
            } else {
                break;
            }
        }
        pos = end + 4;

        if ptrs.len() < MIN_TABLE_PTRS {
            continue;
        }

        // Quick check on first 8 distinct pointers before scanning a large table.
        let mut quick_ok = 0usize;
        let mut quick_checked = 0usize;
        let mut quick_seen: HashSet<usize> = HashSet::new();
        for &target in &ptrs {
            if !quick_seen.insert(target) {
                continue;
            }
            quick_checked += 1;
            if let Ok((_, st)) = decode_sting_lz16_with_stats(&rom[target..], STING_LZ16_MAX_OUTPUT)
            {
                if st.decoded_len >= MIN_DECODED_BYTES
                    && st.backref_tokens >= 1
                    && st.consumed < st.decoded_len
                {
                    quick_ok += 1;
                }
            }
            if quick_checked == 8 {
                break;
            }
        }
        if quick_checked < MIN_TABLE_PTRS || quick_ok * 2 < quick_checked {
            continue;
        }

        // Full table validation with adjacency check.
        let mut decoded_entries: Vec<(usize, usize)> = Vec::new();
        let mut distinct_targets: HashSet<usize> = HashSet::new();
        let mut valid_targets: Vec<Option<usize>> = Vec::with_capacity(ptrs.len());

        for &target in &ptrs {
            let is_new = distinct_targets.insert(target);
            if let Ok((_, st)) = decode_sting_lz16_with_stats(&rom[target..], STING_LZ16_MAX_OUTPUT)
            {
                if st.decoded_len >= MIN_DECODED_BYTES
                    && st.backref_tokens >= 1
                    && st.consumed < st.decoded_len
                {
                    valid_targets.push(Some(st.consumed));
                    if is_new {
                        decoded_entries.push((target, st.consumed));
                    }
                    continue;
                }
            }
            valid_targets.push(None);
        }

        let distinct_count = distinct_targets.len();
        if distinct_count < MIN_TABLE_PTRS
            || decoded_entries.len() < MIN_TABLE_PTRS
            || decoded_entries.len() * 4 < distinct_count * 3
        {
            continue;
        }

        let mut adjacent_pairs = 0usize;
        for i in 0..ptrs.len().saturating_sub(1) {
            if let Some(consumed) = valid_targets[i] {
                let end_i = ptrs[i] + consumed;
                let next_p = ptrs[i + 1];
                if next_p >= end_i && next_p - end_i <= MAX_ADJACENCY_GAP {
                    adjacent_pairs += 1;
                }
            }
        }

        if adjacent_pairs < MIN_ADJACENT_PAIRS {
            continue;
        }

        for (target, consumed) in decoded_entries {
            if seen_offsets.insert(target) {
                found.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_STING_LZ16,
                    subkind: "sting_lz16",
                    offset: target,
                    size: consumed,
                });
            }
        }
    }

    // Pass 2 (gated on Pass 1 confirming Sting LZ16 presence in this ROM):
    // Harvest all 2-byte-aligned ROM pointer targets (covering interleaved struct tables such as
    // `(palette_ptr, lz16_ptr)` where contiguous pointer runs mix non-LZ16 pointers) and apply
    // strict structural validation (`4 <= token_count <= 8192`, `backrefs >= 4`, >= 10% savings).
    if !found.is_empty() {
        let mut harvested: Vec<usize> = Vec::new();
        let mut harvested_seen: HashSet<usize> = HashSet::new();
        let mut word_pos = 0x100usize;
        while word_pos + 4 <= rom.len() {
            if let Ok(p) = u32_at(rom, word_pos) {
                if (GBA_ROM_BASE..rom_end).contains(&p) && (p & 1) == 0 {
                    let target = (p - GBA_ROM_BASE) as usize;
                    if target >= 0xC0
                        && !seen_offsets.contains(&target)
                        && harvested_seen.insert(target)
                    {
                        harvested.push(target);
                    }
                }
            }
            word_pos += 4;
        }
        harvested.sort_unstable();

        for target in harvested {
            if target + 4 > rom.len() {
                continue;
            }
            let tok_cnt = u16::from_le_bytes([rom[target], rom[target + 1]]);
            if !(MIN_HARVESTED_TOKENS..=MAX_HARVESTED_TOKENS).contains(&tok_cnt) {
                continue;
            }
            if let Ok((_, st)) = decode_sting_lz16_with_stats(&rom[target..], STING_LZ16_MAX_OUTPUT)
            {
                if st.decoded_len >= MIN_DECODED_BYTES
                    && st.backref_tokens >= MIN_HARVESTED_BACKREFS
                    && st.consumed < st.decoded_len
                    && st.consumed.saturating_mul(10) <= st.decoded_len.saturating_mul(9)
                    && seen_offsets.insert(target)
                {
                    found.push(DetectedFormatExtent {
                        format_id: FORMAT_ID_STING_LZ16,
                        subkind: "sting_lz16",
                        offset: target,
                        size: st.consumed,
                    });
                }
            }
        }
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_pointer_table_scan() {
        let mut rom = vec![0u8; 0x4000];
        let mut targets = Vec::new();
        let mut cur = 0x1000usize;
        for i in 0..5u8 {
            let mut raw = vec![i; 128];
            for (j, b) in raw.iter_mut().enumerate().take(16) {
                *b = i.wrapping_add(j as u8);
            }
            let enc = encode_sting_lz16(&raw).unwrap();
            rom[cur..cur + enc.len()].copy_from_slice(&enc);
            targets.push((cur, enc.len()));
            cur += enc.len();
        }

        // Write 5-entry ROM pointer table at 0x0200
        for (idx, &(off, _)) in targets.iter().enumerate() {
            let ptr = GBA_ROM_BASE + off as u32;
            rom[0x200 + idx * 4..0x200 + (idx + 1) * 4].copy_from_slice(&ptr.to_le_bytes());
        }

        let hits = scan_sting_lz16(&rom);
        assert_eq!(hits.len(), 5);
        for (hit, &(off, len)) in hits.iter().zip(targets.iter()) {
            assert_eq!(hit.offset, off);
            assert_eq!(hit.size, len);
            let parsed = parse(&rom[hit.offset..hit.offset + hit.size]).unwrap();
            assert_eq!(parsed.consumed_end(), hit.size);
            assert_eq!(parsed.to_bytes().unwrap(), &rom[off..off + len]);
        }
    }

    #[test]
    fn harvests_2byte_aligned_interleaved_table_entries() {
        let mut rom = vec![0u8; 0x8000];
        let mut cur = 0x1000usize;
        // Pass 1 confirming table (4 adjacent streams)
        for i in 0..4u8 {
            let mut raw = vec![i; 128];
            for (j, b) in raw.iter_mut().enumerate().take(16) {
                *b = i.wrapping_add(j as u8);
            }
            let enc = encode_sting_lz16(&raw).unwrap();
            rom[cur..cur + enc.len()].copy_from_slice(&enc);
            let ptr = GBA_ROM_BASE + cur as u32;
            rom[0x200 + usize::from(i) * 4..0x200 + (usize::from(i) + 1) * 4]
                .copy_from_slice(&ptr.to_le_bytes());
            cur += enc.len();
        }

        // Additional 2-byte-aligned (4k+2) stream referenced from an interleaved struct table
        let extra_off = 0x3002usize;
        let mut rich = Vec::with_capacity(512);
        for blk in 0..8u8 {
            // Alternating distinct headers + repeated patterns to guarantee >= 4 backrefs
            rich.extend_from_slice(&[blk, blk ^ 0x55, 0x12, 0x34]);
            rich.extend_from_slice(&[blk.wrapping_add(1); 60]);
        }
        let extra_enc = encode_sting_lz16(&rich).unwrap();
        rom[extra_off..extra_off + extra_enc.len()].copy_from_slice(&extra_enc);

        // Write isolated pointer at 0x0404 (not part of any contiguous LZ16 pointer table)
        let extra_ptr = GBA_ROM_BASE + extra_off as u32;
        rom[0x404..0x408].copy_from_slice(&extra_ptr.to_le_bytes());

        let hits = scan_sting_lz16(&rom);
        assert!(
            hits.iter()
                .any(|h| h.offset == extra_off && h.size == extra_enc.len()),
            "expected 2-byte-aligned harvested stream at 0x{extra_off:x}"
        );
    }
}
