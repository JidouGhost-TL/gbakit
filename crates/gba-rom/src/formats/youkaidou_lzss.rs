//! Starfish / Youkaidou BE-u32 MSB-Bitstream Okumura LZSS scanner (`compress.youkaidou-lzss`).
//!
//! Verified on *Youkaidou* (`AFUJ`, `970` streams indexed by pointer table `0x76D88C`,
//! `~2.08 MiB` compressed -> `~5.06 MiB` uncompressed, `0` FP across control ROMs).
//!
//! Scans 4-byte aligned monotonically increasing ROM pointer tables (`>= 16` entries) and
//! **fully decompresses** every entry via [`gba_compress::decode_youkaidou_lzss`], requiring:
//! - exact or `<= 4`-byte alignment-padded match against the next table pointer's stride,
//! - genuine compression (`decoded_len > consumed`), and
//! - `>= 80%` table agreement (`>= 16` verified streams totaling `>= 4 KiB`).

#![forbid(unsafe_code)]

use gba_compress::{decode_youkaidou_lzss, YOUKAIDOU_LZSS_MAX_OUTPUT};

use super::{DetectedFormatExtent, FORMAT_ID_YOUKAIDOU_LZSS};
use crate::{HEADER_SIZE, ROM_BUS_BASE};

/// Minimum entries in a candidate pointer table.
const MIN_TABLE_ENTRIES: usize = 16;

/// Maximum stride between adjacent table entries (`64 KiB`).
const MAX_ENTRY_STRIDE: usize = 64 * 1024;

/// Minimum total verified compressed bytes per table.
const MIN_TABLE_TOTAL_BYTES: usize = 4096;

/// Validate a standalone `compress.youkaidou-lzss` slice by full decompression.
pub fn validate(slice: &[u8]) -> Result<(), String> {
    let dec = decode_youkaidou_lzss(slice, YOUKAIDOU_LZSS_MAX_OUTPUT).map_err(|e| e.to_string())?;
    if dec.consumed != slice.len() {
        return Err(format!(
            "youkaidou_lzss consumed {} != slice len {}",
            dec.consumed,
            slice.len()
        ));
    }
    if dec.bytes.is_empty() {
        return Err("youkaidou_lzss decoded empty output".to_string());
    }
    Ok(())
}

/// Scan a GBA ROM image for pointer-table-indexed Starfish / Youkaidou BE-u32 LZSS streams.
pub fn scan_youkaidou_lzss(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    if rom.len() < HEADER_SIZE + MIN_TABLE_ENTRIES * 4 + 64 {
        return Vec::new();
    }

    let rom_end_bus = ROM_BUS_BASE.saturating_add(rom.len() as u32);
    let min_target_bus = ROM_BUS_BASE.saturating_add(HEADER_SIZE as u32);

    let mut raw_hits: Vec<(usize, usize)> = Vec::new();
    let mut off = HEADER_SIZE & !3;

    while off + MIN_TABLE_ENTRIES * 4 <= rom.len() {
        // Quick probe: check if `off` starts a strictly increasing ROM pointer run.
        let p0 = u32::from_le_bytes([rom[off], rom[off + 1], rom[off + 2], rom[off + 3]]);
        if p0 < min_target_bus || p0 >= rom_end_bus {
            off += 4;
            continue;
        }
        let p1 = u32::from_le_bytes([rom[off + 4], rom[off + 5], rom[off + 6], rom[off + 7]]);
        if p1 <= p0 || p1 >= rom_end_bus || (p1 - p0) as usize > MAX_ENTRY_STRIDE {
            off += 4;
            continue;
        }

        // Collect maximal strictly increasing pointer run.
        let mut ptrs: Vec<usize> = Vec::new();
        let mut cur = off;
        let mut prev = 0u32;
        while cur + 4 <= rom.len() {
            let p = u32::from_le_bytes([rom[cur], rom[cur + 1], rom[cur + 2], rom[cur + 3]]);
            if p < min_target_bus || p >= rom_end_bus {
                break;
            }
            if !ptrs.is_empty() && (p <= prev || (p - prev) as usize > MAX_ENTRY_STRIDE) {
                break;
            }
            ptrs.push((p - ROM_BUS_BASE) as usize);
            prev = p;
            cur += 4;
        }

        if ptrs.len() < MIN_TABLE_ENTRIES {
            off = cur;
            continue;
        }

        // Quick pre-check on entry 0: big-endian u32 header must be plausible (16..=512 KiB).
        let t0 = ptrs[0];
        if t0 + 5 > rom.len() {
            off = cur;
            continue;
        }
        let hdr0 = u32::from_be_bytes([rom[t0], rom[t0 + 1], rom[t0 + 2], rom[t0 + 3]]) as usize;
        if !(16..=YOUKAIDOU_LZSS_MAX_OUTPUT).contains(&hdr0) {
            off = cur;
            continue;
        }

        // Verify entries via full decompression.
        let mut verified: Vec<(usize, usize)> = Vec::with_capacity(ptrs.len());
        let mut checked = 0usize;
        for i in 0..ptrs.len() {
            let start = ptrs[i];
            let max_end = if i + 1 < ptrs.len() {
                ptrs[i + 1]
            } else {
                (start + MAX_ENTRY_STRIDE).min(rom.len())
            };
            if max_end <= start + 5 || max_end > rom.len() {
                continue;
            }
            checked += 1;
            if let Ok(dec) = decode_youkaidou_lzss(&rom[start..max_end], YOUKAIDOU_LZSS_MAX_OUTPUT)
            {
                let stride_ok = if i + 1 < ptrs.len() {
                    let expected = ptrs[i + 1] - start;
                    dec.consumed <= expected && expected - dec.consumed <= 4
                } else {
                    true
                };
                if stride_ok && dec.consumed >= 8 && dec.bytes.len() > dec.consumed {
                    verified.push((start, dec.consumed));
                }
            }
            // Early abort if first 8 entries don't decode.
            if checked == 8 && verified.len() < 6 {
                break;
            }
        }

        let total_bytes: usize = verified.iter().map(|(_, s)| *s).sum();
        if verified.len() >= MIN_TABLE_ENTRIES
            && verified.len() * 10 >= ptrs.len() * 8
            && total_bytes >= MIN_TABLE_TOTAL_BYTES
        {
            raw_hits.extend(verified);
        }

        off = cur;
    }

    if raw_hits.is_empty() {
        return Vec::new();
    }

    raw_hits.sort_by_key(|&(start, _)| start);
    let mut hits: Vec<DetectedFormatExtent> = Vec::with_capacity(raw_hits.len());
    let mut last_end = 0usize;
    for (start, size) in raw_hits {
        if start < last_end {
            continue;
        }
        hits.push(DetectedFormatExtent {
            offset: start,
            size,
            format_id: FORMAT_ID_YOUKAIDOU_LZSS,
            subkind: "youkaidou_lzss",
        });
        last_end = start + size;
    }
    hits
}

#[cfg(test)]
mod tests {
    use super::*;
    use gba_compress::encode_youkaidou_lzss;

    #[test]
    fn scans_synthetic_youkaidou_lzss_table() {
        let mut rom = vec![0u8; 0x400];
        let mut ptrs = Vec::new();
        for k in 0..20usize {
            ptrs.push(rom.len());
            let mut raw = Vec::with_capacity(2048);
            let mut x = (0xCAFE_BABEu32).wrapping_add(k as u32 * 31);
            for _ in 0..256usize {
                x = x.wrapping_mul(1664525).wrapping_add(1013904223);
                let b = (x >> 24) as u8;
                raw.extend_from_slice(&[b, b ^ 0x55, 0, 0, 0, 0, 0, 0]);
            }
            let enc = encode_youkaidou_lzss(&raw).unwrap();
            rom.extend_from_slice(&enc);
        }
        while (rom.len() & 3) != 0 {
            rom.push(0);
        }
        for p in &ptrs {
            rom.extend_from_slice(&(ROM_BUS_BASE + *p as u32).to_le_bytes());
        }

        let hits = scan_youkaidou_lzss(&rom);
        assert_eq!(hits.len(), 20);
        for h in &hits {
            assert!(validate(&rom[h.offset..h.offset + h.size]).is_ok());
        }
    }

    #[test]
    fn zero_fp_on_zero_and_random_buffers() {
        assert!(scan_youkaidou_lzss(&vec![0u8; 16384]).is_empty());
        let mut prng = vec![0u8; 16384];
        let mut x = 0x1234_5678u32;
        for b in &mut prng {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            *b = x as u8;
        }
        assert!(scan_youkaidou_lzss(&prng).is_empty());
    }
}
