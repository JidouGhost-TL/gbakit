//! Mobius Entertainment standalone `u32 LE` + 9-bit sliding-window LZ stream scanner
//! (`compress.mobius-lz`).
//!
//! Verified on *Bionicle* (`BIOE`), *2-in-1 Lego Bionicle + Knights' Kingdom* (`BL5P`),
//! *Max Payne* (`BMEE`), and *Inspector Gadget: Advance Mission* (`AI8E`).
//!
//! ## Zero-FP Gating
//! Scanning is strictly gated on the exact 16-byte ARM decompressor prologue
//! [`super::mobius::MOBIUS_LZ_ARM_SIG`] so non-Mobius ROMs incur `0` false positives.
//! Every candidate stream at a 4-byte aligned offset must:
//! - Decode cleanly to its exact `u32 LE` declared uncompressed size (`64..=262_144`).
//! - Consume `>= 16` compressed bytes, strictly less than `decomp_size`, with `>= 4` matches.
//! - Have only `0x00` bytes in the `0..3` trailing alignment bytes up to the next 4-byte boundary.

#![forbid(unsafe_code)]

use gba_compress::{
    decode_mobius_lz_with_stats, parse_mobius_lz_header, MOBIUS_LZ_HEADER_LEN,
    MOBIUS_LZ_MAX_OUTPUT,
};

use super::mobius::MOBIUS_LZ_ARM_SIG;
use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_MOBIUS_LZ};
use crate::HEADER_SIZE;

/// Minimum declared uncompressed size during ROM auto-scanning.
const MIN_SCAN_UNCOMP: usize = 64;
/// Maximum declared uncompressed size during ROM auto-scanning (`256 KiB`).
const MAX_SCAN_UNCOMP: usize = 256 * 1024;
/// Minimum compressed payload length (excluding the 4-byte header) during ROM auto-scanning.
const MIN_SCAN_COMP_PAYLOAD: usize = 16;
/// Minimum number of back-reference matches required during ROM auto-scanning.
const MIN_SCAN_MATCHES: usize = 4;

/// Validate a standalone `compress.mobius-lz` slice by full decompression.
pub fn validate(slice: &[u8]) -> Result<(), String> {
    let (dec, stats) =
        decode_mobius_lz_with_stats(slice, MOBIUS_LZ_MAX_OUTPUT).map_err(|e| e.to_string())?;
    if dec.consumed != slice.len() {
        return Err(format!(
            "mobius_lz consumed {} != slice len {}",
            dec.consumed,
            slice.len()
        ));
    }
    if dec.bytes.is_empty() || stats.decompressed_len == 0 {
        return Err("mobius_lz decoded empty output".to_string());
    }
    Ok(())
}

/// Scan a GBA ROM image for standalone Mobius-LZ (`compress.mobius-lz`) streams.
pub fn scan_mobius_lz(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let n = rom.len();
    if n < HEADER_SIZE + MOBIUS_LZ_HEADER_LEN + MIN_SCAN_COMP_PAYLOAD {
        return Vec::new();
    }
    if !rom
        .windows(MOBIUS_LZ_ARM_SIG.len())
        .any(|w| w == MOBIUS_LZ_ARM_SIG)
    {
        return Vec::new();
    }

    let mut found = Vec::new();
    let mut off = align_up_4(HEADER_SIZE);

    while off + MOBIUS_LZ_HEADER_LEN + MIN_SCAN_COMP_PAYLOAD <= n {
        if let Ok(decomp_size) = parse_mobius_lz_header(&rom[off..]) {
            if (MIN_SCAN_UNCOMP..=MAX_SCAN_UNCOMP).contains(&decomp_size) {
                if let Ok((dec, stats)) = decode_mobius_lz_with_stats(&rom[off..], decomp_size) {
                    let payload_len = dec.consumed.saturating_sub(MOBIUS_LZ_HEADER_LEN);
                    let end = off + dec.consumed;
                    let aligned_end = align_up_4(end);
                    if payload_len >= MIN_SCAN_COMP_PAYLOAD
                        && payload_len < decomp_size
                        && stats.matches >= MIN_SCAN_MATCHES
                        && aligned_end <= n
                        && rom[end..aligned_end].iter().all(|&b| b == 0)
                    {
                        found.push(DetectedFormatExtent {
                            format_id: FORMAT_ID_MOBIUS_LZ,
                            subkind: "mobius_lz",
                            offset: off,
                            size: dec.consumed,
                        });
                        off = aligned_end;
                        continue;
                    }
                }
            }
        }
        off += 4;
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use gba_compress::encode_mobius_lz;

    #[test]
    fn scan_and_validate_embedded_mobius_lz() {
        let plain = b"Mobius Bionicle tilemap and level data! ".repeat(8);
        let comp = encode_mobius_lz(&plain).expect("encode");
        assert!(validate(&comp).is_ok());

        let mut rom = vec![0xFFu8; 0x2000];
        // Embed the ARM decompressor signature.
        rom[0x200..0x200 + MOBIUS_LZ_ARM_SIG.len()].copy_from_slice(&MOBIUS_LZ_ARM_SIG);
        // Embed a real compressed stream at 0x800 with zero-padded 4-byte tail.
        let end = 0x800 + comp.len();
        rom[0x800..end].copy_from_slice(&comp);
        let aligned_end = align_up_4(end);
        rom[end..aligned_end].fill(0);

        let hits = scan_mobius_lz(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, 0x800);
        assert_eq!(hits[0].size, comp.len());
        assert_eq!(hits[0].format_id, FORMAT_ID_MOBIUS_LZ);
    }

    #[test]
    fn zero_fp_without_arm_signature() {
        let plain = b"Mobius Bionicle tilemap and level data! ".repeat(8);
        let comp = encode_mobius_lz(&plain).expect("encode");
        let mut rom = vec![0u8; 0x2000];
        rom[0x800..0x800 + comp.len()].copy_from_slice(&comp);
        assert!(scan_mobius_lz(&rom).is_empty());
    }
}
