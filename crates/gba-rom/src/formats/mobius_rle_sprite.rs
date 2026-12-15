//! Mobius Entertainment Row-Based Scanline RLE Sprite Bank scanner
//! (`studio.mobius-rle-sprite-bank`).
//!
//! Verified against retail *A Sound of Thunder* (`A3QE`, `2,000+` scanline-RLE 4bpp sprites,
//! `~0.65 MiB`).
//!
//! ## Format Specification
//! A 4-byte-aligned table of 8-byte `(oam_meta_ptr: u32, rle_sprite_ptr: u32)` pairs points
//! into contiguous banks of Mobius scanline-RLE 4bpp sprites (`gba_compress::decode_mobius_rle`).
//! Each sprite decodes cleanly for a standard GBA 4bpp scanline width (`4, 8, 12, 16, 24, 32,
//! 48, 64` bytes), ending with `0xFF` (plus optional 0–3 bytes of alignment padding) right at
//! the start of the next sprite.

#![forbid(unsafe_code)]

use formatkit_core::u32_at;
use gba_compress::decode_mobius_rle;

use super::{DetectedFormatExtent, FORMAT_ID_MOBIUS_RLE_SPRITE_BANK};
use crate::{HEADER_SIZE, ROM_BUS_BASE};

/// Minimum consecutive 8-byte `(oam_ptr, rle_ptr)` entries to consider a sprite table.
const MIN_TABLE_ENTRIES: usize = 16;

/// Minimum contiguous verified sprites required to emit a bank extent.
const MIN_BANK_SPRITES: usize = 8;

/// Minimum byte size of an emitted bank extent.
const MIN_BANK_BYTES: usize = 512;

/// Candidate 4bpp scanline widths in bytes (most common first).
const CANDIDATE_WIDTHS: [usize; 8] = [32, 16, 8, 4, 64, 24, 12, 48];

/// Verify a single Mobius RLE sprite at `slice[0]` matching `expected_span` (allowing 0–3 bytes
/// of trailing alignment padding).
fn verify_sprite_span(slice: &[u8], expected_span: usize) -> Option<usize> {
    if expected_span < 4 || expected_span > slice.len() {
        return None;
    }
    for &w in &CANDIDATE_WIDTHS {
        if let Ok((_, consumed, rows)) = decode_mobius_rle(&slice[..expected_span], w) {
            if rows >= 4 && consumed <= expected_span && expected_span - consumed <= 3 {
                return Some(expected_span);
            }
        }
    }
    None
}

/// Validate a `studio.mobius-rle-sprite-bank` slice by confirming it decodes cleanly as a
/// contiguous sequence of Mobius scanline-RLE sprites for at least one valid row width.
pub fn validate(slice: &[u8]) -> Result<(), String> {
    if slice.len() < MIN_BANK_BYTES {
        return Err(format!("mobius_rle_sprite slice too small: {}", slice.len()));
    }
    // Walk sprites using any candidate width that consumes a non-trivial sprite ending with 0xFF.
    let mut pos = 0usize;
    let mut sprites = 0usize;
    while pos < slice.len() {
        let mut matched = None;
        for &w in &CANDIDATE_WIDTHS {
            if let Ok((_, consumed, rows)) = decode_mobius_rle(&slice[pos..], w) {
                if rows >= 4 && consumed >= 4 {
                    matched = Some(consumed);
                    break;
                }
            }
        }
        let Some(step) = matched else {
            // Allow up to 3 trailing alignment bytes at the very end of the bank.
            if slice.len() - pos <= 3 && sprites >= MIN_BANK_SPRITES {
                break;
            }
            // Allow 1-3 alignment pad bytes between sprites.
            if pos > 0 && slice[pos] == 0 {
                let mut skip = 0usize;
                while pos + skip < slice.len() && skip < 3 && slice[pos + skip] == 0 {
                    skip += 1;
                }
                if pos + skip == slice.len() && sprites >= MIN_BANK_SPRITES {
                    break;
                }
                if skip > 0 {
                    pos += skip;
                    continue;
                }
            }
            return Err(format!(
                "mobius_rle_sprite invalid sprite #{sprites} at offset 0x{pos:X}"
            ));
        };
        pos += step;
        sprites += 1;
    }
    if sprites < MIN_BANK_SPRITES {
        return Err(format!(
            "mobius_rle_sprite bank has only {sprites} sprites (min {MIN_BANK_SPRITES})"
        ));
    }
    Ok(())
}

/// Scan a GBA ROM image for verified Mobius Entertainment scanline-RLE sprite banks.
pub fn scan_mobius_rle_sprite_banks(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    if rom.len() < HEADER_SIZE + 512 {
        return found;
    }

    let rom_limit = ROM_BUS_BASE.saturating_add(rom.len() as u32);
    let mut verified_spans: Vec<(usize, usize)> = Vec::new();

    // Scan for 8-byte `(oam_meta_ptr, rle_sprite_ptr)` tables.
    let mut pos = (HEADER_SIZE + 3) & !3;
    while pos + MIN_TABLE_ENTRIES * 8 <= rom.len() {
        let mut cnt = 0usize;
        while pos + (cnt + 1) * 8 <= rom.len() {
            let (Ok(p_meta), Ok(p_rle)) = (u32_at(rom, pos + cnt * 8), u32_at(rom, pos + cnt * 8 + 4))
            else {
                break;
            };
            if p_meta >= ROM_BUS_BASE + HEADER_SIZE as u32
                && p_meta < rom_limit
                && p_rle >= ROM_BUS_BASE + HEADER_SIZE as u32
                && p_rle < rom_limit
                && p_meta != p_rle
            {
                cnt += 1;
            } else {
                break;
            }
        }
        if cnt < MIN_TABLE_ENTRIES {
            pos += 4;
            continue;
        }

        let mut targets: Vec<usize> = (0..cnt)
            .filter_map(|i| {
                let p_rle = u32_at(rom, pos + i * 8 + 4).ok()?;
                Some((p_rle - ROM_BUS_BASE) as usize)
            })
            .collect();
        targets.sort_unstable();
        targets.dedup();
        pos += cnt * 8;

        if targets.len() < MIN_TABLE_ENTRIES {
            continue;
        }

        for i in 0..targets.len().saturating_sub(1) {
            let t = targets[i];
            let span = targets[i + 1] - t;
            if span <= 8192 {
                if let Some(vspan) = verify_sprite_span(&rom[t..], span) {
                    verified_spans.push((t, t + vspan));
                }
            }
        }
    }

    if verified_spans.is_empty() {
        return found;
    }

    verified_spans.sort_unstable();
    verified_spans.dedup();

    let mut cur_start = verified_spans[0].0;
    let mut cur_end = verified_spans[0].1;
    let mut cur_count = 1usize;

    let mut flush = |start: usize, end: usize, count: usize| {
        if count >= MIN_BANK_SPRITES
            && end - start >= MIN_BANK_BYTES
            && validate(&rom[start..end]).is_ok()
        {
            found.push(DetectedFormatExtent {
                offset: start,
                size: end - start,
                format_id: FORMAT_ID_MOBIUS_RLE_SPRITE_BANK,
                subkind: "mobius_rle_sprite_bank",
            });
        }
    };

    for &(s, e) in &verified_spans[1..] {
        if s == cur_end {
            cur_end = e;
            cur_count += 1;
        } else if s < cur_end {
            cur_end = cur_end.max(e);
        } else {
            flush(cur_start, cur_end, cur_count);
            cur_start = s;
            cur_end = e;
            cur_count = 1;
        }
    }
    flush(cur_start, cur_end, cur_count);

    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use gba_compress::encode_mobius_rle;

    #[test]
    fn scans_and_validates_synthetic_mobius_bank() {
        let mut rom = vec![0u8; 0x400];
        let table_off = 0x100usize;
        let meta_off = 0x300usize;
        let data_start = rom.len();

        let mut rle_ptrs = Vec::new();
        for i in 0..32u8 {
            rle_ptrs.push(ROM_BUS_BASE + rom.len() as u32);
            let mut img = vec![0u8; 32 * 8];
            img[4] = i + 1;
            img[32 + 5] = 0xAA;
            img[64 + 6] = 0xBB;
            img[96 + 7] = 0xCC;
            let enc = encode_mobius_rle(&img, 32).expect("encode");
            rom.extend_from_slice(&enc);
        }
        let data_end = rle_ptrs[31] as usize - ROM_BUS_BASE as usize;
        for (i, &p) in rle_ptrs.iter().enumerate() {
            let o = table_off + i * 8;
            rom[o..o + 4].copy_from_slice(&(ROM_BUS_BASE + meta_off as u32 + i as u32 * 4).to_le_bytes());
            rom[o + 4..o + 8].copy_from_slice(&p.to_le_bytes());
        }

        let hits = scan_mobius_rle_sprite_banks(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, data_start);
        assert_eq!(hits[0].size, data_end - data_start);
        validate(&rom[hits[0].offset..hits[0].offset + hits[0].size]).expect("validate");
    }
}
