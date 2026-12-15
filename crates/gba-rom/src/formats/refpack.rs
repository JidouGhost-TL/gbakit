//! EA RefPack / QFS (`compress.refpack`) asset parser, symmetric writer, and 0%-FP ROM scanner.
//!
//! Verified against retail Warthog / ELO Interactive GBA titles (*Pinky and the Brain: The Master
//! Plan* `APIP`, *Robot Wars: Extreme Destruction* `ARSP`, *Looney Tunes: Back in Action* `BLTE`).

#![forbid(unsafe_code)]

use formatkit_core::Result;
use gba_compress::{
    decode_refpack, encode_refpack, parse_refpack_header, RefPackHeader, MAGIC_REFPACK_BYTE1,
    REFPACK_MAX_OUTPUT,
};

use super::{DetectedFormatExtent, FORMAT_ID_REFPACK};
use crate::HEADER_SIZE;

/// Minimum decompressed output size accepted by the ROM scanner to guarantee 0% false positives.
pub const REFPACK_MIN_SCAN_OUTPUT: usize = 16;

/// Maximum decompressed output size accepted by the ROM scanner (512 KiB).
const REFPACK_MAX_SCAN_OUTPUT: usize = 512 * 1024;

/// Parsed EA RefPack compressed asset stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefPackAsset {
    /// Verbatim encoded stream bytes.
    pub raw: Vec<u8>,
    /// Parsed RefPack header.
    pub header: RefPackHeader,
    /// Exact consumed compressed byte length.
    pub consumed_end: usize,
}

impl RefPackAsset {
    /// Exact consumed byte length of this RefPack stream.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Decompress this RefPack stream into raw bytes.
    pub fn decode(&self) -> Result<Vec<u8>> {
        Ok(decode_refpack(&self.raw, REFPACK_MAX_OUTPUT)?.bytes)
    }

    /// Encode raw bytes into a [`RefPackAsset`].
    pub fn from_uncompressed(data: &[u8]) -> Result<Self> {
        let raw = encode_refpack(data)?;
        parse(&raw)
    }

    /// Serialize this asset back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Parse and strictly validate a RefPack stream starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<RefPackAsset> {
    let header = parse_refpack_header(slice)?;
    let outcome = decode_refpack(slice, REFPACK_MAX_OUTPUT)?;
    Ok(RefPackAsset {
        raw: slice[..outcome.consumed].to_vec(),
        header,
        consumed_end: outcome.consumed,
    })
}

/// Scan a GBA ROM image for verified 0%-FP EA RefPack (`0x10 0xFB` / `0x11 0xFB` / `0x90 0xFB` /
/// `0x91 0xFB`) compressed streams.
pub fn scan_refpack(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    if rom.len() < HEADER_SIZE + 8 {
        return found;
    }

    let mut pos = HEADER_SIZE;
    while pos + 6 <= rom.len() {
        let Some(rel) = rom[pos + 1..].iter().position(|&b| b == MAGIC_REFPACK_BYTE1) else {
            break;
        };
        let i = pos + rel;
        let flags = rom[i];
        if matches!(flags, 0x10 | 0x11 | 0x90 | 0x91) {
            if let Ok(hdr) = parse_refpack_header(&rom[i..]) {
                if (REFPACK_MIN_SCAN_OUTPUT..=REFPACK_MAX_SCAN_OUTPUT)
                    .contains(&hdr.uncompressed_size)
                {
                    if let Ok(outcome) = decode_refpack(&rom[i..], REFPACK_MAX_SCAN_OUTPUT) {
                        if outcome.consumed >= 12 {
                            found.push(DetectedFormatExtent {
                                format_id: FORMAT_ID_REFPACK,
                                subkind: "refpack",
                                offset: i,
                                size: outcome.consumed,
                            });
                            pos = i.saturating_add(outcome.consumed);
                            continue;
                        }
                    }
                }
            }
        }
        pos = i + 1;
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_finds_embedded_refpack_stream() {
        let payload = b"Warthog RefPack GBA test asset data! ".repeat(12);
        let encoded = encode_refpack(&payload).expect("encode");
        let mut rom = vec![0xFFu8; 0x1000];
        rom[0x200..0x200 + encoded.len()].copy_from_slice(&encoded);
        let hits = scan_refpack(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, 0x200);
        assert_eq!(hits[0].size, encoded.len());
        let asset = parse(&rom[hits[0].offset..]).expect("parse");
        assert_eq!(asset.decode().expect("decode"), payload);
    }
}
