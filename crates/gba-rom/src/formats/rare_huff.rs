//! Rare GBA Static Huffman (`0x50`, `compress.rare-huff50`) and Adaptive Huffman
//! (`0x60`, `compress.rare-ahuff`) ROM scanner.
//!
//! Gated on Rare's exact 16-byte ARM decompressor loop fingerprints (present in
//! *Donkey Kong Country 2* `B2DE`, *Donkey Kong Country 3* `BDQE`, and
//! *Banjo-Pilot* `BAJE`) and verified by full clean-room decompression with
//! exact `0x100` EOF termination and exact `unpacked_len` match.

#![forbid(unsafe_code)]

use gba_compress::{
    decode_rare_ahuff, decode_rare_huff50, RARE_AHUFF_ARM_FINGERPRINT, RARE_AHUFF_TAG,
    RARE_HUFF50_ARM_FINGERPRINT, RARE_HUFF50_TAG, RARE_HUFF_HEADER_LEN, RARE_HUFF_MAX_OUTPUT,
};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_RARE_AHUFF, FORMAT_ID_RARE_HUFF50};

/// Minimum decoded length for automated Rare Huffman ROM scanning.
const MIN_SCAN_UNPACKED: usize = 64;

/// Returns `true` if `rom` contains Rare's exact 16-byte `0x50` Static Huffman ARM loop.
pub fn has_rare_huff50_decompressor(rom: &[u8]) -> bool {
    rom.windows(RARE_HUFF50_ARM_FINGERPRINT.len())
        .any(|w| w == RARE_HUFF50_ARM_FINGERPRINT)
}

/// Returns `true` if `rom` contains Rare's exact 16-byte `0x60` Adaptive Huffman ARM loop.
pub fn has_rare_ahuff_decompressor(rom: &[u8]) -> bool {
    rom.windows(RARE_AHUFF_ARM_FINGERPRINT.len())
        .any(|w| w == RARE_AHUFF_ARM_FINGERPRINT)
}

/// Scan `rom` for verified Rare Static (`0x50`) and Adaptive (`0x60`) Huffman streams.
pub fn scan_rare_huff(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    if rom.len() < 0x100 + RARE_HUFF_HEADER_LEN + 8 {
        return found;
    }

    let scan_50 = has_rare_huff50_decompressor(rom);
    let scan_60 = has_rare_ahuff_decompressor(rom);
    if !scan_50 && !scan_60 {
        return found;
    }

    let mut off = 0x100usize;
    while off + RARE_HUFF_HEADER_LEN + 8 <= rom.len() {
        let tag = rom[off];
        if (tag == RARE_HUFF50_TAG && scan_50) || (tag == RARE_AHUFF_TAG && scan_60) {
            let unpacked = usize::from(rom[off + 1])
                | (usize::from(rom[off + 2]) << 8)
                | (usize::from(rom[off + 3]) << 16);
            if (MIN_SCAN_UNPACKED..=RARE_HUFF_MAX_OUTPUT).contains(&unpacked) {
                if tag == RARE_HUFF50_TAG {
                    if let Ok(dec) = decode_rare_huff50(&rom[off..], RARE_HUFF_MAX_OUTPUT) {
                        if dec.bytes.len() == unpacked && dec.consumed >= 16 {
                            let size = align_up_4(dec.consumed).min(rom.len() - off);
                            found.push(DetectedFormatExtent {
                                format_id: FORMAT_ID_RARE_HUFF50,
                                subkind: "rare_huff50",
                                offset: off,
                                size,
                            });
                            off = align_up_4(off + size.max(4));
                            continue;
                        }
                    }
                } else if (rom[off + 4] & 1) != 0 {
                    if let Ok(dec) = decode_rare_ahuff(&rom[off..], RARE_HUFF_MAX_OUTPUT) {
                        if dec.bytes.len() == unpacked && dec.consumed >= 16 {
                            let size = align_up_4(dec.consumed).min(rom.len() - off);
                            found.push(DetectedFormatExtent {
                                format_id: FORMAT_ID_RARE_AHUFF,
                                subkind: "rare_ahuff",
                                offset: off,
                                size,
                            });
                            off = align_up_4(off + size.max(4));
                            continue;
                        }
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
    use gba_compress::{encode_rare_ahuff, encode_rare_huff50};

    use super::*;

    #[test]
    fn scans_fingerprint_gated_rare_huff50_and_ahuff() {
        let plain: Vec<u8> = (0..512usize).map(|i| ((i * 5 + (i / 17)) & 0x1F) as u8).collect();
        let s50 = encode_rare_huff50(&plain).expect("encode 50");
        let s60 = encode_rare_ahuff(&plain).expect("encode 60");

        let mut rom = vec![0u8; 0x1000];
        rom[0x100..0x110].copy_from_slice(&RARE_HUFF50_ARM_FINGERPRINT);
        rom[0x120..0x130].copy_from_slice(&RARE_AHUFF_ARM_FINGERPRINT);
        rom[0x200..0x200 + s50.len()].copy_from_slice(&s50);
        rom[0x600..0x600 + s60.len()].copy_from_slice(&s60);

        let hits = scan_rare_huff(&rom);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].offset, 0x200);
        assert_eq!(hits[0].format_id, FORMAT_ID_RARE_HUFF50);
        assert_eq!(hits[1].offset, 0x600);
        assert_eq!(hits[1].format_id, FORMAT_ID_RARE_AHUFF);
    }

    #[test]
    fn returns_empty_without_arm_fingerprint() {
        let plain = vec![0x42u8; 256];
        let s50 = encode_rare_huff50(&plain).expect("encode 50");
        let mut rom = vec![0u8; 0x400];
        rom[0x200..0x200 + s50.len()].copy_from_slice(&s50);
        assert!(scan_rare_huff(&rom).is_empty());
    }
}
