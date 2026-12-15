//! Visual Impact `0x12345678`-prefixed headerless RNC Method 2 ROM scanner & validator
//! (`compress.visual-impact-rnc2`).
//!
//! ## Ghidra Verification
//! Clean-room reverse-engineered from *Harry Potter and the Order of the Phoenix*
//! (`BJXE-r0-34391a3e3c7e2956`):
//! - `FUN_0800d314(0x080001c4)` copies the 1,076-byte ARM VRAM-safe headerless RNC2
//!   decompressor (`FUN_080001c4`) into IWRAM up to the `0x12345678` sentinel.
//! - `FUN_0801f6e8` invokes it via `*0x03001fcc` on each `tiles_ptr` in the `(tiles, map, pal)`
//!   table at `0x08066d78`, where every compressed tileset is immediately preceded by the
//!   4-byte little-endian prefix `0x12345678` (`78 56 34 12`).
//! - Recovers `140` verified streams (`1.623 MiB` compressed / `2.516 MiB` uncompressed) in
//!   `BJXE`, with `0` false positives across all `1,705` other corpus ROMs.

#![forbid(unsafe_code)]

use gba_compress::{
    decode_visual_impact_rnc2, MAGIC_VISUAL_IMPACT_RNC2, VISUAL_IMPACT_RNC2_HEADER_LEN,
    VISUAL_IMPACT_RNC2_MAX_OUTPUT,
};

use super::{DetectedFormatExtent, FORMAT_ID_VISUAL_IMPACT_RNC2};
use crate::HEADER_SIZE;

/// Minimum compressed stream size (including 4-byte `0x12345678` prefix).
const MIN_STREAM_BYTES: usize = 20;

/// Minimum uncompressed output length accepted by the ROM scanner.
const MIN_DECODED_BYTES: usize = 64;

/// Minimum verified streams per ROM for consensus acceptance.
const MIN_ROM_STREAMS: usize = 3;

/// Minimum total compressed bytes per ROM for consensus acceptance.
const MIN_ROM_TOTAL_BYTES: usize = 4096;

/// Validate a standalone `compress.visual-impact-rnc2` slice by full decompression.
pub fn validate(slice: &[u8]) -> Result<(), String> {
    if slice.len() < MIN_STREAM_BYTES {
        return Err(format!(
            "visual_impact_rnc2 slice too short: {} < {}",
            slice.len(),
            MIN_STREAM_BYTES
        ));
    }
    let dec = decode_visual_impact_rnc2(slice, VISUAL_IMPACT_RNC2_MAX_OUTPUT)
        .map_err(|e| e.to_string())?;
    if dec.consumed != slice.len() {
        return Err(format!(
            "visual_impact_rnc2 consumed {} != slice len {}",
            dec.consumed,
            slice.len()
        ));
    }
    if dec.bytes.len() < MIN_DECODED_BYTES {
        return Err(format!(
            "visual_impact_rnc2 decoded {} < min {}",
            dec.bytes.len(),
            MIN_DECODED_BYTES
        ));
    }
    Ok(())
}

/// Scan a GBA ROM for `0x12345678`-prefixed Visual Impact headerless RNC2 streams.
#[must_use]
pub fn scan_visual_impact_rnc2(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    if rom.len() < HEADER_SIZE + MIN_STREAM_BYTES {
        return Vec::new();
    }

    let mut verified: Vec<DetectedFormatExtent> = Vec::new();
    let mut off = HEADER_SIZE;
    let limit = rom.len().saturating_sub(VISUAL_IMPACT_RNC2_HEADER_LEN + 1);

    while off <= limit {
        if rom[off..off + 4] == MAGIC_VISUAL_IMPACT_RNC2 {
            if let Ok(dec) = decode_visual_impact_rnc2(&rom[off..], VISUAL_IMPACT_RNC2_MAX_OUTPUT) {
                if dec.consumed >= MIN_STREAM_BYTES
                    && dec.bytes.len() >= MIN_DECODED_BYTES
                    && dec.bytes.len() >= dec.consumed
                    && off + dec.consumed <= rom.len()
                {
                    let consumed = dec.consumed;
                    verified.push(DetectedFormatExtent {
                        offset: off,
                        size: consumed,
                        format_id: FORMAT_ID_VISUAL_IMPACT_RNC2,
                        subkind: "vi_rnc2_stream",
                    });
                    // Advance past the verified stream to the next 4-byte boundary.
                    off = (off + consumed + 3) & !3;
                    continue;
                }
            }
        }
        off += 4;
    }

    let total_bytes: usize = verified.iter().map(|e| e.size).sum();
    if verified.len() < MIN_ROM_STREAMS || total_bytes < MIN_ROM_TOTAL_BYTES {
        return Vec::new();
    }

    verified
}

#[cfg(test)]
mod tests {
    use super::*;
    use gba_compress::encode_visual_impact_rnc2;

    #[test]
    fn scans_and_validates_synthetic_rom() {
        let mut rom = vec![0u8; 0x10000];
        let mut cursor = 0x400usize;
        for i in 0..4u8 {
            let mut payload = vec![0u8; 8192];
            let mut lfsr = 0x1234_5678u32 ^ u32::from(i).wrapping_mul(0x9E37_79B9);
            for (j, b) in payload.iter_mut().enumerate() {
                if j % 8 == 0 {
                    lfsr = lfsr.wrapping_mul(1664525).wrapping_add(1013904223);
                    *b = (lfsr >> 24) as u8;
                } else {
                    *b = ((j / 4) as u8).wrapping_add(i);
                }
            }
            let enc = encode_visual_impact_rnc2(&payload).expect("encode");
            rom[cursor..cursor + enc.len()].copy_from_slice(&enc);
            validate(&rom[cursor..cursor + enc.len()]).expect("validate");
            cursor = (cursor + enc.len() + 3) & !3;
        }

        let found = scan_visual_impact_rnc2(&rom);
        assert_eq!(found.len(), 4);
        for ext in &found {
            assert_eq!(ext.format_id, FORMAT_ID_VISUAL_IMPACT_RNC2);
            validate(&rom[ext.offset..ext.offset + ext.size]).expect("validate found");
        }
    }
}
