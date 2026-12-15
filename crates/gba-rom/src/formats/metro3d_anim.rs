//! THQ / Metro3D Dancer Animation Bank scanner (`studio.metro3d-anim-bank`).
//!
//! Verified against retail *Britney's Dance Beat* (`ABYE`, `36/36` verified multi-frame dancer
//! animation clips, `4.143 MiB`).
//!
//! ## Format Specification
//! A 4-byte-aligned 12-byte-per-entry clip directory `(data_ptr: u32, xy_table_ptr: u32,
//! frame_count: u32)` references each animation clip:
//! - **Frame 0 (Keyframe)**: Metro3D double-byte RLE (`gba_compress::decode_metro3d_rle`,
//!   `[b, b, 0x01]` EOF) decoding to a 4bpp framebuffer/sprite (`0x2000` = `8,192` bytes, or a
//!   32-byte-aligned tile buffer `>= 1,024` bytes).
//! - **Frames `1..frame_count` (Delta frames)**: packed back-to-back with zero gaps, each
//!   encoded with Metro3D Okumura LZSS (`gba_compress::decode_metro3d_lzss`: `u32` LE
//!   decompressed length + 4096-byte zero-initialized ring buffer, `r = 0xFEE`, LSB-first flags).

#![forbid(unsafe_code)]

use std::collections::BTreeMap;

use formatkit_core::u32_at;
use gba_compress::{decode_metro3d_lzss, decode_metro3d_rle};

use super::{DetectedFormatExtent, FORMAT_ID_METRO3D_ANIM_BANK};
use crate::{HEADER_SIZE, ROM_BUS_BASE};

/// Minimum frames per verified Metro3D animation clip.
const MIN_CLIP_FRAMES: usize = 4;

/// Maximum frames per verified Metro3D animation clip.
const MAX_CLIP_FRAMES: usize = 512;

/// Minimum verified clip entries in a directory table to accept the directory.
const MIN_TABLE_CLIPS: usize = 2;

/// Minimum decoded keyframe size in bytes (`1 KiB`).
const MIN_KEYFRAME_BYTES: usize = 1024;

/// Verify a single Metro3D animation clip (`1` RLE keyframe + `frame_count - 1` Okumura LZSS
/// delta frames) starting at `slice[0]`.
///
/// Returns `Some(total_consumed_bytes)` if every single frame decodes cleanly.
fn verify_clip(slice: &[u8], frame_count: usize) -> Option<usize> {
    if !(MIN_CLIP_FRAMES..=MAX_CLIP_FRAMES).contains(&frame_count) || slice.len() < 16 {
        return None;
    }
    let (kf, mut pos) = decode_metro3d_rle(slice).ok()?;
    if kf.len() < MIN_KEYFRAME_BYTES || !kf.len().is_multiple_of(32) {
        return None;
    }
    for _ in 1..frame_count {
        if pos + 4 > slice.len() {
            return None;
        }
        let (_, consumed) = decode_metro3d_lzss(&slice[pos..]).ok()?;
        pos += consumed;
    }
    Some(pos)
}

/// Validate a `studio.metro3d-anim-bank` slice (`1` RLE keyframe followed by `>= 3` packed
/// Okumura LZSS delta frames filling the slice completely).
pub fn validate(slice: &[u8]) -> Result<(), String> {
    let (kf, mut pos) = decode_metro3d_rle(slice).map_err(|e| format!("metro3d_anim kf: {e}"))?;
    if kf.len() < MIN_KEYFRAME_BYTES || !kf.len().is_multiple_of(32) {
        return Err(format!(
            "metro3d_anim invalid keyframe size {}",
            kf.len()
        ));
    }
    let mut frames = 1usize;
    while pos < slice.len() {
        let (_, consumed) = decode_metro3d_lzss(&slice[pos..])
            .map_err(|e| format!("metro3d_anim frame #{frames} at 0x{pos:X}: {e}"))?;
        pos += consumed;
        frames += 1;
        if frames > MAX_CLIP_FRAMES {
            return Err("metro3d_anim exceeded max frame count".to_string());
        }
    }
    if frames < MIN_CLIP_FRAMES {
        return Err(format!(
            "metro3d_anim clip has only {frames} frames (min {MIN_CLIP_FRAMES})"
        ));
    }
    Ok(())
}

/// Scan a GBA ROM image for verified THQ / Metro3D multi-frame dancer animation clips.
pub fn scan_metro3d_anim_banks(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    if rom.len() < HEADER_SIZE + 512 {
        return found;
    }

    let rom_limit = ROM_BUS_BASE.saturating_add(rom.len() as u32);
    let mut verified_clips: BTreeMap<usize, (usize, usize)> = BTreeMap::new();

    let mut pos = (HEADER_SIZE + 3) & !3;
    while pos + 12 <= rom.len() {
        // Scan a maximal run of 12-byte `(data_ptr, xy_ptr, frame_count)` records.
        let mut run_records: Vec<(usize, usize)> = Vec::new();
        let mut cur = pos;
        while cur + 12 <= rom.len() {
            let (Ok(p_data), Ok(p_xy), Ok(n_frames)) =
                (u32_at(rom, cur), u32_at(rom, cur + 4), u32_at(rom, cur + 8))
            else {
                break;
            };
            let n_frames = n_frames as usize;
            if p_data >= ROM_BUS_BASE + HEADER_SIZE as u32
                && p_data < rom_limit
                && p_xy >= ROM_BUS_BASE + HEADER_SIZE as u32
                && p_xy < rom_limit
                && (MIN_CLIP_FRAMES..=MAX_CLIP_FRAMES).contains(&n_frames)
            {
                let data_off = (p_data - ROM_BUS_BASE) as usize;
                let xy_off = (p_xy - ROM_BUS_BASE) as usize;
                if xy_off + n_frames * 2 <= rom.len() {
                    run_records.push((data_off, n_frames));
                    cur += 12;
                    continue;
                }
            }
            break;
        }

        if run_records.len() >= MIN_TABLE_CLIPS {
            let mut run_verified: Vec<(usize, usize, usize)> = Vec::new();
            for &(data_off, n_frames) in &run_records {
                if verified_clips.contains_key(&data_off) {
                    run_verified.push((data_off, 0, n_frames));
                    continue;
                }
                if let Some(size) = verify_clip(&rom[data_off..], n_frames) {
                    run_verified.push((data_off, size, n_frames));
                }
            }
            if run_verified.len() >= MIN_TABLE_CLIPS {
                for (data_off, size, n_frames) in run_verified {
                    if size > 0 {
                        verified_clips.insert(data_off, (size, n_frames));
                    }
                }
            }
            pos = cur;
        } else {
            pos += 4;
        }
    }

    // Emit non-overlapping verified clips.
    let mut prev_end = 0usize;
    for (offset, (size, _n_frames)) in verified_clips {
        if offset < prev_end {
            continue;
        }
        prev_end = offset + size;
        found.push(DetectedFormatExtent {
            offset,
            size,
            format_id: FORMAT_ID_METRO3D_ANIM_BANK,
            subkind: "metro3d_anim_bank",
        });
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use gba_compress::encode_metro3d_rle;

    fn make_okumura_literals(payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        for chunk in payload.chunks(8) {
            out.push(0xFF);
            out.extend_from_slice(chunk);
        }
        out
    }

    #[test]
    fn scans_and_validates_synthetic_metro3d_clips() {
        let mut rom = vec![0u8; 0x300];
        let table_off = 0x100usize;
        let xy_off = 0x200usize;

        let mut clip_starts = Vec::new();
        for c in 0..2u8 {
            clip_starts.push(rom.len());
            let kf = vec![c + 1; 0x2000];
            rom.extend_from_slice(&encode_metro3d_rle(&kf));
            for f in 1..4u8 {
                let delta = vec![f + c; 16];
                rom.extend_from_slice(&make_okumura_literals(&delta));
            }
        }
        let end = rom.len();
        for (i, &start) in clip_starts.iter().enumerate() {
            let o = table_off + i * 12;
            rom[o..o + 4].copy_from_slice(&(ROM_BUS_BASE + start as u32).to_le_bytes());
            rom[o + 4..o + 8].copy_from_slice(&(ROM_BUS_BASE + xy_off as u32).to_le_bytes());
            rom[o + 8..o + 12].copy_from_slice(&4u32.to_le_bytes());
        }

        let hits = scan_metro3d_anim_banks(&rom);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].offset, clip_starts[0]);
        assert_eq!(hits[1].offset + hits[1].size, end);
        for h in &hits {
            validate(&rom[h.offset..h.offset + h.size]).expect("validate");
        }
    }
}
