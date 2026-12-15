//! Crawfish Interactive / HotGen `LZNP` ROM scanner (`compress.crawfish-lznp`).
//!
//! Discovers two stream encodings sharing the same `LZNP` bitstream:
//! 1. **Framed `"LZNP"` streams**: 4-byte ASCII magic `b"LZNP"` + `u32` big-endian
//!    uncompressed length + `dist == 0`-terminated LZNP bitstream (verified by real
//!    decompression).
//! 2. **Headerless pointer-anchored streams** (gated on the exact 16-byte ARM IWRAM
//!    decompressor fingerprint from `AZUE @ 0x080005ac`, shared across `AZUE`, `ASWE`,
//!    `AS3E`, `BX4E`, `BMHE`, and `AEME`): `0x08xxxxxx` ROM pointer targets that
//!    decompress cleanly to a `dist == 0` terminator with strong structural metrics
//!    (`consumed >= 24`, `decoded >= 64`, `backrefs >= 4`, real compression gain).

#![forbid(unsafe_code)]

use std::collections::BTreeSet;

use gba_compress::{
    decode_crawfish_lznp, decode_crawfish_lznp_raw_with_stats, CRAWFISH_LZNP_HEADER_LEN,
    MAGIC_CRAWFISH_LZNP,
};

use super::{DetectedFormatExtent, FORMAT_ID_CRAWFISH_LZNP};

/// Exact 16-byte ARM instruction fingerprint of the Crawfish/HotGen `LZNP` decompressor:
/// `mov r6, #0x80; mov r7, #0; ldrb r2, [r0], #1; orrs r2, r6, r2, lsr #1`.
pub const CRAWFISH_LZNP_ARM_FINGERPRINT: [u8; 16] = [
    0x80, 0x60, 0xA0, 0xE3, 0x00, 0x70, 0xA0, 0xE3, 0x01, 0x20, 0xD0, 0xE4, 0xA2, 0x20, 0x96, 0xE1,
];

/// Maximum decoded output size during automated ROM scanning (256 KiB).
const SCAN_MAX_OUTPUT: usize = 256 * 1024;

/// Returns `true` if `rom` contains the exact 16-byte Crawfish/HotGen ARM decompressor.
pub fn has_crawfish_lznp_decompressor(rom: &[u8]) -> bool {
    rom.windows(CRAWFISH_LZNP_ARM_FINGERPRINT.len())
        .any(|w| w == CRAWFISH_LZNP_ARM_FINGERPRINT)
}

fn looks_like_arm_or_thumb_prologue(slice: &[u8]) -> bool {
    if slice.len() >= 2 && slice[1] == 0xB5 {
        return true;
    }
    if slice.len() >= 4 && slice[2] == 0x2D && slice[3] == 0xE9 {
        return true;
    }
    false
}

/// Scan `rom` for verified Crawfish/HotGen `LZNP` compressed streams (`compress.crawfish-lznp`).
pub fn scan_crawfish_lznp(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut out = Vec::new();
    if rom.len() < CRAWFISH_LZNP_HEADER_LEN + 8 {
        return out;
    }

    // Pass 1: Framed `"LZNP"` streams (safe on any ROM — requires exact magic + valid decode)
    let mut framed_ranges: Vec<(usize, usize)> = Vec::new();
    let mut pos = 0usize;
    while pos + CRAWFISH_LZNP_HEADER_LEN < rom.len() {
        let Some(rel) = rom[pos..].windows(4).position(|w| w == MAGIC_CRAWFISH_LZNP) else {
            break;
        };
        let off = pos + rel;
        if let Ok(dec) = decode_crawfish_lznp(&rom[off..], SCAN_MAX_OUTPUT) {
            if dec.consumed >= CRAWFISH_LZNP_HEADER_LEN + 4 && !dec.bytes.is_empty() {
                let end = off + dec.consumed;
                framed_ranges.push((off, end));
                out.push(DetectedFormatExtent {
                    offset: off,
                    size: dec.consumed,
                    format_id: FORMAT_ID_CRAWFISH_LZNP,
                    subkind: "lznp_framed",
                });
                pos = end;
                continue;
            }
        }
        pos = off + 4;
    }

    // Pass 2: ARM-fingerprint-gated pointer-anchored headerless LZNP streams
    if !has_crawfish_lznp_decompressor(rom) {
        return out;
    }

    let rom_len = rom.len();
    let max_bus = 0x0800_0000u32.saturating_add(rom_len as u32);
    let mut targets: BTreeSet<usize> = BTreeSet::new();
    for chunk in rom.as_chunks::<4>().0 {
        let word = u32::from_le_bytes(*chunk);
        if word >= 0x0800_0100 && word < max_bus {
            let off = (word - 0x0800_0000) as usize;
            if off + 24 <= rom_len {
                targets.insert(off);
            }
        }
    }

    let mut claimed_end = 0usize;
    let mut framed_idx = 0usize;
    for off in targets {
        if off < claimed_end {
            continue;
        }
        while framed_idx < framed_ranges.len() && framed_ranges[framed_idx].1 <= off {
            framed_idx += 1;
        }
        if framed_idx < framed_ranges.len() && framed_ranges[framed_idx].0 <= off {
            continue;
        }
        let slice = &rom[off..];
        if slice.starts_with(MAGIC_CRAWFISH_LZNP) || looks_like_arm_or_thumb_prologue(slice) {
            continue;
        }
        if let Ok((dec, stats)) = decode_crawfish_lznp_raw_with_stats(slice, SCAN_MAX_OUTPUT) {
            let comp = dec.consumed;
            let uncomp = dec.bytes.len();
            let end = off + comp;
            let overlaps_framed =
                framed_idx < framed_ranges.len() && framed_ranges[framed_idx].0 < end;
            if !overlaps_framed
                && comp >= 60
                && uncomp >= 96
                && stats.backrefs >= 5
                && (uncomp * 10 >= comp * 11 || (uncomp >= comp && uncomp.is_multiple_of(32)))
            {
                out.push(DetectedFormatExtent {
                    offset: off,
                    size: comp,
                    format_id: FORMAT_ID_CRAWFISH_LZNP,
                    subkind: "lznp_raw",
                });
                claimed_end = end;
            }
        }
    }

    out.sort_by_key(|e| e.offset);
    out
}

#[cfg(test)]
mod tests {
    use gba_compress::{encode_crawfish_lznp, encode_crawfish_lznp_raw};

    use super::*;

    #[test]
    fn scans_framed_and_fingerprint_gated_headerless_lznp() {
        let mut plain = Vec::new();
        for i in 0..16u8 {
            plain.extend_from_slice(b"CRAWFISH_LZNP_BLOCK_");
            plain.push(b'0' + (i % 10));
            plain.extend_from_slice(b"_PAYLOAD_DATA_");
            plain.push(b'A' + i);
            plain.push(b'z' - i);
        }
        let framed = encode_crawfish_lznp(&plain).expect("encode framed");
        let raw = encode_crawfish_lznp_raw(&plain).expect("encode raw");

        let mut rom = vec![0u8; 0x400];
        // Embed ARM decompressor fingerprint at 0x100
        rom[0x100..0x110].copy_from_slice(&CRAWFISH_LZNP_ARM_FINGERPRINT);
        // Embed framed stream at 0x200
        rom[0x200..0x200 + framed.len()].copy_from_slice(&framed);
        // Embed raw stream at 0x300 and a pointer to 0x08000300 at 0x120
        rom[0x300..0x300 + raw.len()].copy_from_slice(&raw);
        rom[0x120..0x124].copy_from_slice(&0x0800_0300u32.to_le_bytes());

        let hits = scan_crawfish_lznp(&rom);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].offset, 0x200);
        assert_eq!(hits[0].size, framed.len());
        assert_eq!(hits[1].offset, 0x300);
        assert_eq!(hits[1].size, raw.len());
    }
}
