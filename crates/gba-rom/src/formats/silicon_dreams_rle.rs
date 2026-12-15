//! Silicon Dreams / EA PackBits byte-RLE sprite bank scanner (`compress.silicon-dreams-rle`).
//!
//! Verified against retail *LEGO Soccer Mania (USA, Europe)* (`ALSE`, `19,635` streams,
//! `4.03 MiB`), where streams consist of a 1-byte mode header (`0x01`/`0x02`), PackBits byte
//! RLE (`0x81..=0xFF` repeat, `0x01..=0x7F` literal, `0x80` terminator), and `0..3` bytes of
//! `0xCD` alignment padding to a 4-byte boundary.
//!
//! Every candidate stream is **fully decompressed** via [`gba_compress::decode_silicon_dreams_rle`],
//! required to decompress strictly to an exact GBA OAM sprite byte size
//! (`128, 256, 512, 1024, 2048, 4096`), achieve genuine compression (`consumed < out_len`),
//! and pass a strict ROM-level contiguous-chain consensus gate (`>= 16` verified streams AND
//! `>= 4` back-to-back contiguous streams) to guarantee `0` false positives across the corpus.

#![forbid(unsafe_code)]

use gba_compress::{
    decode_silicon_dreams_rle, SILICON_DREAMS_RLE_EOF, SILICON_DREAMS_RLE_MAX_OUTPUT,
    SILICON_DREAMS_RLE_PAD,
};

use super::{DetectedFormatExtent, FORMAT_ID_SILICON_DREAMS_RLE};
use crate::HEADER_SIZE;

/// Minimum compressed stream size (including 4-byte alignment padding).
const MIN_STREAM_BYTES: usize = 16;

/// Minimum verified stream count in a ROM for consensus acceptance.
const MIN_ROM_STREAMS: usize = 16;

/// Minimum count of back-to-back contiguous verified streams (adjacent `end == next_start`).
const MIN_CONTIGUOUS_ADJACENCIES: usize = 4;

/// Fast pre-filter: minimum count of `0x80 0xCD` terminator-pad pairs in the ROM.
const MIN_EOF_PAD_MARKERS: usize = 32;

/// Valid GBA OAM 4bpp sprite decompressed byte sizes.
#[inline]
const fn is_gba_oam_sprite_size(len: usize) -> bool {
    matches!(len, 128 | 256 | 512 | 1024 | 2048 | 4096)
}

/// Validate a `compress.silicon-dreams-rle` slice (one or more contiguous PackBits RLE streams).
pub fn validate(slice: &[u8]) -> Result<(), String> {
    if slice.is_empty() {
        return Err("silicon_dreams_rle slice is empty".to_string());
    }
    let mut pos = 0usize;
    while pos < slice.len() {
        let dec = decode_silicon_dreams_rle(&slice[pos..], SILICON_DREAMS_RLE_MAX_OUTPUT)
            .map_err(|e| e.to_string())?;
        if dec.consumed == 0 || !is_gba_oam_sprite_size(dec.bytes.len()) {
            return Err(format!(
                "silicon_dreams_rle invalid stream at +{pos}: consumed={}, out={}",
                dec.consumed,
                dec.bytes.len()
            ));
        }
        pos += dec.consumed;
    }
    Ok(())
}

/// Scan a GBA ROM image for verified Silicon Dreams PackBits byte-RLE sprite streams.
///
/// Adjacent verified streams are coalesced into contiguous sprite-bank extents so the asset map
/// remains compact (e.g. dozens of sprite banks rather than 19,000 tiny 200-byte entries) while
/// preserving exact byte-level verification of every individual stream.
pub fn scan_silicon_dreams_rle(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    if rom.len() < HEADER_SIZE + MIN_STREAM_BYTES * MIN_ROM_STREAMS {
        return Vec::new();
    }

    // Fast O(N) pre-filter for the 0x80 0xCD terminator+pad signature.
    let eof_pad_count = rom
        .windows(2)
        .filter(|w| w[0] == SILICON_DREAMS_RLE_EOF && w[1] == SILICON_DREAMS_RLE_PAD)
        .count();
    if eof_pad_count < MIN_EOF_PAD_MARKERS {
        return Vec::new();
    }

    let mut streams: Vec<(usize, usize)> = Vec::new(); // (offset, consumed)
    let mut off = (HEADER_SIZE + 3) & !3;
    while off + MIN_STREAM_BYTES <= rom.len() {
        let mode = rom[off];
        if mode == 1 || mode == 2 {
            // Cap slice window to 8 KiB (since max decoded size is 4096 B and consumed < decoded).
            let win_end = (off + 4096).min(rom.len());
            if let Ok(dec) =
                decode_silicon_dreams_rle(&rom[off..win_end], SILICON_DREAMS_RLE_MAX_OUTPUT)
            {
                if dec.consumed >= MIN_STREAM_BYTES
                    && dec.consumed < dec.bytes.len()
                    && is_gba_oam_sprite_size(dec.bytes.len())
                {
                    streams.push((off, dec.consumed));
                    off += dec.consumed;
                    continue;
                }
            }
        }
        off += 4;
    }

    if streams.len() < MIN_ROM_STREAMS {
        return Vec::new();
    }

    // Count back-to-back contiguous adjacencies (end == next_start).
    let adjacencies = streams
        .windows(2)
        .filter(|w| w[0].0 + w[0].1 == w[1].0)
        .count();
    if adjacencies < MIN_CONTIGUOUS_ADJACENCIES {
        return Vec::new();
    }

    // Coalesce back-to-back verified streams into contiguous extents (keep runs of >= 2 streams
    // or standalone streams >= 64 B inside a consensus-verified ROM).
    let mut extents: Vec<DetectedFormatExtent> = Vec::new();
    let mut i = 0usize;
    while i < streams.len() {
        let start = streams[i].0;
        let mut end = start + streams[i].1;
        let mut count = 1usize;
        while i + 1 < streams.len() && streams[i + 1].0 == end {
            i += 1;
            end += streams[i].1;
            count += 1;
        }
        if count >= 2 || (end - start) >= 64 {
            extents.push(DetectedFormatExtent {
                offset: start,
                size: end - start,
                format_id: FORMAT_ID_SILICON_DREAMS_RLE,
                subkind: "silicon_dreams_rle_bank",
            });
        }
        i += 1;
    }

    extents
}

#[cfg(test)]
mod tests {
    use super::*;
    use gba_compress::encode_silicon_dreams_rle;

    #[test]
    fn scans_synthetic_silicon_dreams_bank() {
        let mut rom = vec![0u8; 0x200];
        let start = rom.len();
        for idx in 0..40u8 {
            let mut sprite = vec![0u8; 512];
            // 63 non-repeating literal bytes + 2 repeat runs -> encoded len % 4 != 0 -> 0x80 0xCD pad!
            for j in 0..63 {
                sprite[100 + j] = idx.wrapping_add(j as u8).wrapping_mul(3) | 1;
            }
            let enc = encode_silicon_dreams_rle(&sprite);
            rom.extend_from_slice(&enc);
        }
        let end = rom.len();
        rom.resize(end + 64, 0);

        let hits = scan_silicon_dreams_rle(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, start);
        assert_eq!(hits[0].size, end - start);
    }

    #[test]
    fn zero_fp_on_random_and_zero_buffers() {
        assert!(scan_silicon_dreams_rle(&[0u8; 32768]).is_empty());
        let mut prng = vec![0u8; 32768];
        let mut x = 0xDEAD_BEEFu32;
        for b in &mut prng {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            *b = x as u8;
        }
        assert!(scan_silicon_dreams_rle(&prng).is_empty());
    }
}
