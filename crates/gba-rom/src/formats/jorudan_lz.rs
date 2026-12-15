//! Jorudan `0xC0` 4:12 MSB-first LZSS ROM scanner (`compress.jorudan-lz`).
//!
//! Discovers 4-byte-aligned Jorudan `0xC0xxxxxx` streams verified by full clean-room
//! decompression (exact `comp_size` consumption, exact `decomp_size` output, `>= 4` matches,
//! `comp_size < decomp_size`, `decomp_size >= 32`, and `>= 3` verified streams per ROM).

#![forbid(unsafe_code)]

use formatkit_core::{Error, Result};
use gba_compress::{
    decode_jorudan_lz_with_stats, encode_jorudan_lz, JorudanLzStats, JORUDAN_LZ_HEADER_LEN,
    JORUDAN_LZ_MAX_OUTPUT, JORUDAN_LZ_TAG,
};

use super::{DetectedFormatExtent, FORMAT_ID_JORUDAN_LZ};

const MIN_DECODED_BYTES: usize = 32;
const MIN_COMP_BYTES: usize = 12;
const MIN_MATCHES: usize = 4;
const MIN_ROM_HITS: usize = 3;

/// Parsed Jorudan `0xC0` LZSS compressed asset stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JorudanLzAsset {
    /// Verbatim encoded stream bytes (`0..consumed_end`) for byte-identical repacking.
    pub raw: Vec<u8>,
    /// Decode-time statistics and header metadata.
    pub stats: JorudanLzStats,
    /// Exact consumed byte length (`8 + comp_size`).
    pub consumed_end: usize,
}

impl JorudanLzAsset {
    /// Exact consumed byte length of this stream.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Decompress this stream into raw bytes.
    pub fn decode(&self) -> Result<Vec<u8>> {
        let (outcome, _) = decode_jorudan_lz_with_stats(&self.raw, JORUDAN_LZ_MAX_OUTPUT)?;
        Ok(outcome.bytes)
    }

    /// Encode uncompressed bytes into a new [`JorudanLzAsset`].
    pub fn from_uncompressed(data: &[u8]) -> Result<Self> {
        let raw = encode_jorudan_lz(data)?;
        parse(&raw)
    }

    /// Serialize this stream back into its exact original bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Parse and strictly validate a Jorudan `0xC0` LZSS stream starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<JorudanLzAsset> {
    let (outcome, stats) = decode_jorudan_lz_with_stats(slice, JORUDAN_LZ_MAX_OUTPUT)?;
    if stats.decoded_len < MIN_DECODED_BYTES
        || (stats.header.comp_size as usize) < MIN_COMP_BYTES
        || (stats.header.comp_size as usize) >= stats.decoded_len
        || stats.matches < MIN_MATCHES
    {
        return Err(Error::InvalidField {
            what: "Jorudan LZ structural validation",
            value: stats.decoded_len as u64,
        });
    }
    Ok(JorudanLzAsset {
        raw: slice[..outcome.consumed].to_vec(),
        stats,
        consumed_end: outcome.consumed,
    })
}

/// Scan a GBA ROM image for verified Jorudan `0xC0` LZSS streams (`compress.jorudan-lz`).
pub fn scan_jorudan_lz(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    if rom.len() < 0x100 + JORUDAN_LZ_HEADER_LEN + MIN_COMP_BYTES {
        return found;
    }

    let mut pos = 0x100usize;
    let limit = rom.len() - JORUDAN_LZ_HEADER_LEN;
    while pos < limit {
        // Fast header prefilter: tag == 0xC0, decomp_size < 256 KiB (byte 2 < 4),
        // comp_size < 256 KiB (byte 7 == 0, byte 6 < 4).
        if rom[pos + 3] == JORUDAN_LZ_TAG
            && rom[pos + 2] < 4
            && rom[pos + 7] == 0
            && rom[pos + 6] < 4
        {
            if let Ok((_, stats)) = decode_jorudan_lz_with_stats(&rom[pos..], JORUDAN_LZ_MAX_OUTPUT)
            {
                let comp = stats.header.comp_size as usize;
                if stats.decoded_len >= MIN_DECODED_BYTES
                    && comp >= MIN_COMP_BYTES
                    && comp < stats.decoded_len
                    && stats.matches >= MIN_MATCHES
                {
                    found.push(DetectedFormatExtent {
                        format_id: FORMAT_ID_JORUDAN_LZ,
                        subkind: "jorudan_lz",
                        offset: pos,
                        size: stats.consumed,
                    });
                    pos = (pos + stats.consumed + 3) & !3;
                    continue;
                }
            }
        }
        pos += 4;
    }

    if found.len() < MIN_ROM_HITS {
        found.clear();
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_scan_jorudan_lz() {
        let mut rom = vec![0u8; 0x200];
        let mut expected = Vec::new();
        for idx in 0..4u8 {
            let mut raw = Vec::new();
            for j in 0..32u8 {
                raw.extend_from_slice(&[idx, j, 0x00, 0x00, 0x00, 0xAA, 0xBB, 0xCC]);
            }
            let asset = JorudanLzAsset::from_uncompressed(&raw).unwrap();
            assert_eq!(asset.decode().unwrap(), raw);
            let bytes = asset.to_bytes().unwrap();
            let off = rom.len();
            expected.push((off, bytes.len()));
            rom.extend_from_slice(&bytes);
            while (rom.len() & 3) != 0 {
                rom.push(0);
            }
        }

        let hits = scan_jorudan_lz(&rom);
        assert_eq!(hits.len(), expected.len());
        for (hit, &(off, len)) in hits.iter().zip(&expected) {
            assert_eq!(hit.offset, off);
            assert_eq!(hit.size, len);
            assert_eq!(hit.format_id, FORMAT_ID_JORUDAN_LZ);
        }
    }
}
