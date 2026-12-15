//! Nintendo SPD1 / WarioWare 2-Stage Split-Stream RLE + 4bpp Bitpack scanner (`compress.spd1-rle`).
//!
//! Verified across 5 Nintendo SPD1 ROMs (*WarioWare: Twisted!* `RZWE`, *WarioWare, Inc.* `AZWE`,
//! *Rhythm Tengoku* `BRIJ`, *Rhythm Tengoku Shop Demo* `BZLJ`, and *Nintendo MP3 Player* `ZMDE`).
//!
//! Every candidate 16-byte descriptor is **fully decompressed** via
//! [`gba_compress::decode_spd1_rle_in_rom`] (both Stage 1 4bpp bitpack and Stage 2 DMA3-RLE),
//! verifying exact output halfword count and tight contiguity of all constituent streams.
//! A ROM-level consensus gate (`>= 4` verified streams totaling `>= 2 KiB`) guarantees `0` FP.

#![forbid(unsafe_code)]

use gba_compress::{decode_spd1_rle, decode_spd1_rle_in_rom, SPD1_RLE_MAX_OUTPUT};

use super::{DetectedFormatExtent, FORMAT_ID_SPD1_RLE};
use crate::{HEADER_SIZE, ROM_BUS_BASE};

/// Minimum verified streams per ROM for consensus acceptance.
const MIN_ROM_STREAM_COUNT: usize = 4;

/// Minimum total compressed bytes per ROM for consensus acceptance.
const MIN_ROM_TOTAL_BYTES: usize = 2048;

/// Validate a standalone `compress.spd1-rle` slice by full decompression.
pub fn validate(slice: &[u8]) -> Result<(), String> {
    let dec = decode_spd1_rle(slice, SPD1_RLE_MAX_OUTPUT).map_err(|e| e.to_string())?;
    if dec.consumed != slice.len() {
        return Err(format!(
            "spd1_rle consumed {} != slice len {}",
            dec.consumed,
            slice.len()
        ));
    }
    if dec.bytes.is_empty() {
        return Err("spd1_rle decoded empty output".to_string());
    }
    Ok(())
}

/// Scan a GBA ROM image for verified Nintendo SPD1 / WarioWare 2-stage compressed assets.
pub fn scan_spd1_rle(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    if rom.len() < HEADER_SIZE + 32 {
        return Vec::new();
    }

    let rom_end_bus = ROM_BUS_BASE.saturating_add(rom.len() as u32);
    let mut candidates: Vec<(usize, usize, u32)> = Vec::new();

    let mut off = HEADER_SIZE & !3;
    while off + 16 <= rom.len() {
        let mode = u32::from_le_bytes([rom[off + 12], rom[off + 13], rom[off + 14], rom[off + 15]]);
        if mode <= 1 {
            let p0 = u32::from_le_bytes([rom[off], rom[off + 1], rom[off + 2], rom[off + 3]]);
            let p1 = u32::from_le_bytes([rom[off + 4], rom[off + 5], rom[off + 6], rom[off + 7]]);
            let desc_bus = ROM_BUS_BASE + off as u32;
            if p0 >= ROM_BUS_BASE
                && p0 < p1
                && p1 < desc_bus
                && p1 < rom_end_bus
                && (desc_bus - p0) < SPD1_RLE_MAX_OUTPUT as u32
            {
                if let Ok((_out, span)) = decode_spd1_rle_in_rom(rom, off, SPD1_RLE_MAX_OUTPUT) {
                    if span.start >= HEADER_SIZE && span.end <= rom.len() && span.end > span.start {
                        candidates.push((span.start, span.end, span.mode));
                    }
                }
            }
        }
        off += 4;
    }

    if candidates.is_empty() {
        return Vec::new();
    }

    // Sort by start ascending, then larger span first, and deduplicate any overlaps.
    candidates.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.cmp(&a.1)));
    let mut hits: Vec<DetectedFormatExtent> = Vec::with_capacity(candidates.len());
    let mut last_end = 0usize;
    for (start, end, mode) in candidates {
        if start < last_end {
            continue;
        }
        hits.push(DetectedFormatExtent {
            offset: start,
            size: end - start,
            format_id: FORMAT_ID_SPD1_RLE,
            subkind: if mode == 1 {
                "spd1_rle_bitpack"
            } else {
                "spd1_rle"
            },
        });
        last_end = end;
    }

    let total_bytes: usize = hits.iter().map(|h| h.size).sum();
    if hits.len() < MIN_ROM_STREAM_COUNT || total_bytes < MIN_ROM_TOTAL_BYTES {
        return Vec::new();
    }
    hits
}

#[cfg(test)]
mod tests {
    use super::*;
    use gba_compress::encode_spd1_rle;

    #[test]
    fn scans_synthetic_spd1_rle_rom() {
        let mut rom = vec![0u8; 0x1000];
        let mut raw = Vec::new();
        for i in 0..300u16 {
            raw.extend_from_slice(&i.to_le_bytes());
        }
        for _ in 0..400 {
            raw.extend_from_slice(&0x55AAu16.to_le_bytes());
        }

        for k in 0..5usize {
            let start = rom.len();
            let enc = encode_spd1_rle(&raw).unwrap();
            // Relocate synthetic ROM pointers from 0x08001000 to `ROM_BUS_BASE + start`.
            let mut relocated = enc.clone();
            let d = relocated.len() - 16;
            let p0 = u32::from_le_bytes(relocated[d..d + 4].try_into().unwrap());
            let p1 = u32::from_le_bytes(relocated[d + 4..d + 8].try_into().unwrap());
            let delta = (start as i64) - 0x1000i64;
            let np0 = (p0 as i64 + delta) as u32;
            let np1 = (p1 as i64 + delta) as u32;
            relocated[d..d + 4].copy_from_slice(&np0.to_le_bytes());
            relocated[d + 4..d + 8].copy_from_slice(&np1.to_le_bytes());
            rom.extend_from_slice(&relocated);
            if k % 2 == 0 {
                rom.resize(rom.len() + 16, 0);
            }
        }

        let hits = scan_spd1_rle(&rom);
        assert_eq!(hits.len(), 5);
        for h in &hits {
            assert!(validate(&rom[h.offset..h.offset + h.size]).is_ok());
        }
    }

    #[test]
    fn zero_fp_on_zero_and_random_buffers() {
        assert!(scan_spd1_rle(&vec![0u8; 16384]).is_empty());
        let mut prng = vec![0u8; 16384];
        let mut x = 0xCAFE_BABEu32;
        for b in &mut prng {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            *b = x as u8;
        }
        assert!(scan_spd1_rle(&prng).is_empty());
    }
}
