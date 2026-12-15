//! Mind's Eye Dynamic-Window Bitstream LZ ROM Scanner (`compress.mindseye-lz`).
//!
//! Strictly engine-gated on the 32-byte Thumb decompressor prologue (`FUN_0801549c` in
//! *Sheep* `AEPP` / `AHIJ`), which matches retail Mind's Eye GBA ROMs with `0%` false
//! positives across all non-matching ROMs.

#![forbid(unsafe_code)]

use std::collections::BTreeSet;

use formatkit_core::{Error, Result};
use gba_compress::{
    decode_mindseye_lz_with_stats, encode_mindseye_lz, MindseyeLzStats, MINDSEYE_LZ_HEADER_LEN,
    MINDSEYE_LZ_MAX_OUTPUT,
};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_MINDSEYE_LZ};
use crate::ROM_BUS_BASE;

/// 32-byte Thumb prologue signature of Mind's Eye LZ core decompressor (`FUN_0801549c`).
pub const MINDSEYE_LZ_THUMB_SIG: [u8; 32] = [
    0xF0, 0xB5, 0x57, 0x46, 0x4E, 0x46, 0x45, 0x46, 0xE0, 0xB4, 0x84, 0xB0, 0x00, 0x92, 0x05, 0x1C,
    0x8C, 0x46, 0x00, 0x20, 0x01, 0x90, 0x00, 0x21, 0x02, 0x91, 0x01, 0x23, 0x03, 0x93, 0x90, 0x42,
];

/// Minimum uncompressed byte length accepted by parser/scanner.
const MIN_DECODED_BYTES: usize = 16;

/// Minimum compressed byte length (including 4-byte header).
const MIN_COMP_BYTES: usize = 8;

/// Maximum scan offset for the Thumb engine signature (first 512 KiB of ROM).
const SIG_SEARCH_LIMIT: usize = 512 * 1024;

/// Returns `true` iff the ROM contains the Mind's Eye LZ Thumb decompressor signature.
#[must_use]
pub fn has_mindseye_lz_sig(rom: &[u8]) -> bool {
    let limit = rom.len().min(SIG_SEARCH_LIMIT);
    rom[..limit]
        .windows(MINDSEYE_LZ_THUMB_SIG.len())
        .any(|w| w == MINDSEYE_LZ_THUMB_SIG)
}

/// Parsed Mind's Eye LZ compressed stream (`compress.mindseye-lz`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MindseyeLzAsset {
    /// Verbatim encoded stream bytes (`0..consumed_end`) for byte-identical repacking.
    pub raw: Vec<u8>,
    /// Decode-time statistics.
    pub stats: MindseyeLzStats,
    /// Exact consumed byte length (including 4-byte header).
    pub consumed_end: usize,
}

impl MindseyeLzAsset {
    /// Exact consumed byte length of this stream.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Decompress this stream into raw bytes.
    pub fn decode(&self) -> Result<Vec<u8>> {
        let (outcome, _) = decode_mindseye_lz_with_stats(&self.raw, MINDSEYE_LZ_MAX_OUTPUT)?;
        Ok(outcome.bytes)
    }

    /// Encode uncompressed bytes into a new [`MindseyeLzAsset`].
    pub fn from_uncompressed(data: &[u8]) -> Result<Self> {
        let raw = encode_mindseye_lz(data)?;
        parse(&raw)
    }

    /// Serialize back to exact original bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Parse and strictly validate a Mind's Eye LZ stream at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<MindseyeLzAsset> {
    let (outcome, stats) = decode_mindseye_lz_with_stats(slice, MINDSEYE_LZ_MAX_OUTPUT)?;
    if stats.decoded_len < MIN_DECODED_BYTES
        || stats.consumed < MIN_COMP_BYTES
        || stats.consumed >= stats.decoded_len * 2
        || stats.matches == 0
    {
        return Err(Error::InvalidField {
            what: "Mind's Eye LZ structural validation",
            value: stats.decoded_len as u64,
        });
    }
    Ok(MindseyeLzAsset {
        raw: slice[..outcome.consumed].to_vec(),
        stats,
        consumed_end: outcome.consumed,
    })
}

/// Fast header pre-check + full decompression validation at `rom[pos..]`.
fn probe_stream(rom: &[u8], pos: usize) -> Option<MindseyeLzStats> {
    if pos + MINDSEYE_LZ_HEADER_LEN + 4 > rom.len() {
        return None;
    }
    let out_len = u32::from_le_bytes([rom[pos], rom[pos + 1], rom[pos + 2], rom[pos + 3]]) as usize;
    if !(MIN_DECODED_BYTES..=MINDSEYE_LZ_MAX_OUTPUT).contains(&out_len) {
        return None;
    }
    let (_, stats) = decode_mindseye_lz_with_stats(&rom[pos..], MINDSEYE_LZ_MAX_OUTPUT).ok()?;
    if stats.consumed < MIN_COMP_BYTES
        || stats.consumed >= stats.decoded_len * 2
        || stats.matches == 0
    {
        return None;
    }
    Some(stats)
}

/// Scan a Mind's Eye GBA ROM for pointer-backed and bank-chained `compress.mindseye-lz` streams.
pub fn scan_mindseye_lz(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    if !has_mindseye_lz_sig(rom) {
        return Vec::new();
    }

    let mut ptrs = BTreeSet::new();
    for &chunk in rom.as_chunks::<4>().0 {
        let word = u32::from_le_bytes(chunk);
        if word >= ROM_BUS_BASE && (word & 3) == 0 {
            let off = (word - ROM_BUS_BASE) as usize;
            if off >= 0x40000 && off + 8 < rom.len() {
                ptrs.insert(off);
            }
        }
    }

    let mut visited = BTreeSet::new();
    let mut found: Vec<(usize, usize)> = Vec::new();

    for &start in &ptrs {
        let mut cur = start;
        while !visited.contains(&cur) && cur + 8 < rom.len() {
            let Some(stats) = probe_stream(rom, cur) else {
                break;
            };
            visited.insert(cur);
            found.push((cur, stats.consumed));
            let next = align_up_4(cur + stats.consumed);
            if next <= cur || next + 8 >= rom.len() {
                break;
            }
            // Continue chaining if next 4-byte-aligned offset is also a pointer target
            // or another valid Mind's Eye LZ stream.
            if ptrs.contains(&next) || probe_stream(rom, next).is_some() {
                cur = next;
            } else {
                break;
            }
        }
    }

    found.sort_unstable_by_key(|&(off, _)| off);
    let mut out = Vec::with_capacity(found.len());
    let mut cursor = 0usize;
    for (off, size) in found {
        if off < cursor {
            continue;
        }
        cursor = off + size;
        out.push(DetectedFormatExtent {
            format_id: FORMAT_ID_MINDSEYE_LZ,
            subkind: "mindseye_lz",
            offset: off,
            size,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_asset() {
        let data = b"MINDSEYE_ASSET_TEST_MINDSEYE_ASSET_TEST_0123456789".repeat(4);
        let asset = MindseyeLzAsset::from_uncompressed(&data).unwrap();
        assert_eq!(asset.decode().unwrap(), data);
        assert_eq!(asset.to_bytes().unwrap(), asset.raw);
    }
}
