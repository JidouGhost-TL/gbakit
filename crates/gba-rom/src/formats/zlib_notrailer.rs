//! ZLIB-headered raw DEFLATE (stripped Adler-32 trailer) parser, writer, and ROM scanner
//! (`compress.zlib-notrailer`).
//!
//! Recovers RFC 1951 raw DEFLATE streams prefixed with a standard 2-byte RFC 1950 ZLIB
//! header (`0x78` + `0x01`/`0x5E`/`0x9C`/`0xDA`) whose trailing 4-byte Adler-32 checksum
//! was stripped by the studio's build tool (e.g. Lucky Chicken Games / Conspiracy
//! *An American Tail - Fievel's Gold Rush* `AFGE`).

#![forbid(unsafe_code)]

use formatkit_core::checksum::adler32;
use formatkit_core::{u32_at_endian, Endian, Result};
use gba_compress::{
    decode_zlib_notrailer_with_stats, encode_zlib_notrailer, is_valid_zlib_notrailer_header,
    ZlibNoTrailerStats, ZLIB_NOTRAILER_MAX_OUTPUT,
};

use super::{DetectedFormatExtent, FORMAT_ID_ZLIB_NOTRAILER};
use crate::HEADER_SIZE;

/// Minimum compressed length (including 2-byte ZLIB header) accepted during ROM scanning.
const MIN_SCAN_CONSUMED: usize = 16;
/// Minimum uncompressed length accepted during ROM scanning.
const MIN_SCAN_UNCOMP: usize = 64;
/// Maximum uncompressed length accepted during ROM scanning (512 KiB).
const MAX_SCAN_UNCOMP: usize = 512 * 1024;
/// Minimum number of verified streams required in a ROM to guard against accidental
/// 2-byte `0x78` header coincidences.
const MIN_ROM_STREAMS: usize = 4;

/// Parsed ZLIB-headered raw DEFLATE stream without Adler-32 trailer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZlibNoTrailerAsset {
    /// Raw encoded stream bytes (`0..consumed_end`) for byte-identical repacking.
    pub raw: Vec<u8>,
    /// Decode-time metadata.
    pub stats: ZlibNoTrailerStats,
    /// Exact consumed byte length.
    pub consumed_end: usize,
}

impl ZlibNoTrailerAsset {
    /// Exact consumed byte length of this stream.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Decompress this stream into raw bytes.
    pub fn decode(&self) -> Result<Vec<u8>> {
        let (outcome, _) =
            decode_zlib_notrailer_with_stats(&self.raw, ZLIB_NOTRAILER_MAX_OUTPUT)?;
        Ok(outcome.bytes)
    }

    /// Compress raw bytes into a [`ZlibNoTrailerAsset`].
    pub fn from_uncompressed(data: &[u8]) -> Result<Self> {
        let raw = encode_zlib_notrailer(data)?;
        parse(&raw)
    }

    /// Serialize this stream back into its exact original bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Parse and strictly validate a ZLIB-headered raw DEFLATE stream starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<ZlibNoTrailerAsset> {
    let (outcome, stats) = decode_zlib_notrailer_with_stats(slice, ZLIB_NOTRAILER_MAX_OUTPUT)?;
    Ok(ZlibNoTrailerAsset {
        raw: slice[..outcome.consumed].to_vec(),
        stats,
        consumed_end: outcome.consumed,
    })
}

/// Scan a GBA ROM image for ZLIB-headered raw DEFLATE streams without Adler-32 trailers.
///
/// Streams that DO have a valid trailing 4-byte Adler-32 checksum are skipped so standard
/// `compress.zlib` retains ownership of full RFC 1950 streams.
pub fn scan_zlib_notrailer(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    if rom.len() < HEADER_SIZE + MIN_SCAN_CONSUMED {
        return found;
    }

    let mut pos = HEADER_SIZE;
    while pos + MIN_SCAN_CONSUMED <= rom.len() {
        if is_valid_zlib_notrailer_header(rom[pos], rom[pos + 1]) {
            if let Ok((outcome, stats)) =
                decode_zlib_notrailer_with_stats(&rom[pos..], MAX_SCAN_UNCOMP)
            {
                if stats.consumed >= MIN_SCAN_CONSUMED
                    && stats.output_len >= MIN_SCAN_UNCOMP
                    && stats.output_len > stats.consumed
                {
                    // Skip full RFC 1950 ZLIB streams that carry a valid Adler-32 trailer.
                    let trailer_off = pos + stats.consumed;
                    let has_valid_adler32 = trailer_off + 4 <= rom.len()
                        && u32_at_endian(rom, trailer_off, Endian::Big)
                            .is_ok_and(|stored| stored == adler32(&outcome.bytes));
                    if !has_valid_adler32 {
                        found.push(DetectedFormatExtent {
                            format_id: FORMAT_ID_ZLIB_NOTRAILER,
                            subkind: "zlib_notrailer",
                            offset: pos,
                            size: stats.consumed,
                        });
                        pos = pos.saturating_add(stats.consumed);
                        continue;
                    }
                    // Advance past full ZLIB stream + Adler-32 trailer.
                    pos = trailer_off + 4;
                    continue;
                }
            }
        }
        pos += 1;
    }

    if found.len() < MIN_ROM_STREAMS {
        found.clear();
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_stripped_adler32_streams_and_skips_full_zlib() {
        let plain = b"Fievel's Gold Rush stripped-Adler32 ZLIB payload! ".repeat(8);
        let stripped = encode_zlib_notrailer(&plain).expect("encode");

        let mut rom = vec![0u8; 0x2000];
        for i in 0..4 {
            let off = 0x200 + i * 0x200;
            rom[off..off + stripped.len()].copy_from_slice(&stripped);
            // Put non-matching trailer bytes
            rom[off + stripped.len()..off + stripped.len() + 4]
                .copy_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF]);
        }

        // Put a 5th stream WITH a valid Adler-32 trailer: scanner must skip it.
        let full_off = 0xC00;
        rom[full_off..full_off + stripped.len()].copy_from_slice(&stripped);
        let csum = adler32(&plain).to_be_bytes();
        rom[full_off + stripped.len()..full_off + stripped.len() + 4].copy_from_slice(&csum);

        let hits = scan_zlib_notrailer(&rom);
        assert_eq!(hits.len(), 4);
        assert_eq!(hits[0].offset, 0x200);
        assert_eq!(hits[0].size, stripped.len());
    }
}
