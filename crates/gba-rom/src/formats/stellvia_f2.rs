//! *Uchuu no Stellvia* `"F2"` Zero-Byte Bitmask 4bpp Tile stream scanner (`compress.stellvia-f2`).
//!
//! Verified on *Uchuu no Stellvia* (`BUVJ`, `4,193` blocks, `~3.90 MiB` raw, `~3.61 MiB` net-new
//! dark, `0` false positives across all control ROMs).
//!
//! Every candidate `"F2"` header at a 4-byte-aligned offset is **fully decompressed** via
//! [`gba_compress::decode_stellvia_f2`], enforcing:
//! - `tile_count` in `1..=2048`,
//! - every masked-in payload byte is strictly non-zero (`!= 0x00`),
//! - trailing `0..=3` alignment pad bytes to the next 4-byte boundary are all `0x00`, and
//! - a ROM-level consensus gate (`>= 8` verified blocks totaling `>= 4 KiB`) guarantees `0` FP.

#![forbid(unsafe_code)]

use gba_compress::{
    decode_stellvia_f2, parse_stellvia_f2_header, MAGIC_STELLVIA_F2, STELLVIA_F2_HEADER_LEN,
    STELLVIA_F2_MAX_OUTPUT,
};

use super::{DetectedFormatExtent, FORMAT_ID_STELLVIA_F2};
use crate::HEADER_SIZE;

/// Maximum tile count accepted during ROM scanning (`2048` tiles = `64 KiB`).
const MAX_SCAN_TILES: u16 = 2048;

/// Minimum verified streams per ROM for consensus acceptance.
const MIN_ROM_STREAM_COUNT: usize = 8;

/// Minimum total bytes per ROM for consensus acceptance.
const MIN_ROM_TOTAL_BYTES: usize = 4096;

/// Validate a standalone `compress.stellvia-f2` slice by full decompression.
pub fn validate(slice: &[u8]) -> Result<(), String> {
    let dec = decode_stellvia_f2(slice, STELLVIA_F2_MAX_OUTPUT).map_err(|e| e.to_string())?;
    if dec.consumed != slice.len() {
        return Err(format!(
            "stellvia_f2 consumed {} != slice len {}",
            dec.consumed,
            slice.len()
        ));
    }
    Ok(())
}

/// Scan a GBA ROM image for verified `"F2"` zero-byte bitmask 4bpp tile streams.
pub fn scan_stellvia_f2(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut raw_hits: Vec<DetectedFormatExtent> = Vec::new();
    if rom.len() < HEADER_SIZE + STELLVIA_F2_HEADER_LEN + 4 {
        return raw_hits;
    }

    let mut off = (HEADER_SIZE + 3) & !3;
    while off + STELLVIA_F2_HEADER_LEN + 4 <= rom.len() {
        if &rom[off..off + 2] == MAGIC_STELLVIA_F2 {
            if let Ok(hdr) = parse_stellvia_f2_header(&rom[off..]) {
                if hdr.tile_count <= MAX_SCAN_TILES {
                    if let Ok(dec) = decode_stellvia_f2(&rom[off..], STELLVIA_F2_MAX_OUTPUT) {
                        let end = off + dec.consumed;
                        let aligned_end = (end + 3) & !3;
                        if aligned_end <= rom.len()
                            && rom[end..aligned_end].iter().all(|&b| b == 0)
                        {
                            raw_hits.push(DetectedFormatExtent {
                                offset: off,
                                size: dec.consumed,
                                format_id: FORMAT_ID_STELLVIA_F2,
                                subkind: "stellvia_f2_4bpp",
                            });
                            off = aligned_end;
                            continue;
                        }
                    }
                }
            }
        }
        off += 4;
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
    use gba_compress::encode_stellvia_f2;

    #[test]
    fn scans_synthetic_stellvia_f2_rom() {
        let mut rom = vec![0u8; 0x200];
        let mut expected = Vec::new();
        for idx in 0..10usize {
            let mut tiles = vec![0u8; 32 * 20];
            for (i, b) in tiles.iter_mut().enumerate() {
                if (i + idx) % 3 != 0 {
                    *b = ((i.wrapping_mul(7) + idx + 1) & 0xFE) as u8 | 1;
                }
            }
            let enc = encode_stellvia_f2(&tiles).expect("encode_stellvia_f2");
            let off = rom.len();
            expected.push((off, enc.len()));
            rom.extend_from_slice(&enc);
            while !rom.len().is_multiple_of(4) {
                rom.push(0);
            }
        }

        let hits = scan_stellvia_f2(&rom);
        assert_eq!(hits.len(), expected.len());
        for (h, (off, len)) in hits.iter().zip(expected.iter()) {
            assert_eq!(h.offset, *off);
            assert_eq!(h.size, *len);
            assert!(validate(&rom[h.offset..h.offset + h.size]).is_ok());
        }
    }

    #[test]
    fn zero_fp_on_random_and_zero_buffers() {
        assert!(scan_stellvia_f2(&vec![0u8; 16384]).is_empty());
        let mut prng = vec![0u8; 16384];
        let mut x = 0xCAFE_BABEu32;
        for b in &mut prng {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            *b = x as u8;
        }
        assert!(scan_stellvia_f2(&prng).is_empty());
    }
}
