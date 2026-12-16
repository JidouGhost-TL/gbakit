//! Artoon headerless 24-bit BE Kosinski-variant LZSS parser, writer, and ROM scanner
//! (`compress.artoon-be24-lzss`).
//!
//! Strictly gated on the 26-byte Thumb IWRAM decompressor signature verified in
//! *Yoshi Topsy-Turvy* (`KYGE`, ROM `0x080002AE` copied to IWRAM `0x030000B6`).

#![forbid(unsafe_code)]

use formatkit_core::Result;
use gba_compress::{
    decode_artoon_be24_lzss_with_stats, encode_artoon_be24_lzss, ArtoonBe24LzssStats,
    ARTOON_BE24_LZSS_HEADER_LEN, ARTOON_BE24_LZSS_MAX_OUTPUT,
};

use super::{DetectedFormatExtent, FORMAT_ID_ARTOON_BE24_LZSS};
use crate::HEADER_SIZE;

/// 26-byte Thumb IWRAM decompressor signature (`adds r0, #3` + `-256`/`-8192` literal pool)
/// verified in *Yoshi Topsy-Turvy* (`KYGE` at ROM `0x0002AE`).
pub const ARTOON_BE24_LZSS_THUMB_SIG: [u8; 26] = [
    0x03, 0x30, 0x03, 0x4B, 0x04, 0x4A, 0x99, 0x46, 0x90, 0x46, 0x01, 0x27, 0x00, 0x25, 0x12,
    0xE0, 0x00, 0x00, 0x00, 0xFF, 0xFF, 0xFF, 0x00, 0xE0, 0xFF, 0xFF,
];

/// Minimum uncompressed size accepted during ROM scanning to avoid trivial accidental matches.
const MIN_SCAN_UNCOMP: usize = 32;
/// Maximum uncompressed size scanned per stream (256 KiB).
const MAX_SCAN_UNCOMP: usize = 256 * 1024;
/// Minimum compressed byte length accepted during ROM scanning.
const MIN_SCAN_CONSUMED: usize = 16;

/// Parsed standalone Artoon BE24 LZSS compressed stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtoonBe24LzssAsset {
    /// Raw encoded stream bytes (`0..consumed_end`) for byte-identical repacking.
    pub raw: Vec<u8>,
    /// Decode-time statistics and header metadata.
    pub stats: ArtoonBe24LzssStats,
    /// Exact consumed byte length.
    pub consumed_end: usize,
}

impl ArtoonBe24LzssAsset {
    /// Exact consumed byte length of this stream.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Decompress this stream into raw bytes.
    pub fn decode(&self) -> Result<Vec<u8>> {
        let (outcome, _) =
            decode_artoon_be24_lzss_with_stats(&self.raw, ARTOON_BE24_LZSS_MAX_OUTPUT)?;
        Ok(outcome.bytes)
    }

    /// Encode uncompressed bytes as an [`ArtoonBe24LzssAsset`].
    pub fn from_uncompressed(data: &[u8]) -> Result<Self> {
        let raw = encode_artoon_be24_lzss(data)?;
        parse(&raw)
    }

    /// Serialize this stream back into its exact original bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Parse and strictly validate an Artoon BE24 LZSS stream starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<ArtoonBe24LzssAsset> {
    let (outcome, stats) = decode_artoon_be24_lzss_with_stats(slice, ARTOON_BE24_LZSS_MAX_OUTPUT)?;
    Ok(ArtoonBe24LzssAsset {
        raw: slice[..outcome.consumed].to_vec(),
        stats,
        consumed_end: outcome.consumed,
    })
}

/// Returns `true` if `rom` contains the exact 26-byte Thumb IWRAM decompressor signature.
#[must_use]
pub fn has_artoon_be24_lzss_decompressor(rom: &[u8]) -> bool {
    let search_end = rom.len().min(0x8_0000);
    rom[..search_end]
        .windows(ARTOON_BE24_LZSS_THUMB_SIG.len())
        .any(|w| w == ARTOON_BE24_LZSS_THUMB_SIG)
}

/// Scan a GBA ROM image for Artoon BE24 Kosinski-variant LZSS streams.
///
/// Strictly gated on [`has_artoon_be24_lzss_decompressor`]. Because streams in *Yoshi
/// Topsy-Turvy* are packed tightly without 4-byte alignment (e.g. `0x29CB03`, `0x29CEDE`),
/// the scanner steps byte-granularly once the engine signature is confirmed and requires
/// exact `0x0000` EOF termination matching the declared 24-bit BE uncompressed size.
pub fn scan_artoon_be24_lzss(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    if rom.len() < HEADER_SIZE + ARTOON_BE24_LZSS_HEADER_LEN + 6
        || !has_artoon_be24_lzss_decompressor(rom)
    {
        return found;
    }

    // Start scanning after the initial ARM/Thumb executable code region if possible,
    // or from HEADER_SIZE while requiring streams to actually compress or be valid.
    // Note: in KYGE code ends around 0x045000, and the decompressor itself sits at 0x0002A4.
    let mut pos = HEADER_SIZE;
    while pos + ARTOON_BE24_LZSS_HEADER_LEN + 6 <= rom.len() {
        let b0 = rom[pos];
        if b0 <= 0x03 {
            let uncomp =
                ((b0 as usize) << 16) | ((rom[pos + 1] as usize) << 8) | (rom[pos + 2] as usize);
            if (MIN_SCAN_UNCOMP..=MAX_SCAN_UNCOMP).contains(&uncomp) {
                if let Ok((_, stats)) =
                    decode_artoon_be24_lzss_with_stats(&rom[pos..], MAX_SCAN_UNCOMP)
                {
                    if stats.consumed >= MIN_SCAN_CONSUMED
                        && (stats.short_matches + stats.long_matches) >= 1
                    {
                        found.push(DetectedFormatExtent {
                            format_id: FORMAT_ID_ARTOON_BE24_LZSS,
                            subkind: "artoon_be24_lzss",
                            offset: pos,
                            size: stats.consumed,
                        });
                        pos = pos.saturating_add(stats.consumed);
                        continue;
                    }
                }
            }
        }
        pos += 1;
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_requires_decompressor_signature() {
        let plain = b"YOSHI TOPSY-TURVY ARTOON BE24 LZSS TEST! ".repeat(16);
        let stream = encode_artoon_be24_lzss(&plain).expect("encode");

        // Without signature: 0 hits.
        let mut rom = vec![0u8; 0x1000];
        rom[0x400..0x400 + stream.len()].copy_from_slice(&stream);
        assert!(scan_artoon_be24_lzss(&rom).is_empty());

        // With signature: exact hit.
        rom[0x2AE..0x2AE + ARTOON_BE24_LZSS_THUMB_SIG.len()]
            .copy_from_slice(&ARTOON_BE24_LZSS_THUMB_SIG);
        let hits = scan_artoon_be24_lzss(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, 0x400);
        assert_eq!(hits[0].size, stream.len());

        let parsed = parse(&rom[hits[0].offset..hits[0].offset + hits[0].size]).expect("parse");
        assert_eq!(parsed.decode().expect("decode"), plain);
        assert_eq!(parsed.to_bytes().expect("to_bytes"), stream);
    }
}
