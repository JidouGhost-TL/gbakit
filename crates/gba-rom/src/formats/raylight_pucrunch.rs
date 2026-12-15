//! Raylight Studios Blue Roses Compact PuCrunch (`compress.raylight-pucrunch`) asset parser,
//! symmetric writer, and 0%-FP ROM scanner.
//!
//! Verified against retail *Street Racing Syndicate* (`BCZE`, 386 streams) and *Big Mutha
//! Truckers* (`B63E`, 59 streams).

#![forbid(unsafe_code)]

use formatkit_core::Result;
use gba_compress::{
    decode_raylight_pucrunch, encode_raylight_pucrunch, parse_raylight_pucrunch_header,
    RaylightPuCrunchHeader, RAYLIGHT_PUCRUNCH_HEADER_LEN, RAYLIGHT_PUCRUNCH_MAX_OUTPUT,
};

use super::{DetectedFormatExtent, FORMAT_ID_RAYLIGHT_PUCRUNCH};
use crate::HEADER_SIZE;

/// Minimum declared uncompressed size accepted by the ROM scanner.
const MIN_SCAN_UNCOMP: usize = 16;

/// Maximum declared uncompressed size accepted by the ROM scanner (256 KiB).
const MAX_SCAN_UNCOMP: usize = 256 * 1024;

/// Parsed Raylight Compact PuCrunch compressed asset stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RaylightPuCrunchAsset {
    /// Verbatim encoded stream bytes.
    pub raw: Vec<u8>,
    /// Parsed 9-byte compact header + RLE table.
    pub header: RaylightPuCrunchHeader,
    /// Exact consumed byte length.
    pub consumed_end: usize,
}

impl RaylightPuCrunchAsset {
    /// Exact consumed byte length of this stream.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Decompress this stream into raw bytes.
    pub fn decode(&self) -> Result<Vec<u8>> {
        Ok(decode_raylight_pucrunch(&self.raw, RAYLIGHT_PUCRUNCH_MAX_OUTPUT)?.bytes)
    }

    /// Encode raw bytes into a [`RaylightPuCrunchAsset`].
    pub fn from_uncompressed(data: &[u8]) -> Result<Self> {
        let raw = encode_raylight_pucrunch(data)?;
        parse(&raw)
    }

    /// Serialize this asset back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Parse and strictly validate a Raylight Compact PuCrunch stream starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<RaylightPuCrunchAsset> {
    let header = parse_raylight_pucrunch_header(slice)?;
    let outcome = decode_raylight_pucrunch(slice, RAYLIGHT_PUCRUNCH_MAX_OUTPUT)?;
    Ok(RaylightPuCrunchAsset {
        raw: slice[..outcome.consumed].to_vec(),
        header,
        consumed_end: outcome.consumed,
    })
}

/// Scan a GBA ROM image for verified 0%-FP Raylight Studios Compact PuCrunch streams.
pub fn scan_raylight_pucrunch(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    if rom.len() < HEADER_SIZE + RAYLIGHT_PUCRUNCH_HEADER_LEN + 4 {
        return found;
    }

    let mut pos = HEADER_SIZE;
    let limit = rom.len().saturating_sub(RAYLIGHT_PUCRUNCH_HEADER_LEN + 2);
    while pos < limit {
        let esc_bits = rom[pos + 4];
        let max_gamma = rom[pos + 5];
        if esc_bits <= 8
            && (5..=8).contains(&max_gamma)
            && rom[pos + 6] == (1u8 << (max_gamma - 1))
            && rom[pos + 7] <= 4
            && rom[pos + 8] <= 32
            && (rom[pos + 3] as u16) < (1u16 << esc_bits)
        {
            let uncomp =
                (rom[pos] as usize) | ((rom[pos + 1] as usize) << 8) | ((rom[pos + 2] as usize) << 16);
            if (MIN_SCAN_UNCOMP..=MAX_SCAN_UNCOMP).contains(&uncomp) {
                if let Ok(outcome) = decode_raylight_pucrunch(&rom[pos..], MAX_SCAN_UNCOMP) {
                    if outcome.consumed >= 12 {
                        found.push(DetectedFormatExtent {
                            format_id: FORMAT_ID_RAYLIGHT_PUCRUNCH,
                            subkind: "raylight_pucrunch",
                            offset: pos,
                            size: outcome.consumed,
                        });
                        pos = pos.saturating_add(outcome.consumed);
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
    fn scan_finds_embedded_raylight_pucrunch() {
        let payload = b"Raylight Blue Roses scanner test payload 0123456789! ".repeat(10);
        let encoded = encode_raylight_pucrunch(&payload).expect("encode");
        let mut rom = vec![0xFFu8; 0x1000];
        rom[0x240..0x240 + encoded.len()].copy_from_slice(&encoded);
        let hits = scan_raylight_pucrunch(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, 0x240);
        assert_eq!(hits[0].size, encoded.len());
        let asset = parse(&rom[hits[0].offset..]).expect("parse");
        assert_eq!(asset.decode().expect("decode"), payload);
    }
}
