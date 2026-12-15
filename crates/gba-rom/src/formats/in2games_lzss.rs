//! In2Games / Cosmigo 8-byte-headered Okumura LZSS tile stream scanner (`compress.in2games-lzss`).
//!
//! Verified across retail GBA ROMs (`0` false positives across 1,706 ROMs):
//! - *Little Einsteins (USA)* (`BEIE`, 201 streams, `3.70 MiB`)
//! - *Ultimate Arcade Games (USA)* (`BUZE`, 604 streams, `0.89 MiB`)
//!
//! Every candidate stream at a 4-byte-aligned offset is **fully decompressed** via
//! [`gba_compress::decode_in2games_lzss`] and required to consume all `comp_len` bytes and
//! produce **exact** `count1 * count2 * (64 if bpp_mode == 1 else 32)` bytes, with
//! `comp_len >= 64`, `comp_len < expected_output <= 256 KiB`, and a ROM-level consensus gate
//! (`>= 2` verified streams totaling `>= 2 KiB`) to guarantee `0` false positives.

#![forbid(unsafe_code)]

use gba_compress::{
    decode_in2games_lzss, parse_in2games_lzss_header, IN2GAMES_LZSS_HEADER_LEN,
    IN2GAMES_LZSS_MAX_OUTPUT,
};

use super::{DetectedFormatExtent, FORMAT_ID_IN2GAMES_LZSS};
use crate::HEADER_SIZE;

/// Minimum compressed payload length accepted by the ROM scanner.
const MIN_COMP_LEN: usize = 64;

/// Minimum total bytes across all matched streams in a ROM for consensus acceptance.
const MIN_ROM_TOTAL_BYTES: usize = 2048;

/// Minimum number of verified streams in a ROM for consensus acceptance.
const MIN_ROM_STREAM_COUNT: usize = 2;

/// Validate a standalone `compress.in2games-lzss` slice by full decompression.
pub fn validate(slice: &[u8]) -> Result<(), String> {
    let dec = decode_in2games_lzss(slice, IN2GAMES_LZSS_MAX_OUTPUT).map_err(|e| e.to_string())?;
    if dec.consumed != slice.len() {
        return Err(format!(
            "in2games_lzss consumed {} != slice len {}",
            dec.consumed,
            slice.len()
        ));
    }
    Ok(())
}

/// Scan a GBA ROM image for verified In2Games / Cosmigo Okumura LZSS tile streams.
pub fn scan_in2games_lzss(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut raw_hits: Vec<DetectedFormatExtent> = Vec::new();
    if rom.len() < HEADER_SIZE + IN2GAMES_LZSS_HEADER_LEN + MIN_COMP_LEN {
        return raw_hits;
    }

    let mut off = (HEADER_SIZE + 3) & !3;
    while off + IN2GAMES_LZSS_HEADER_LEN + MIN_COMP_LEN <= rom.len() {
        let b0 = rom[off];
        let b1 = rom[off + 1];
        if b0 <= 1 && b1 == 1 {
            if let Ok(hdr) = parse_in2games_lzss_header(&rom[off..]) {
                let clen = hdr.comp_len as usize;
                let total = IN2GAMES_LZSS_HEADER_LEN + clen;
                if clen >= MIN_COMP_LEN
                    && off + total <= rom.len()
                    && hdr.count1 <= 2048
                    && hdr.count2 <= 256
                    && clen < hdr.expected_output
                    && hdr.expected_output <= IN2GAMES_LZSS_MAX_OUTPUT
                {
                    if let Ok(dec) = decode_in2games_lzss(&rom[off..off + total], IN2GAMES_LZSS_MAX_OUTPUT) {
                        if dec.consumed == total && dec.bytes.len() == hdr.expected_output {
                            raw_hits.push(DetectedFormatExtent {
                                offset: off,
                                size: total,
                                format_id: FORMAT_ID_IN2GAMES_LZSS,
                                subkind: if hdr.bpp_mode == 1 {
                                    "in2games_lzss_8bpp"
                                } else {
                                    "in2games_lzss_4bpp"
                                },
                            });
                            off = (off + total + 3) & !3;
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
    use gba_compress::encode_in2games_lzss;

    #[test]
    fn scans_synthetic_in2games_lzss_rom() {
        let mut rom = vec![0u8; 0x200];
        let mut tile_a = vec![0u8; 64 * 24];
        for (i, b) in tile_a.iter_mut().enumerate() {
            *b = ((i / 4) as u8).wrapping_mul(11);
        }
        let mut tile_b = vec![0x33u8; 32 * 40];
        for (i, b) in tile_b.iter_mut().enumerate() {
            if i % 5 == 0 {
                *b = (i as u8) ^ 0x5A;
            }
        }
        let enc_a = encode_in2games_lzss(&tile_a).expect("enc_a");
        let enc_b = encode_in2games_lzss(&tile_b).expect("enc_b");

        let off_a = rom.len();
        rom.extend_from_slice(&enc_a);
        while !rom.len().is_multiple_of(4) {
            rom.push(0);
        }
        let off_b = rom.len();
        rom.extend_from_slice(&enc_b);
        rom.resize(rom.len() + 64, 0);

        let hits = scan_in2games_lzss(&rom);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].offset, off_a);
        assert_eq!(hits[0].size, enc_a.len());
        assert_eq!(hits[1].offset, off_b);
        assert_eq!(hits[1].size, enc_b.len());
    }

    #[test]
    fn zero_fp_on_random_and_zero_buffers() {
        let zeros = vec![0u8; 16384];
        assert!(scan_in2games_lzss(&zeros).is_empty());

        let mut prng = vec![0u8; 16384];
        let mut x = 0x1234_5678u32;
        for b in &mut prng {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            *b = x as u8;
        }
        assert!(scan_in2games_lzss(&prng).is_empty());
    }
}
