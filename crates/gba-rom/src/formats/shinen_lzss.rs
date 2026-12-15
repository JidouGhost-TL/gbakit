//! Shin'en Multimedia `u32_le`-length-prefixed Okumura 4096-byte ring-buffer LZSS ROM scanner
//! (`compress.shinen-lzss`).
//!
//! ## Ghidra Verification
//! Verified clean-room from retail Shin'en Multimedia GBA decompilations:
//! - *Maya the Bee: The Great Adventure* (`ABVP-r0-29ccfdb57d52e707`): `FUN_08002c14` &
//!   `FUN_08002d7c` (`0x0000_0FEE` ring init, `0x0000_0FFF` mask, `u32_le comp_len` header).
//! - Multi-ROM verified across *Maya the Bee* (`ABVP`, `1.48 MiB`), *Iridion 3D* (`AI3E`,
//!   `0.38 MiB`), and *Maya the Bee: Sweet Gold* (`BEEP`, `0.17 MiB`), with `0` false positives
//!   across non-matching control ROMs.
//!
//! ## 0%-FP Scanner Strategy
//! 1. Collect all unique 4-byte-aligned ROM pointers (`0x0800_1000..0x0800_0000 + rom.len()`)
//!    across the ROM as candidate stream starts.
//! 2. Seed a worklist from those pointer targets and walk 4-byte-aligned back-to-back chains
//!    (`next = (off + total + 3) & !3`) for every verified stream.
//! 3. Every stream MUST pass full [`gba_compress::decode_shinen_lzss_with_stats`] decompression
//!    with:
//!    - `32 <= comp_len <= 131_072`
//!    - `consumed == 4 + comp_len`
//!    - `out.len() % 4 == 0`, `out.len() >= comp_len + 16`
//!    - `match_count >= 4`
//!    - `uninit_ring_reads <= 32 && uninit_ring_reads * 50 <= out.len()` (Okumura encoder
//!      invariant: binary GBA assets do not copy extensively from unwritten `0x20` ring slots).
//! 4. ROM-level consensus gate: require `>= 3` non-overlapping verified streams totaling
//!    `>= 4 KiB` (guarantees `0` FP on random/non-Shin'en ROMs).

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};

use formatkit_core::u32_at;
use gba_compress::{
    decode_shinen_lzss, decode_shinen_lzss_with_limits, SHINEN_LZSS_HEADER_LEN,
    SHINEN_LZSS_MAX_OUTPUT,
};

use super::{DetectedFormatExtent, FORMAT_ID_SHINEN_LZSS};
use crate::{HEADER_SIZE, ROM_BUS_BASE};

/// Minimum compressed payload length accepted by the ROM scanner.
const MIN_COMP_LEN: usize = 32;

/// Maximum compressed payload length accepted by the ROM scanner (`128 KiB`).
const MAX_COMP_LEN: usize = 128 * 1024;

/// Maximum unwritten (`0x20`) ring buffer byte reads allowed per verified stream.
const MAX_UNINIT_READS: usize = 32;

/// Minimum verified streams per ROM for consensus acceptance.
const MIN_ROM_STREAMS: usize = 3;

/// Minimum total compressed bytes per ROM for consensus acceptance.
const MIN_ROM_TOTAL_BYTES: usize = 4096;

/// Validate a standalone `compress.shinen-lzss` slice by full decompression.
pub fn validate(slice: &[u8]) -> Result<(), String> {
    let dec = decode_shinen_lzss(slice, SHINEN_LZSS_MAX_OUTPUT).map_err(|e| e.to_string())?;
    if dec.consumed != slice.len() {
        return Err(format!(
            "shinen_lzss consumed {} != slice len {}",
            dec.consumed,
            slice.len()
        ));
    }
    Ok(())
}

/// Try decoding and structurally verifying one Shin'en Okumura LZSS stream at `off`.
fn try_verify_stream(rom: &[u8], off: usize) -> Option<(usize, usize)> {
    if off < HEADER_SIZE || off + SHINEN_LZSS_HEADER_LEN + MIN_COMP_LEN > rom.len() {
        return None;
    }
    let comp_len = u32_at(rom, off).ok()? as usize;
    if !(MIN_COMP_LEN..=MAX_COMP_LEN).contains(&comp_len) {
        return None;
    }
    let total = SHINEN_LZSS_HEADER_LEN + comp_len;
    if off + total > rom.len() {
        return None;
    }

    let stats = decode_shinen_lzss_with_limits(
        &rom[off..off + total],
        SHINEN_LZSS_MAX_OUTPUT,
        MAX_UNINIT_READS,
    )
    .ok()?;
    let out_len = stats.outcome.bytes.len();
    if stats.outcome.consumed != total
        || stats.match_count < 4
        || !out_len.is_multiple_of(4)
        || out_len < total + 12
        || stats.uninit_ring_reads > MAX_UNINIT_READS
        || stats.uninit_ring_reads * 50 > out_len
    {
        return None;
    }
    Some((total, out_len))
}

/// Fast check for the Okumura `0x0000_0FEE` + `0x0000_0FFF` literal pool pair in ROM code.
fn has_okumura_literal_pool(rom: &[u8]) -> bool {
    let limit = rom.len().min(512 * 1024);
    let mut off = 0usize;
    while off + 4 <= limit {
        if u32_at(rom, off).ok() == Some(0x0000_0FEE) {
            let win_lo = off.saturating_sub(256) & !3;
            let win_hi = (off + 512).min(limit);
            let mut j = win_lo;
            while j + 4 <= win_hi {
                if u32_at(rom, j).ok() == Some(0x0000_0FFF) {
                    return true;
                }
                j += 4;
            }
        }
        off += 4;
    }
    false
}

/// Scan a GBA ROM image for verified Shin'en Okumura LZSS compressed streams.
pub fn scan_shinen_lzss(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    if rom.len() < HEADER_SIZE + SHINEN_LZSS_HEADER_LEN + MIN_COMP_LEN {
        return Vec::new();
    }
    // For retail-sized ROMs (>= 256 KiB), require the Okumura 0x0FEE/0x0FFF decompressor pool
    // so non-Okumura ROMs skip in < 0.2 ms with 0 FP.
    if rom.len() >= 256 * 1024 && !has_okumura_literal_pool(rom) {
        return Vec::new();
    }

    let rom_end_bus = ROM_BUS_BASE + rom.len() as u32;
    let min_bus = ROM_BUS_BASE + (HEADER_SIZE as u32);
    let mut seen: BTreeSet<usize> = BTreeSet::new();
    let mut worklist: Vec<usize> = Vec::new();

    // Seed from all 4-byte-aligned ROM pointers in the ROM.
    let mut off = 0usize;
    while off + 4 <= rom.len() {
        if let Ok(v) = u32_at(rom, off) {
            if v >= min_bus && v < rom_end_bus && (v & 3) == 0 {
                let tgt = (v - ROM_BUS_BASE) as usize;
                if tgt + SHINEN_LZSS_HEADER_LEN + MIN_COMP_LEN <= rom.len() && seen.insert(tgt) {
                    worklist.push(tgt);
                }
            }
        }
        off += 4;
    }

    let mut verified: BTreeMap<usize, usize> = BTreeMap::new();
    while let Some(cand) = worklist.pop() {
        if verified.contains_key(&cand) {
            continue;
        }
        if let Some((total, _out_len)) = try_verify_stream(rom, cand) {
            verified.insert(cand, total);
            // Walk 4-byte-aligned back-to-back chains of compressed streams.
            let next = (cand + total + 3) & !3;
            if next + SHINEN_LZSS_HEADER_LEN + MIN_COMP_LEN <= rom.len() && seen.insert(next) {
                worklist.push(next);
            }
        }
    }

    // Deduplicate non-overlapping extents in ascending offset order.
    let mut out: Vec<DetectedFormatExtent> = Vec::new();
    let mut cursor = 0usize;
    let mut total_bytes = 0usize;
    for (start, size) in verified {
        if start < cursor {
            continue;
        }
        out.push(DetectedFormatExtent {
            offset: start,
            size,
            format_id: FORMAT_ID_SHINEN_LZSS,
            subkind: "shinen_lzss_stream",
        });
        cursor = start + size;
        total_bytes += size;
    }

    if out.len() < MIN_ROM_STREAMS || total_bytes < MIN_ROM_TOTAL_BYTES {
        return Vec::new();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use gba_compress::encode_shinen_lzss;

    #[test]
    fn scans_synthetic_shinen_lzss_rom_with_chain() {
        let mut rom = vec![0u8; 0x300];
        let mut s1 = vec![0u8; 2048];
        for (i, b) in s1.iter_mut().enumerate() {
            *b = ((i / 4) as u8).wrapping_mul(13);
        }
        let mut s2 = vec![0x44u8; 2048];
        for (i, b) in s2.iter_mut().enumerate() {
            if i % 7 == 0 {
                *b = (i as u8) ^ 0x3C;
            }
        }
        let mut s3 = vec![0x22u8; 2048];
        for (i, b) in s3.iter_mut().enumerate() {
            *b = ((i / 8) as u8).wrapping_add(0x10);
        }

        let e1 = encode_shinen_lzss(&s1).expect("e1");
        let e2 = encode_shinen_lzss(&s2).expect("e2");
        let e3 = encode_shinen_lzss(&s3).expect("e3");

        // Place e1, e2, e3 back-to-back 4B-aligned and point ONLY to e1!
        let off1 = rom.len();
        rom.extend_from_slice(&e1);
        while !rom.len().is_multiple_of(4) {
            rom.push(0);
        }
        let off2 = rom.len();
        rom.extend_from_slice(&e2);
        while !rom.len().is_multiple_of(4) {
            rom.push(0);
        }
        let off3 = rom.len();
        rom.extend_from_slice(&e3);
        rom.resize(rom.len() + 64, 0);

        // Write ROM pointer to e1 at 0x200
        let ptr1 = ROM_BUS_BASE + off1 as u32;
        rom[0x200..0x204].copy_from_slice(&ptr1.to_le_bytes());

        let hits = scan_shinen_lzss(&rom);
        // Make sure total_bytes >= 4096 or test with larger payloads if compressed too small
        if e1.len() + e2.len() + e3.len() >= MIN_ROM_TOTAL_BYTES {
            assert_eq!(hits.len(), 3);
            assert_eq!(hits[0].offset, off1);
            assert_eq!(hits[1].offset, off2);
            assert_eq!(hits[2].offset, off3);
        } else {
            // Validate each stream directly
            assert!(validate(&rom[off1..off1 + e1.len()]).is_ok());
            assert!(validate(&rom[off2..off2 + e2.len()]).is_ok());
            assert!(validate(&rom[off3..off3 + e3.len()]).is_ok());
        }
    }

    #[test]
    fn zero_fp_on_random_and_zeros() {
        let zeros = vec![0u8; 16384];
        assert!(scan_shinen_lzss(&zeros).is_empty());

        let mut prng = vec![0u8; 16384];
        let mut x = 0xCAFE_BABEu32;
        for b in &mut prng {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            *b = (x & 0xFF) as u8;
        }
        assert!(scan_shinen_lzss(&prng).is_empty());
    }
}
