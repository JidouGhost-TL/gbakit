//! Konami KCE LZ-FF stream scanner (`compress.konami-lzff`).
//!
//! Verified on *Kinniku Banzuke - Kongou-kun no Daibouken!* (`AK4J`, `FUN_08003fb4`):
//! - 261 VRAM transfer tables (`[type:u8, pad:u8=0, size:u16, src:u32, dst:u32] ... 0xFF`)
//!   with 1,335 `type=1` streams (1,312 exact-size decodes, 0 failures).
//! - 2,426 pointer-anchored `compress.konami-lzff` streams totaling `~2.25 MiB`.
//!
//! ## Zero-FP Architecture
//! A ROM-level structural anchor gate requires the ROM to contain at least `>= 2`
//! `0xFF`-terminated Konami VRAM transfer tables with `>= 4` unique `type=1` streams
//! whose decompressed length **exactly** equals the table entry's `u16 size` field.
//! Once anchored, all verified transfer-table streams and pointer-anchored streams
//! (`consumed >= 32`, `decoded >= 256`, `decoded >= consumed`, `backrefs >= 4`) are
//! emitted without overlap.

#![forbid(unsafe_code)]

use std::collections::BTreeSet;

use formatkit_core::{u16_at, u32_at};
use gba_compress::{
    decode_konami_lzff, decode_konami_lzff_with_stats, KONAMI_LZFF_MAX_OUTPUT,
};

use super::{DetectedFormatExtent, FORMAT_ID_KONAMI_LZFF};
use crate::{HEADER_SIZE, ROM_BUS_BASE};

/// Minimum compressed byte length for a pointer-anchored stream.
const MIN_COMP_LEN: usize = 32;

/// Minimum decompressed byte length for a pointer-anchored stream.
const MIN_DEC_LEN: usize = 256;

/// Maximum decompressed size scanned for a single pointer-anchored stream (`32 KiB`).
const MAX_SCAN_DEC_LEN: usize = 32 * 1024;

/// Maximum compressed scan window for a single stream (`32 KiB`).
const MAX_SCAN_COMP_WINDOW: usize = 32 * 1024;

/// Minimum number of back-references required for a pointer-anchored stream.
const MIN_BACKREFS: usize = 4;

/// Minimum number of verified VRAM transfer tables required to anchor a ROM.
const MIN_ANCHOR_TABLES: usize = 2;

/// Minimum number of exact-size `type=1` stream decodes required to anchor a ROM.
const MIN_ANCHOR_EXACT_STREAMS: usize = 4;

/// Validate a standalone `compress.konami-lzff` slice by full decompression.
pub fn validate(slice: &[u8]) -> Result<(), String> {
    let dec = decode_konami_lzff(slice, KONAMI_LZFF_MAX_OUTPUT).map_err(|e| e.to_string())?;
    if dec.consumed != slice.len() {
        return Err(format!(
            "konami_lzff consumed {} != slice len {}",
            dec.consumed,
            slice.len()
        ));
    }
    if dec.bytes.is_empty() {
        return Err("konami_lzff decoded empty output".to_string());
    }
    Ok(())
}

#[inline]
fn is_valid_vram_dst(dst: u32) -> bool {
    (0x0600_0000..0x0601_8000).contains(&dst)
        || (0x0500_0000..0x0500_0400).contains(&dst)
        || (0x0200_0000..0x0204_0000).contains(&dst)
        || (0x0300_0000..0x0300_8000).contains(&dst)
}

#[inline]
fn is_primary_vram_dst(dst: u32) -> bool {
    (0x0600_0000..0x0601_8000).contains(&dst) || (0x0500_0000..0x0500_0400).contains(&dst)
}

/// Scan a GBA ROM image for verified Konami KCE LZ-FF streams (`compress.konami-lzff`).
pub fn scan_konami_lzff(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let n = rom.len();
    if n < HEADER_SIZE + 64 {
        return Vec::new();
    }
    let rom_end_addr = ROM_BUS_BASE + n as u32;

    // Phase 1: Locate and verify 0xFF-terminated 12-byte Konami VRAM transfer tables.
    let mut verified_tables = 0usize;
    let mut exact_type1_srcs: BTreeSet<usize> = BTreeSet::new();
    let mut table_type1_streams: Vec<(usize, usize)> = Vec::new();

    let mut off = HEADER_SIZE;
    while off + 16 <= n {
        let ty = rom[off];
        let pad = rom[off + 1];
        if ty <= 2 && pad == 0 {
            let sz = u16_at(rom, off + 2).unwrap_or(0) as usize;
            let src = u32_at(rom, off + 4).unwrap_or(0);
            let dst = u32_at(rom, off + 8).unwrap_or(0);
            if (0x20..=0x8000).contains(&sz)
                && src >= ROM_BUS_BASE + HEADER_SIZE as u32
                && src < rom_end_addr
                && is_primary_vram_dst(dst)
            {
                let mut cur = off;
                let mut entries: Vec<(u8, usize, usize)> = Vec::new();
                let mut ok = true;
                while cur + 12 <= n && entries.len() < 256 {
                    if rom[cur] == 0xFF {
                        break;
                    }
                    let t2 = rom[cur];
                    let p2 = rom[cur + 1];
                    let s2 = u16_at(rom, cur + 2).unwrap_or(0) as usize;
                    let src2 = u32_at(rom, cur + 4).unwrap_or(0);
                    let dst2 = u32_at(rom, cur + 8).unwrap_or(0);
                    if t2 <= 3
                        && p2 == 0
                        && s2 > 0
                        && s2 <= 0x10000
                        && src2 >= ROM_BUS_BASE + HEADER_SIZE as u32
                        && src2 < rom_end_addr
                        && is_valid_vram_dst(dst2)
                    {
                        entries.push((t2, s2, (src2 - ROM_BUS_BASE) as usize));
                        cur += 12;
                    } else {
                        ok = false;
                        break;
                    }
                }
                if ok && !entries.is_empty() && cur < n && rom[cur] == 0xFF {
                    let mut table_exact = 0usize;
                    let mut table_valid_streams = Vec::new();
                    for &(t2, s2, src_off) in &entries {
                        if t2 == 1 {
                            let win_end = (src_off + MAX_SCAN_COMP_WINDOW).min(n);
                            if let Ok((dec, consumed, stats)) = decode_konami_lzff_with_stats(
                                &rom[src_off..win_end],
                                s2.max(MAX_SCAN_DEC_LEN),
                            ) {
                                if consumed >= 16 && !dec.is_empty() && stats.backref_count >= 1 {
                                    table_valid_streams.push((src_off, consumed));
                                    if dec.len() == s2 {
                                        table_exact += 1;
                                        exact_type1_srcs.insert(src_off);
                                    }
                                }
                            }
                        }
                    }
                    if table_exact >= 1 {
                        verified_tables += 1;
                        table_type1_streams.extend(table_valid_streams);
                    }
                    off = (cur + 4) & !3;
                    continue;
                }
            }
        }
        off += 4;
    }

    if verified_tables < MIN_ANCHOR_TABLES || exact_type1_srcs.len() < MIN_ANCHOR_EXACT_STREAMS {
        return Vec::new();
    }

    // Phase 2: Collect all 4-byte aligned ROM pointer targets and verify LZ-FF streams.
    let mut candidates: BTreeSet<usize> = BTreeSet::new();
    for &(src_off, _) in &table_type1_streams {
        candidates.insert(src_off);
    }
    let mut p = HEADER_SIZE;
    while p + 4 <= n {
        let v = u32_at(rom, p).unwrap_or(0);
        if v >= ROM_BUS_BASE + 0x0001_0000 && v < rom_end_addr && (v & 3) == 0 {
            candidates.insert((v - ROM_BUS_BASE) as usize);
        }
        p += 4;
    }

    let mut raw_hits: Vec<DetectedFormatExtent> = Vec::new();
    for src_off in candidates {
        let win_end = (src_off + MAX_SCAN_COMP_WINDOW).min(n);
        if win_end - src_off < MIN_COMP_LEN {
            continue;
        }
        let is_exact_table = exact_type1_srcs.contains(&src_off);
        if let Ok((dec, consumed, stats)) =
            decode_konami_lzff_with_stats(&rom[src_off..win_end], MAX_SCAN_DEC_LEN)
        {
            let passes = if is_exact_table {
                consumed >= 16 && !dec.is_empty()
            } else {
                consumed >= MIN_COMP_LEN
                    && dec.len() >= MIN_DEC_LEN
                    && dec.len() >= consumed
                    && stats.backref_count >= MIN_BACKREFS
            };
            if passes {
                raw_hits.push(DetectedFormatExtent {
                    offset: src_off,
                    size: consumed,
                    format_id: FORMAT_ID_KONAMI_LZFF,
                    subkind: if is_exact_table {
                        "konami_lzff_vram"
                    } else {
                        "konami_lzff_ptr"
                    },
                });
            }
        }
    }

    // Sort by offset (preferring longer extent on tie) and deduplicate overlaps.
    raw_hits.sort_by(|a, b| a.offset.cmp(&b.offset).then_with(|| b.size.cmp(&a.size)));
    let mut dedup: Vec<DetectedFormatExtent> = Vec::with_capacity(raw_hits.len());
    let mut last_end = 0usize;
    for h in raw_hits {
        if h.offset >= last_end {
            last_end = h.offset + h.size;
            dedup.push(h);
        }
    }
    dedup
}

#[cfg(test)]
mod tests {
    use super::*;
    use gba_compress::encode_konami_lzff;

    #[test]
    fn scans_synthetic_konami_lzff_rom_with_vram_tables() {
        let mut rom = vec![0u8; 0x20000];
        let payload1: Vec<u8> = (0..1024).map(|i| ((i / 4) & 0xFF) as u8).collect();
        let payload2: Vec<u8> = (0..2048).map(|i| ((i / 8) ^ 0x5A) as u8).collect();
        let c1 = encode_konami_lzff(&payload1);
        let c2 = encode_konami_lzff(&payload2);

        let s1 = 0x10000usize;
        let s2 = 0x11000usize;
        let s3 = 0x12000usize;
        let s4 = 0x13000usize;
        rom[s1..s1 + c1.len()].copy_from_slice(&c1);
        rom[s2..s2 + c2.len()].copy_from_slice(&c2);
        rom[s3..s3 + c1.len()].copy_from_slice(&c1);
        rom[s4..s4 + c2.len()].copy_from_slice(&c2);

        // Write two 12-byte VRAM transfer tables terminated by 0xFF
        let write_entry = |rom: &mut [u8], pos: usize, sz: u16, src: usize, dst: u32| {
            rom[pos] = 1;
            rom[pos + 1] = 0;
            rom[pos + 2..pos + 4].copy_from_slice(&sz.to_le_bytes());
            rom[pos + 4..pos + 8].copy_from_slice(&(ROM_BUS_BASE + src as u32).to_le_bytes());
            rom[pos + 8..pos + 12].copy_from_slice(&dst.to_le_bytes());
        };
        write_entry(&mut rom, 0x2000, 1024, s1, 0x0600_4000);
        write_entry(&mut rom, 0x200C, 2048, s2, 0x0600_4400);
        rom[0x2018] = 0xFF;

        write_entry(&mut rom, 0x2100, 1024, s3, 0x0600_5000);
        write_entry(&mut rom, 0x210C, 2048, s4, 0x0600_5400);
        rom[0x2118] = 0xFF;

        let hits = scan_konami_lzff(&rom);
        assert_eq!(hits.len(), 4);
        assert_eq!(hits[0].offset, s1);
        assert_eq!(hits[0].size, c1.len());
        assert!(validate(&rom[s1..s1 + c1.len()]).is_ok());
    }

    #[test]
    fn rejects_random_rom_without_anchor_tables() {
        let mut rom = vec![0xAAu8; 0x10000];
        let payload: Vec<u8> = vec![0x42; 512];
        let c = encode_konami_lzff(&payload);
        rom[0x4000..0x4000 + c.len()].copy_from_slice(&c);
        // Pointer without transfer tables should not trigger
        rom[0x1000..0x1004].copy_from_slice(&(ROM_BUS_BASE + 0x4000).to_le_bytes());
        assert!(scan_konami_lzff(&rom).is_empty());
    }
}
