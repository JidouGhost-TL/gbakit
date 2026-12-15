//! Hudson Soft `0x80` / `0x90` / `0xE0` BPE + 16-bit LZSS ROM scanner (`compress.hudson-80`).
//!
//! Strictly engine-gated on the 16-byte Thumb Hudson Soft `0x80..0xF0` dispatcher prologue
//! (`AMMJ` `0x0800c894`), then performs full decompression verification on every 4-byte-aligned
//! ROM-pointer-referenced `0x80`/`0x90`/`0xE0` stream and contiguous chained runs.

#![forbid(unsafe_code)]

use std::collections::BTreeSet;

use formatkit_core::{Error, Result};
use gba_compress::{
    decode_hudson80_with_stats, encode_hudson80, Hudson80Mode, Hudson80Stats, HUDSON80_HEADER_LEN,
    HUDSON80_MAX_OUTPUT,
};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_HUDSON_80};

/// 16-byte Thumb prologue of Hudson Soft's `0x80..0xF0` decompression dispatcher (`AMMJ`).
const HUDSON80_ENGINE_SIG: &[u8] = &[
    0x70, 0xB5, 0x05, 0x1C, 0x0E, 0x1C, 0x29, 0x78, 0x08, 0x09, 0x01, 0x35, 0x2A, 0x78, 0x01,
    0x35,
];

const MIN_DECODED_BYTES: usize = 32;
const MAX_SCAN_DECODED_BYTES: usize = 256 * 1024;
const MIN_COMP_BYTES: usize = 16;

/// Returns `true` if `rom` embeds the Hudson Soft `0x80..0xF0` dispatcher.
#[must_use]
pub fn has_hudson80_engine(rom: &[u8]) -> bool {
    rom.windows(HUDSON80_ENGINE_SIG.len())
        .any(|w| w == HUDSON80_ENGINE_SIG)
}

/// Parsed Hudson Soft `0x80` / `0x90` / `0xE0` compressed stream (`compress.hudson-80`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hudson80Asset {
    pub raw: Vec<u8>,
    pub stats: Hudson80Stats,
    pub consumed_end: usize,
}

impl Hudson80Asset {
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    pub fn decode(&self) -> Result<Vec<u8>> {
        let (out, _) = decode_hudson80_with_stats(&self.raw, HUDSON80_MAX_OUTPUT)?;
        Ok(out.bytes)
    }

    pub fn from_uncompressed(data: &[u8]) -> Result<Self> {
        let raw = encode_hudson80(data)?;
        parse(&raw)
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Parse and validate a Hudson Soft `0x80`/`0x90`/`0xE0` stream.
pub fn parse(slice: &[u8]) -> Result<Hudson80Asset> {
    let (out, stats) = decode_hudson80_with_stats(slice, HUDSON80_MAX_OUTPUT)?;
    if stats.decoded_len < MIN_DECODED_BYTES || stats.consumed < MIN_COMP_BYTES {
        return Err(Error::InvalidField {
            what: "hudson80_structural_validation",
            value: stats.decoded_len as u64,
        });
    }
    Ok(Hudson80Asset {
        raw: slice[..out.consumed].to_vec(),
        stats,
        consumed_end: out.consumed,
    })
}

fn is_hudson80_tag(b: u8) -> bool {
    matches!(b & 0xF0, 0x80 | 0x90 | 0xE0) && (b & 0x0F) == 0
}

/// Scan a GBA ROM for verified Hudson Soft `0x80` / `0x90` / `0xE0` compressed streams.
#[must_use]
pub fn scan_hudson80(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    if !has_hudson80_engine(rom) || rom.len() < 0x1000 {
        return Vec::new();
    }
    let rlen = rom.len();

    let mut seeds = BTreeSet::new();
    let mut off = 0usize;
    while off + 4 <= rlen {
        let ptr = u32::from_le_bytes([rom[off], rom[off + 1], rom[off + 2], rom[off + 3]]);
        if ptr >= 0x0800_0200 && (ptr & 3) == 0 {
            let target = (ptr - 0x0800_0000) as usize;
            if target + HUDSON80_HEADER_LEN + 8 <= rlen && is_hudson80_tag(rom[target]) {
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
        while cur + HUDSON80_HEADER_LEN + 8 <= rlen && is_hudson80_tag(rom[cur]) {
            let out_len = (rom[cur + 1] as usize)
                | ((rom[cur + 2] as usize) << 8)
                | ((rom[cur + 3] as usize) << 16);
            if !(MIN_DECODED_BYTES..=MAX_SCAN_DECODED_BYTES).contains(&out_len) {
                break;
            }
            let Ok((_, stats)) = decode_hudson80_with_stats(&rom[cur..], MAX_SCAN_DECODED_BYTES)
            else {
                break;
            };
            if stats.consumed < MIN_COMP_BYTES || cur + stats.consumed > rlen {
                break;
            }
            let end = align_up_4(cur + stats.consumed).min(rlen);
            out.push(DetectedFormatExtent {
                format_id: FORMAT_ID_HUDSON_80,
                offset: cur,
                size: stats.consumed,
                subkind: match stats.mode {
                    Hudson80Mode::BpeLz16 => "hudson80_bpe_lz16",
                    Hudson80Mode::BpeOnly => "hudson90_bpe",
                    Hudson80Mode::Lz16Only => "hudsone0_lz16",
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
    fn scans_synthetic_hudson80_rom_and_rejects_ungated() {
        let mut plain = Vec::new();
        for i in 0..128u16 {
            plain.extend_from_slice(&(i & 0x0F).to_le_bytes());
        }
        let enc = encode_hudson80(&plain).expect("encode");

        let mut rom = vec![0u8; 0x4000];
        rom[0x2000..0x2000 + enc.len()].copy_from_slice(&enc);
        rom[0x1000..0x1004].copy_from_slice(&(0x0800_2000u32).to_le_bytes());
        assert!(scan_hudson80(&rom).is_empty());

        rom[0x0400..0x0400 + HUDSON80_ENGINE_SIG.len()].copy_from_slice(HUDSON80_ENGINE_SIG);
        let hits = scan_hudson80(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, 0x2000);
        assert_eq!(hits[0].size, enc.len());
    }
}
