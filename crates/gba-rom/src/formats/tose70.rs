//! TOSE `0x70` hybrid LZSS + Canonical Huffman + Post-Filter ROM scanner (`compress.tose-70`).
//!
//! Strictly engine-gated on the 24-byte Thumb canonical Huffman tree traversal signature
//! (V1: `BFFE`/`BZ4E`/`BZ5E`/`A9HJ`/`A9KJ`/`A4NE`/`BFGE`; V2: `AN5J`), then performs full
//! decompression verification on every 4-byte-aligned ROM-pointer-referenced `0x70` stream
//! and contiguous chained runs.

#![forbid(unsafe_code)]

use std::collections::BTreeSet;

use formatkit_core::{Error, Result};
use gba_compress::{
    decode_tose70_variant_with_stats, encode_tose70, Tose70Stats, Tose70Variant,
    TOSE70_HEADER_LEN, TOSE70_MAX_OUTPUT, TOSE70_TAG,
};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_TOSE_70};

/// 24-byte Thumb canonical Huffman decode loop signature for TOSE `0x70` V1
/// (`movs r4, #32; subs r3, #1; bmi +16; ...`).
const TOSE70_V1_ENGINE_SIG: &[u8] = &[
    0x20, 0x24, 0x01, 0x3B, 0x08, 0xD4, 0xD5, 0x0F, 0x52, 0x00, 0x6D, 0x00, 0x2D, 0x19, 0x7C,
    0x5F, 0x24, 0x42, 0xF6, 0xD5, 0xE4, 0x43, 0x70, 0x47,
];

/// 24-byte Thumb canonical Huffman decode loop signature for TOSE `0x70` V2
/// (`movs r4, #0; subs r3, #1; bmi +16; ...`).
const TOSE70_V2_ENGINE_SIG: &[u8] = &[
    0x00, 0x24, 0x01, 0x3B, 0x08, 0xD4, 0xD5, 0x0F, 0x52, 0x00, 0x6D, 0x00, 0x2D, 0x19, 0x7C,
    0x5F, 0x24, 0x42, 0xF6, 0xD5, 0xE4, 0x43, 0x70, 0x47,
];

const MIN_DECODED_BYTES: usize = 32;
const MAX_SCAN_DECODED_BYTES: usize = 256 * 1024;
const MIN_COMP_BYTES: usize = 16;

/// Detect whether `rom` embeds the TOSE `0x70` decompressor and return its variant.
#[must_use]
pub fn detect_tose70_engine(rom: &[u8]) -> Option<Tose70Variant> {
    if rom.windows(TOSE70_V1_ENGINE_SIG.len()).any(|w| w == TOSE70_V1_ENGINE_SIG) {
        return Some(Tose70Variant::V1);
    }
    if rom.windows(TOSE70_V2_ENGINE_SIG.len()).any(|w| w == TOSE70_V2_ENGINE_SIG) {
        return Some(Tose70Variant::V2);
    }
    None
}

/// Parsed TOSE `0x70` compressed stream (`compress.tose-70`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tose70Asset {
    pub raw: Vec<u8>,
    pub stats: Tose70Stats,
    pub consumed_end: usize,
}

impl Tose70Asset {
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    pub fn decode(&self) -> Result<Vec<u8>> {
        let (out, _) =
            decode_tose70_variant_with_stats(&self.raw, self.stats.variant, TOSE70_MAX_OUTPUT)?;
        Ok(out.bytes)
    }

    pub fn from_uncompressed(data: &[u8]) -> Result<Self> {
        let raw = encode_tose70(data)?;
        parse_with_variant(&raw, Tose70Variant::V1)
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Parse and validate a TOSE `0x70` stream with explicit variant.
pub fn parse_with_variant(slice: &[u8], variant: Tose70Variant) -> Result<Tose70Asset> {
    let (out, stats) = decode_tose70_variant_with_stats(slice, variant, TOSE70_MAX_OUTPUT)?;
    if stats.decoded_len < MIN_DECODED_BYTES || stats.consumed < MIN_COMP_BYTES {
        return Err(Error::InvalidField {
            what: "tose70_structural_validation",
            value: stats.decoded_len as u64,
        });
    }
    Ok(Tose70Asset {
        raw: slice[..out.consumed].to_vec(),
        stats,
        consumed_end: out.consumed,
    })
}

/// Parse a TOSE `0x70` stream (tries V1 then V2).
pub fn parse(slice: &[u8]) -> Result<Tose70Asset> {
    parse_with_variant(slice, Tose70Variant::V1)
        .or_else(|_| parse_with_variant(slice, Tose70Variant::V2))
}

/// Scan a GBA ROM for verified TOSE `0x70` compressed streams.
#[must_use]
pub fn scan_tose70(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let Some(variant) = detect_tose70_engine(rom) else {
        return Vec::new();
    };
    let rlen = rom.len();
    if rlen < 0x1000 {
        return Vec::new();
    }

    // Collect 4-byte-aligned ROM pointers targeting a `0x70` header byte.
    let mut seeds = BTreeSet::new();
    let mut off = 0usize;
    while off + 4 <= rlen {
        let ptr = u32::from_le_bytes([rom[off], rom[off + 1], rom[off + 2], rom[off + 3]]);
        if ptr >= 0x0800_0200 && (ptr & 3) == 0 {
            let target = (ptr - 0x0800_0000) as usize;
            if target + TOSE70_HEADER_LEN + 8 <= rlen && rom[target] == TOSE70_TAG {
                seeds.insert(target);
            }
        }
        off += 4;
    }

    let mut out = Vec::new();
    let mut covered_end = 0usize;

    for seed in seeds {
        if seed < covered_end {
            continue;
        }
        let mut cur = seed;
        while cur + TOSE70_HEADER_LEN + 8 <= rlen && rom[cur] == TOSE70_TAG {
            let out_len = (rom[cur + 1] as usize)
                | ((rom[cur + 2] as usize) << 8)
                | ((rom[cur + 3] as usize) << 16);
            if !(MIN_DECODED_BYTES..=MAX_SCAN_DECODED_BYTES).contains(&out_len) {
                break;
            }
            let Ok((_, stats)) =
                decode_tose70_variant_with_stats(&rom[cur..], variant, MAX_SCAN_DECODED_BYTES)
            else {
                break;
            };
            if stats.consumed < MIN_COMP_BYTES || cur + stats.consumed > rlen {
                break;
            }
            let end = align_up_4(cur + stats.consumed).min(rlen);
            out.push(DetectedFormatExtent {
                format_id: FORMAT_ID_TOSE_70,
                offset: cur,
                size: stats.consumed,
                subkind: match variant {
                    Tose70Variant::V1 => "tose70_v1",
                    Tose70Variant::V2 => "tose70_v2",
                },
            });
            covered_end = covered_end.max(end);
            cur = end;
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_synthetic_tose70_rom_and_rejects_ungated() {
        let mut plain = vec![0x55u8; 256];
        for (i, b) in plain.iter_mut().enumerate() {
            *b = ((i * 3) & 0xFF) as u8;
        }
        let enc = encode_tose70(&plain).expect("encode");

        let mut rom = vec![0u8; 0x4000];
        // Without engine signature -> 0 hits
        rom[0x2000..0x2000 + enc.len()].copy_from_slice(&enc);
        rom[0x1000..0x1004].copy_from_slice(&(0x0800_2000u32).to_le_bytes());
        assert!(scan_tose70(&rom).is_empty());

        // With engine signature -> 1 verified hit
        rom[0x0400..0x0400 + TOSE70_V1_ENGINE_SIG.len()].copy_from_slice(TOSE70_V1_ENGINE_SIG);
        let hits = scan_tose70(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, 0x2000);
        assert_eq!(hits[0].size, enc.len());
    }
}
