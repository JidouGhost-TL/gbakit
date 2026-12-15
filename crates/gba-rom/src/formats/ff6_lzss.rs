//! Final Fantasy VI Advance SNES-port LZSS parser, symmetric writer, and engine-gated
//! 0%-FP ROM scanner (`compress.ff6-lzss`).
//!
//! Strictly gated on the 32-byte Thumb decompressor prologue at `0x08137820` in
//! *Final Fantasy VI Advance* (`BZ6E`), then performs full decompression verification on
//! ROM-pointer-anchored blocks and contiguous chained banks in the SNES data region
//! (`>= 0x400000`).

#![forbid(unsafe_code)]

use std::collections::BTreeSet;

use formatkit_core::{Error, Result};
use gba_compress::{
    decode_ff6_lzss_with_stats, encode_ff6_lzss, Ff6LzssStats, FF6_LZSS_HEADER_LEN,
    FF6_LZSS_MAX_OUTPUT,
};

use super::{DetectedFormatExtent, FORMAT_ID_FF6_LZSS};
use crate::HEADER_SIZE;

/// 32-byte Thumb decompressor signature from *Final Fantasy VI Advance* (`BZ6E` `0x08137820`).
pub const FF6_LZSS_ENGINE_SIG: [u8; 32] = [
    0xF0, 0xB5, 0x57, 0x46, 0x4E, 0x46, 0x45, 0x46, 0xE0, 0xB4, 0x82, 0xB0, 0x03, 0x1C, 0x00,
    0x20, 0x82, 0x46, 0x81, 0x46, 0x1D, 0x4F, 0x1A, 0x78, 0x58, 0x78, 0x00, 0x02, 0x12, 0x18,
    0x00, 0x92,
];

/// Minimum ROM offset for SNES FF6 data banks (well above all ARM/Thumb code in `BZ6E`).
const MIN_SNES_DATA_OFFSET: usize = 0x0040_0000;
const MIN_BLOCK_COMP: usize = 6;
const MAX_BLOCK_COMP: usize = 0x3800;
const MIN_BLOCK_OUT: usize = 32;
const MAX_BLOCK_OUT: usize = 65_536;

/// Detect whether `rom` embeds the FF6 Advance SNES-port LZSS decompressor.
#[must_use]
pub fn detect_ff6_lzss_engine(rom: &[u8]) -> bool {
    rom.windows(FF6_LZSS_ENGINE_SIG.len())
        .any(|w| w == FF6_LZSS_ENGINE_SIG)
}

/// Parsed standalone FF6 LZSS compressed stream (`compress.ff6-lzss`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ff6LzssAsset {
    /// Raw encoded stream bytes (`0..consumed_end`) for byte-identical repacking.
    pub raw: Vec<u8>,
    /// Decode-time statistics.
    pub stats: Ff6LzssStats,
    /// Exact consumed byte length.
    pub consumed_end: usize,
}

impl Ff6LzssAsset {
    /// Exact consumed byte length of this stream.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Decompress this stream into raw uncompressed bytes.
    pub fn decode(&self) -> Result<Vec<u8>> {
        let (outcome, _) = decode_ff6_lzss_with_stats(&self.raw, FF6_LZSS_MAX_OUTPUT)?;
        Ok(outcome.bytes)
    }

    /// Compress raw bytes into an [`Ff6LzssAsset`].
    pub fn from_uncompressed(data: &[u8]) -> Result<Self> {
        let raw = encode_ff6_lzss(data)?;
        parse(&raw)
    }

    /// Serialize this stream back into its exact original bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Parse and strictly validate an FF6 LZSS stream starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<Ff6LzssAsset> {
    let (outcome, stats) = decode_ff6_lzss_with_stats(slice, FF6_LZSS_MAX_OUTPUT)?;
    if stats.output_len == 0 || outcome.consumed < FF6_LZSS_HEADER_LEN + 1 {
        return Err(Error::InvalidField {
            what: "ff6_lzss_stream",
            value: stats.output_len as u64,
        });
    }
    Ok(Ff6LzssAsset {
        raw: slice[..outcome.consumed].to_vec(),
        stats,
        consumed_end: outcome.consumed,
    })
}

fn validate_block(rom: &[u8], off: usize) -> Option<Ff6LzssStats> {
    if off + MIN_BLOCK_COMP > rom.len() {
        return None;
    }
    let comp_size = usize::from(u16::from_le_bytes([rom[off], rom[off + 1]]));
    if !(MIN_BLOCK_COMP..=MAX_BLOCK_COMP).contains(&comp_size) || off + comp_size > rom.len() {
        return None;
    }
    let (_, stats) = decode_ff6_lzss_with_stats(&rom[off..off + comp_size], MAX_BLOCK_OUT).ok()?;
    if stats.output_len < MIN_BLOCK_OUT || stats.backrefs == 0 {
        return None;
    }
    Some(stats)
}

/// Scan a GBA ROM image for engine-gated, fully decompression-verified FF6 LZSS streams.
#[must_use]
pub fn scan_ff6_lzss(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    if rom.len() <= MIN_SNES_DATA_OFFSET + 64 || !detect_ff6_lzss_engine(rom) {
        return Vec::new();
    }

    let min_addr = 0x0800_0000u32 + MIN_SNES_DATA_OFFSET as u32;
    let rom_end_addr = 0x0800_0000u32 + rom.len() as u32;
    let mut seeds = BTreeSet::new();
    for &chunk in rom[HEADER_SIZE..].as_chunks::<4>().0 {
        let addr = u32::from_le_bytes(chunk);
        if addr >= min_addr && addr + MIN_BLOCK_COMP as u32 <= rom_end_addr {
            seeds.insert((addr - 0x0800_0000) as usize);
        }
    }

    let mut accepted: Vec<(usize, usize, Ff6LzssStats)> = Vec::new();
    let mut max_chain_end = 0usize;

    for seed in seeds {
        if seed < max_chain_end {
            continue;
        }
        let Some(first) = validate_block(rom, seed) else {
            continue;
        };

        let mut chain = vec![(seed, seed + first.comp_size, first)];
        let mut cur = seed + first.comp_size;
        while let Some(next_stats) = validate_block(rom, cur) {
            chain.push((cur, cur + next_stats.comp_size, next_stats));
            cur += next_stats.comp_size;
        }

        let is_valid = if chain.len() >= 2 {
            let aligned32 = chain
                .iter()
                .filter(|&&(_, _, s)| s.output_len.is_multiple_of(32))
                .count();
            let total_backrefs: usize = chain.iter().map(|&(_, _, s)| s.backrefs).sum();
            aligned32 * 2 >= chain.len() && total_backrefs >= chain.len() * 2
        } else {
            first.comp_size >= 64
                && first.output_len >= 128
                && first.output_len.is_multiple_of(256)
                && first.backrefs >= 4
                && first.output_len > first.comp_size
        };

        if is_valid {
            max_chain_end = cur;
            accepted.extend(chain);
        }
    }

    accepted
        .into_iter()
        .map(|(start, end, _)| DetectedFormatExtent {
            format_id: FORMAT_ID_FF6_LZSS,
            offset: start,
            size: end - start,
            subkind: "ff6_lzss",
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scanner_rejects_rom_without_engine_signature() {
        let mut rom = vec![0u8; MIN_SNES_DATA_OFFSET + 4096];
        let payload = encode_ff6_lzss(&[0x33u8; 512]).expect("encode");
        let off = MIN_SNES_DATA_OFFSET + 0x200;
        rom[off..off + payload.len()].copy_from_slice(&payload);
        rom[0x200..0x204].copy_from_slice(&(0x0800_0000u32 + off as u32).to_le_bytes());
        assert!(scan_ff6_lzss(&rom).is_empty());
    }

    #[test]
    fn scanner_detects_chained_blocks_when_gated() {
        let mut rom = vec![0u8; MIN_SNES_DATA_OFFSET + 4096];
        rom[0x100..0x100 + FF6_LZSS_ENGINE_SIG.len()].copy_from_slice(&FF6_LZSS_ENGINE_SIG);
        let b1 = encode_ff6_lzss(&[0x11u8; 256]).expect("encode 1");
        let b2 = encode_ff6_lzss(&[0x22u8; 512]).expect("encode 2");
        let off = MIN_SNES_DATA_OFFSET + 0x200;
        rom[off..off + b1.len()].copy_from_slice(&b1);
        rom[off + b1.len()..off + b1.len() + b2.len()].copy_from_slice(&b2);
        rom[0x200..0x204].copy_from_slice(&(0x0800_0000u32 + off as u32).to_le_bytes());

        let hits = scan_ff6_lzss(&rom);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].offset, off);
        assert_eq!(hits[0].size, b1.len());
        assert_eq!(hits[1].offset, off + b1.len());
        assert_eq!(hits[1].size, b2.len());
    }
}
