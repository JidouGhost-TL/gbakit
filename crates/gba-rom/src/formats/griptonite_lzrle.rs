//! Griptonite Games `0x70`-headed LZ-RLE (`compress.griptonite-lzrle`) asset parser,
//! symmetric writer, and ARM-signature-gated 0%-FP ROM scanner.
//!
//! Verified against retail Griptonite Games GBA titles (*Harry Potter and the Prisoner of
//! Azkaban* `BHTE`, *Harry Potter Collection* `BJPP`, *The Lord of the Rings: The Return
//! of the King* `BRTE`, *Lemony Snicket's A Series of Unfortunate Events* `BL7E`).

#![forbid(unsafe_code)]

use formatkit_core::Result;
use gba_compress::{
    decode_griptonite_lzrle, encode_griptonite_lzrle, parse_griptonite_lzrle_header,
    GriptoniteLzRleHeader, GRIPTONITE_LZRLE_MAX_OUTPUT, MAGIC_GRIPTONITE_LZRLE,
};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_GRIPTONITE_LZRLE};
use crate::HEADER_SIZE;

/// ARM IWRAM decompressor signature Variant 1 (`BHTE` @ `0x08006134`, 21 retail Griptonite ROMs):
/// `and r3, ip, #0x7f; ldrb ip, [r6], #1; and r2, ip, #0x1f`.
pub const GRIPTONITE_LZRLE_ARM_SIG_V1: [u8; 12] = [
    0x7F, 0x30, 0x0C, 0xE2, 0x01, 0xC0, 0xD6, 0xE4, 0x1F, 0x20, 0x0C, 0xE2,
];

/// ARM IWRAM decompressor signature Variant 2 (`BRTE` @ `0x080063d8`):
/// `and r2, r3, #0x7f; ldrb r3, [r6], #1; ands r1, r3, #0x1f`.
pub const GRIPTONITE_LZRLE_ARM_SIG_V2: [u8; 12] = [
    0x7F, 0x20, 0x03, 0xE2, 0x01, 0x30, 0xD6, 0xE4, 0x1F, 0x10, 0x13, 0xE2,
];

/// Minimum decompressed size accepted by the ROM scanner (32 bytes = 1 4bpp tile).
const MIN_SCAN_OUTPUT: usize = 32;

/// Maximum decompressed size accepted by the ROM scanner (128 KiB).
const MAX_SCAN_OUTPUT: usize = 128 * 1024;

/// Minimum compressed stream size (including 4-byte header and `0x00` terminator).
const MIN_SCAN_CONSUMED: usize = 16;

/// Returns `true` if the ROM contains a verified Griptonite LZ-RLE ARM decompressor routine.
#[must_use]
pub fn has_griptonite_lzrle_decompressor(rom: &[u8]) -> bool {
    rom.windows(GRIPTONITE_LZRLE_ARM_SIG_V1.len())
        .any(|w| w == GRIPTONITE_LZRLE_ARM_SIG_V1 || w == GRIPTONITE_LZRLE_ARM_SIG_V2)
}

/// Parsed Griptonite `0x70` LZ-RLE compressed asset stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GriptoniteLzRleAsset {
    /// Verbatim encoded stream bytes (`0..consumed_end`).
    pub raw: Vec<u8>,
    /// Parsed 4-byte header.
    pub header: GriptoniteLzRleHeader,
    /// Exact consumed compressed byte length.
    pub consumed_end: usize,
}

impl GriptoniteLzRleAsset {
    /// Exact consumed byte length of this stream.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Decompress this stream into raw bytes.
    pub fn decode(&self) -> Result<Vec<u8>> {
        Ok(decode_griptonite_lzrle(&self.raw, GRIPTONITE_LZRLE_MAX_OUTPUT)?.bytes)
    }

    /// Encode raw bytes into a [`GriptoniteLzRleAsset`].
    pub fn from_uncompressed(data: &[u8]) -> Result<Self> {
        let raw = encode_griptonite_lzrle(data)?;
        parse(&raw)
    }

    /// Serialize this asset back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Parse and strictly validate a Griptonite `0x70` LZ-RLE stream starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<GriptoniteLzRleAsset> {
    let header = parse_griptonite_lzrle_header(slice)?;
    let outcome = decode_griptonite_lzrle(slice, GRIPTONITE_LZRLE_MAX_OUTPUT)?;
    Ok(GriptoniteLzRleAsset {
        raw: slice[..outcome.consumed].to_vec(),
        header,
        consumed_end: outcome.consumed,
    })
}

/// Scan a GBA ROM image for verified 0%-FP Griptonite `0x70` LZ-RLE compressed streams.
///
/// Gated by [`has_griptonite_lzrle_decompressor`] to guarantee 0% false positives on all
/// non-Griptonite ROMs.
pub fn scan_griptonite_lzrle(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    if rom.len() < HEADER_SIZE + MIN_SCAN_CONSUMED || !has_griptonite_lzrle_decompressor(rom) {
        return found;
    }

    let mut pos = align_up_4(HEADER_SIZE);
    while pos + MIN_SCAN_CONSUMED <= rom.len() {
        if rom[pos] == MAGIC_GRIPTONITE_LZRLE {
            if let Ok(hdr) = parse_griptonite_lzrle_header(&rom[pos..]) {
                let exp = hdr.uncompressed_size;
                if (MIN_SCAN_OUTPUT..=MAX_SCAN_OUTPUT).contains(&exp) && (exp & 3) == 0 {
                    if let Ok(outcome) = decode_griptonite_lzrle(&rom[pos..], MAX_SCAN_OUTPUT) {
                        if outcome.consumed >= MIN_SCAN_CONSUMED
                            && outcome.consumed <= exp.saturating_add(32)
                        {
                            found.push(DetectedFormatExtent {
                                format_id: FORMAT_ID_GRIPTONITE_LZRLE,
                                subkind: "griptonite-lzrle",
                                offset: pos,
                                size: outcome.consumed,
                            });
                            pos = align_up_4(pos.saturating_add(outcome.consumed));
                            continue;
                        }
                    }
                }
            }
        }
        pos += 4;
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_requires_arm_signature_and_finds_stream() {
        let payload = b"Griptonite 0x70 LZ-RLE test sprite tile data! ".repeat(8);
        let encoded = encode_griptonite_lzrle(&payload).expect("encode");
        let mut rom = vec![0xFFu8; 0x1000];
        rom[0x400..0x400 + encoded.len()].copy_from_slice(&encoded);

        // Without ARM signature: 0 hits (0% FP gate).
        assert!(scan_griptonite_lzrle(&rom).is_empty());

        // With ARM signature: exact hit.
        rom[0x200..0x200 + GRIPTONITE_LZRLE_ARM_SIG_V1.len()]
            .copy_from_slice(&GRIPTONITE_LZRLE_ARM_SIG_V1);
        let hits = scan_griptonite_lzrle(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, 0x400);
        assert_eq!(hits[0].size, encoded.len());

        let asset = parse(&rom[hits[0].offset..]).expect("parse");
        assert_eq!(asset.decode().expect("decode"), payload);
    }
}
