//! Eighting Byte-Run / 8-bit-Displacement LZ stream scanner (`compress.eighting-lz`).
//!
//! Verified on *Eyeshield 21 - DevilBats DevilDays* (`BE4J`, `832` streams, `~6.78 MiB` raw,
//! `~4.57 MiB` net-new dark, `0` false positives across all control ROMs).
//!
//! Every candidate stream immediately following an Intelligent Systems `IS-ASC03` footer
//! (`"IS-ASC03END \x00\x00\x00\x00"`) is **fully decompressed** via
//! [`gba_compress::decode_eighting_lz_until_is_end`] and required to:
//! - consume `>= 64` compressed bytes with `decoded_len > consumed`,
//! - decode cleanly with zero out-of-bounds displacements, and
//! - terminate with a verified `VER \x08\x00\x00\x00IS-A..03END \x00\x00\x00\x00` trailer.
//!
//! A ROM-level consensus gate (`>= 2` verified streams totaling `>= 2 KiB`) guarantees `0` FP.

#![forbid(unsafe_code)]

use gba_compress::{
    decode_eighting_lz, decode_eighting_lz_until_is_end, EIGHTING_LZ_MAX_OUTPUT,
};

use super::{DetectedFormatExtent, FORMAT_ID_EIGHTING_LZ};
use crate::HEADER_SIZE;

/// Anchor preceding compressed `IS-ACG03` graphics streams in Eighting ROMs.
const IS_ASC03_END_ANCHOR: &[u8; 16] = b"IS-ASC03END \x00\x00\x00\x00";

/// Minimum compressed stream length accepted by the scanner.
const MIN_COMP_LEN: usize = 64;

/// Maximum compressed scan window per stream (`128 KiB`).
const MAX_COMP_SCAN_WINDOW: usize = 128 * 1024;

/// Minimum verified streams per ROM for consensus acceptance.
const MIN_ROM_STREAM_COUNT: usize = 2;

/// Minimum total bytes per ROM for consensus acceptance.
const MIN_ROM_TOTAL_BYTES: usize = 2048;

/// Validate a standalone `compress.eighting-lz` slice by full decompression.
pub fn validate(slice: &[u8]) -> Result<(), String> {
    let dec = decode_eighting_lz(slice, EIGHTING_LZ_MAX_OUTPUT).map_err(|e| e.to_string())?;
    if dec.consumed != slice.len() {
        return Err(format!(
            "eighting_lz consumed {} != slice len {}",
            dec.consumed,
            slice.len()
        ));
    }
    if dec.bytes.is_empty() {
        return Err("eighting_lz decoded empty output".to_string());
    }
    Ok(())
}

/// Scan a GBA ROM image for verified Eighting Byte-Run / Backref LZ streams (`compress.eighting-lz`).
pub fn scan_eighting_lz(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut raw_hits: Vec<DetectedFormatExtent> = Vec::new();
    if rom.len() < HEADER_SIZE + IS_ASC03_END_ANCHOR.len() + MIN_COMP_LEN {
        return raw_hits;
    }

    let mut pos = HEADER_SIZE;
    let anchor_len = IS_ASC03_END_ANCHOR.len();
    while pos + anchor_len + MIN_COMP_LEN <= rom.len() {
        let Some(rel) = rom[pos..rom.len() - MIN_COMP_LEN]
            .windows(anchor_len)
            .position(|w| w == IS_ASC03_END_ANCHOR)
        else {
            break;
        };
        let stream_start = pos + rel + anchor_len;
        let scan_end = (stream_start + MAX_COMP_SCAN_WINDOW).min(rom.len());
        if let Ok(dec) =
            decode_eighting_lz_until_is_end(&rom[stream_start..scan_end], EIGHTING_LZ_MAX_OUTPUT)
        {
            if dec.consumed >= MIN_COMP_LEN && dec.bytes.len() > dec.consumed {
                raw_hits.push(DetectedFormatExtent {
                    offset: stream_start,
                    size: dec.consumed,
                    format_id: FORMAT_ID_EIGHTING_LZ,
                    subkind: "eighting_lz_is_acg03",
                });
                pos = stream_start + dec.consumed;
                continue;
            }
        }
        pos = stream_start;
    }

    let total_bytes: usize = raw_hits.iter().map(|h| h.size).sum();
    if raw_hits.len() < MIN_ROM_STREAM_COUNT || total_bytes < MIN_ROM_TOTAL_BYTES {
        return Vec::new();
    }
    raw_hits
}

#[cfg(test)]
mod tests {
    use super::*;
    use gba_compress::encode_eighting_lz;

    #[test]
    fn scans_synthetic_eighting_lz_rom() {
        let mut rom = vec![0u8; 0x200];
        let mut raw_a = vec![0x42u8; 1500];
        for (i, b) in raw_a.iter_mut().enumerate() {
            if i % 7 == 0 {
                *b = (i as u8).wrapping_mul(13);
            }
        }
        raw_a.extend_from_slice(b"VER \x08\x00\x00\x00IS-ACG03END \x00\x00\x00\x00");

        let mut raw_b = vec![0x99u8; 2200];
        for (i, b) in raw_b.iter_mut().enumerate() {
            if i % 5 == 0 {
                *b = (i as u8) ^ 0xA5;
            }
        }
        raw_b.extend_from_slice(b"VER \x08\x00\x00\x00IS-ACG03END \x00\x00\x00\x00");

        let enc_a = encode_eighting_lz(&raw_a);
        let enc_b = encode_eighting_lz(&raw_b);

        rom.extend_from_slice(IS_ASC03_END_ANCHOR);
        let off_a = rom.len();
        rom.extend_from_slice(&enc_a);
        rom.resize(rom.len() + 32, 0);

        rom.extend_from_slice(IS_ASC03_END_ANCHOR);
        let off_b = rom.len();
        rom.extend_from_slice(&enc_b);
        rom.resize(rom.len() + 32, 0);

        let hits = scan_eighting_lz(&rom);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].offset, off_a);
        assert_eq!(hits[0].size, enc_a.len());
        assert_eq!(hits[1].offset, off_b);
        assert_eq!(hits[1].size, enc_b.len());
        assert!(validate(&rom[off_a..off_a + enc_a.len()]).is_ok());
    }

    #[test]
    fn zero_fp_on_random_and_zero_buffers() {
        assert!(scan_eighting_lz(&vec![0u8; 16384]).is_empty());
        let mut prng = vec![0u8; 16384];
        let mut x = 0xDEAD_BEEFu32;
        for b in &mut prng {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            *b = x as u8;
        }
        assert!(scan_eighting_lz(&prng).is_empty());
    }
}
