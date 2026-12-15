//! Mobius Entertainment 3D skeletal keyframe animation parser, validator, symmetric writer,
//! and ROM scanner (`studio.mobius-skel-anim`).
//!
//! Verified across Mobius Entertainment's 3D GBA engine:
//! - *Bionicle: Maze of Shadows* (`BIDE`, 17 animations, `0.86 MiB`, `u16` keyframe counts)
//! - *Bionicle* (`BIOE`, 117 animations, `0.30 MiB`, `u8` keyframe counts)
//! - *2-in-1 Lego Bionicle + Knights' Kingdom* (`BL5P`, 117 animations, `0.30 MiB`, `u8` counts)
//! - *Max Payne* (`BMEE`, 88 animations, `0.26 MiB`, `u8` keyframe counts)
//!
//! ## Binary Layout (little-endian)
//! - `+0x00..+0x02`: `total_frames: u16` (`2..=16384`)
//! - Followed by `num_bones` (`2..=64`) contiguous bone tracks:
//!   - `num_keyframes`: `u8` (compact) or `u16 LE` (wide), `2..=1024`
//!   - `num_keyframes` × 17-byte keyframes:
//!     - `+0x00..+0x02`: `frame_time: u16 LE` (`0` for first keyframe, strictly increasing,
//!       ending at `total_frames`)
//!     - `+0x02..+0x0B`: `rot: [i8; 9]` (3×3 orthogonal fixed-point rotation matrix,
//!       each row squared norm in `8000..=25000`, nominal `127² = 16129`)
//!     - `+0x0B..+0x11`: `pos: [i16; 3]` (XYZ translation)
//!
//! ## Zero-FP Gating
//! ROM scanning locates the exact 20-byte Thumb accessor stub [`MOBIUS_SKEL_THUMB_STUB`]
//! followed by a Wait State 0 (`0x08xxxxxx`) pointer to each animation blob, then strictly
//! validates every bone track's monotonic timestamps and 3×3 rotation matrix row norms.

#![forbid(unsafe_code)]

use std::collections::BTreeSet;

use formatkit_core::{u16_at, u32_at, Error, Result};

use super::{DetectedFormatExtent, FORMAT_ID_MOBIUS_SKEL_ANIM};
use crate::HEADER_SIZE;

/// GBA Wait State 0 ROM bus base address.
const ROM_BASE: u32 = 0x0800_0000;

/// Exact 20-byte Thumb accessor stub preceding every Mobius 3D skeletal animation literal pool pointer.
pub const MOBIUS_SKEL_THUMB_STUB: [u8; 20] = [
    0x00, 0xB5, 0x42, 0x6A, 0x03, 0x4B, 0x00, 0x21, 0x9A, 0x42, 0x01, 0xD0, 0x08, 0x1C, 0x00, 0xBD,
    0x01, 0x21, 0xFB, 0xE7,
];

/// Byte length of one skeletal keyframe record (`u16 time + [i8; 9] rot + [i16; 3] pos`).
pub const MOBIUS_SKEL_KEYFRAME_LEN: usize = 17;

const MIN_TOTAL_FRAMES: u16 = 2;
const MAX_TOTAL_FRAMES: u16 = 16_384;
const MIN_BONES: usize = 2;
const MAX_BONES: usize = 64;
const MIN_KEYFRAMES_PER_BONE: usize = 2;
const MAX_KEYFRAMES_PER_BONE: usize = 1024;
const MIN_ROW_NORM_SQ: i32 = 8_000;
const MAX_ROW_NORM_SQ: i32 = 25_000;

/// Keyframe-count field width in a Mobius 3D skeletal animation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MobiusSkelCountWidth {
    /// 8-bit `u8` keyframe count per bone (`BIOE`, `BL5P`, `BMEE`).
    U8,
    /// 16-bit `u16 LE` keyframe count per bone (`BIDE`).
    U16,
}

/// Parsed Mobius 3D skeletal keyframe animation (`studio.mobius-skel-anim`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MobiusSkelAnim {
    /// Total animation duration in frames (`+0x00`).
    pub total_frames: u16,
    /// Number of parsed bone tracks.
    pub num_bones: usize,
    /// Total number of keyframes across all bone tracks.
    pub total_keyframes: usize,
    /// Keyframe-count width (`U8` or `U16`).
    pub count_width: MobiusSkelCountWidth,
    /// Exact verbatim bytes (`0..consumed_end`) for byte-identical repacking.
    pub raw: Vec<u8>,
    /// Exact consumed byte length.
    pub consumed_end: usize,
}

impl MobiusSkelAnim {
    /// Exact consumed byte length of this skeletal animation.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Serialize this animation back to its exact original bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

#[inline]
fn check_rot_matrix(slice: &[u8]) -> bool {
    for row in 0..3 {
        let base = row * 3;
        let x = i32::from(slice[base] as i8);
        let y = i32::from(slice[base + 1] as i8);
        let z = i32::from(slice[base + 2] as i8);
        let sq = x * x + y * y + z * z;
        if !(MIN_ROW_NORM_SQ..=MAX_ROW_NORM_SQ).contains(&sq) {
            return false;
        }
    }
    true
}

/// Parse a Mobius 3D skeletal animation starting at `data[0]` with an explicit count width.
pub fn parse_mobius_skel_anim_with_width(
    data: &[u8],
    count_width: MobiusSkelCountWidth,
) -> Result<MobiusSkelAnim> {
    if data.len() < 4 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 4,
            available: data.len(),
        });
    }
    let total_frames = u16_at(data, 0)?;
    if !(MIN_TOTAL_FRAMES..=MAX_TOTAL_FRAMES).contains(&total_frames) {
        return Err(Error::InvalidField {
            what: "mobius_skel_total_frames",
            value: u64::from(total_frames),
        });
    }

    let hdr_sz = match count_width {
        MobiusSkelCountWidth::U8 => 1usize,
        MobiusSkelCountWidth::U16 => 2usize,
    };

    let mut pos = 2usize;
    let mut num_bones = 0usize;
    let mut total_keyframes = 0usize;

    while num_bones < MAX_BONES {
        if pos + hdr_sz > data.len() {
            break;
        }
        let nkf = match count_width {
            MobiusSkelCountWidth::U8 => usize::from(data[pos]),
            MobiusSkelCountWidth::U16 => usize::from(u16_at(data, pos)?),
        };
        if !(MIN_KEYFRAMES_PER_BONE..=MAX_KEYFRAMES_PER_BONE).contains(&nkf) {
            break;
        }
        let Some(track_bytes) = nkf.checked_mul(MOBIUS_SKEL_KEYFRAME_LEN) else {
            break;
        };
        let Some(track_end) = pos.checked_add(hdr_sz).and_then(|p| p.checked_add(track_bytes)) else {
            break;
        };
        if track_end > data.len() {
            break;
        }

        let mut cur = pos + hdr_sz;
        let mut prev_t: i32 = -1;
        let mut valid_track = true;
        for k in 0..nkf {
            let t = u16_at(data, cur)?;
            if (k == 0 && t != 0) || i32::from(t) <= prev_t || t > total_frames {
                valid_track = false;
                break;
            }
            if !check_rot_matrix(&data[cur + 2..cur + 11]) {
                valid_track = false;
                break;
            }
            prev_t = i32::from(t);
            cur += MOBIUS_SKEL_KEYFRAME_LEN;
        }
        if !valid_track || prev_t != i32::from(total_frames) {
            break;
        }
        pos = track_end;
        num_bones += 1;
        total_keyframes += nkf;
    }

    if num_bones < MIN_BONES {
        return Err(Error::InvalidField {
            what: "mobius_skel_num_bones",
            value: num_bones as u64,
        });
    }

    Ok(MobiusSkelAnim {
        total_frames,
        num_bones,
        total_keyframes,
        count_width,
        raw: data[..pos].to_vec(),
        consumed_end: pos,
    })
}

/// Parse a Mobius 3D skeletal animation starting at `data[0]`, auto-selecting `U8` vs `U16`
/// keyframe-count width (preferring an exact `data.len()` match, otherwise the longer valid parse).
pub fn parse_mobius_skel_anim(data: &[u8]) -> Result<MobiusSkelAnim> {
    let u8_res = parse_mobius_skel_anim_with_width(data, MobiusSkelCountWidth::U8);
    let u16_res = parse_mobius_skel_anim_with_width(data, MobiusSkelCountWidth::U16);
    match (u8_res, u16_res) {
        (Ok(a), Ok(b)) => {
            if a.consumed_end == data.len() {
                Ok(a)
            } else if b.consumed_end == data.len() || b.consumed_end > a.consumed_end {
                Ok(b)
            } else {
                Ok(a)
            }
        }
        (Ok(a), Err(_)) => Ok(a),
        (Err(_), Ok(b)) => Ok(b),
        (Err(e), Err(_)) => Err(e),
    }
}

/// Validate a standalone `studio.mobius-skel-anim` slice.
pub fn validate(slice: &[u8]) -> std::result::Result<(), String> {
    let anim = parse_mobius_skel_anim(slice).map_err(|e| e.to_string())?;
    if anim.consumed_end != slice.len() {
        return Err(format!(
            "mobius_skel_anim consumed {} != slice len {}",
            anim.consumed_end,
            slice.len()
        ));
    }
    Ok(())
}

/// Scan a GBA ROM image for verified Mobius 3D skeletal animations referenced by
/// [`MOBIUS_SKEL_THUMB_STUB`].
pub fn scan_mobius_skel_anims(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let n = rom.len();
    if n < HEADER_SIZE + MOBIUS_SKEL_THUMB_STUB.len() + 4 {
        return Vec::new();
    }

    let mut targets = BTreeSet::new();
    let stub_len = MOBIUS_SKEL_THUMB_STUB.len();
    let mut i = HEADER_SIZE;
    while i + stub_len + 4 <= n {
        if rom[i..i + stub_len] == MOBIUS_SKEL_THUMB_STUB {
            if let Ok(ptr) = u32_at(rom, i + stub_len) {
                if ptr >= ROM_BASE {
                    let off = (ptr - ROM_BASE) as usize;
                    if off >= HEADER_SIZE && off + 4 <= n {
                        targets.insert(off);
                    }
                }
            }
            i += stub_len;
        } else {
            i += 2;
        }
    }

    if targets.is_empty() {
        return Vec::new();
    }

    let sorted: Vec<usize> = targets.into_iter().collect();
    let mut found = Vec::new();
    let mut last_end = 0usize;

    for (idx, &off) in sorted.iter().enumerate() {
        if off < last_end {
            continue;
        }
        let max_end = sorted.get(idx + 1).copied().unwrap_or(n).min(n);
        if max_end <= off + 4 {
            continue;
        }
        if let Ok(anim) = parse_mobius_skel_anim(&rom[off..max_end]) {
            let sz = anim.consumed_end;
            found.push(DetectedFormatExtent {
                format_id: FORMAT_ID_MOBIUS_SKEL_ANIM,
                subkind: "mobius_skel_anim",
                offset: off,
                size: sz,
            });
            last_end = off + sz;
        }
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_synthetic_anim(wide: bool) -> Vec<u8> {
        let mut buf = Vec::new();
        // total_frames = 60
        buf.extend_from_slice(&60u16.to_le_bytes());
        // 3 bones, 2 keyframes each
        for bone in 0..3u16 {
            if wide {
                buf.extend_from_slice(&2u16.to_le_bytes());
            } else {
                buf.push(2u8);
            }
            for &t in &[0u16, 60u16] {
                buf.extend_from_slice(&t.to_le_bytes());
                // Identity 3x3 rotation matrix scaled by 127
                buf.extend_from_slice(&[127, 0, 0, 0, 127, 0, 0, 0, 127]);
                // XYZ translation
                buf.extend_from_slice(&(bone as i16 * 10).to_le_bytes());
                buf.extend_from_slice(&0i16.to_le_bytes());
                buf.extend_from_slice(&100i16.to_le_bytes());
            }
        }
        buf
    }

    #[test]
    fn parse_roundtrip_both_widths() {
        for (wide, expected_w) in [
            (false, MobiusSkelCountWidth::U8),
            (true, MobiusSkelCountWidth::U16),
        ] {
            let bytes = build_synthetic_anim(wide);
            assert!(validate(&bytes).is_ok());
            let parsed = parse_mobius_skel_anim(&bytes).expect("parse");
            assert_eq!(parsed.count_width, expected_w);
            assert_eq!(parsed.total_frames, 60);
            assert_eq!(parsed.num_bones, 3);
            assert_eq!(parsed.total_keyframes, 6);
            assert_eq!(parsed.to_bytes().expect("to_bytes"), bytes);
        }
    }

    #[test]
    fn scan_via_thumb_stub() {
        let anim = build_synthetic_anim(false);
        let mut rom = vec![0xFFu8; 0x2000];
        let target_off = 0x800usize;
        rom[target_off..target_off + anim.len()].copy_from_slice(&anim);
        let stub_off = 0x200usize;
        rom[stub_off..stub_off + MOBIUS_SKEL_THUMB_STUB.len()]
            .copy_from_slice(&MOBIUS_SKEL_THUMB_STUB);
        rom[stub_off + MOBIUS_SKEL_THUMB_STUB.len()..stub_off + MOBIUS_SKEL_THUMB_STUB.len() + 4]
            .copy_from_slice(&(ROM_BASE + target_off as u32).to_le_bytes());

        let hits = scan_mobius_skel_anims(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, target_off);
        assert_eq!(hits[0].size, anim.len());
    }

    #[test]
    fn zero_fp_on_random_noise() {
        let mut noise = vec![0u8; 64 * 1024];
        let mut x = 0xCAFE_BABEu32;
        for b in &mut noise {
            x = x.wrapping_mul(1664525).wrapping_add(1013904223);
            *b = (x >> 24) as u8;
        }
        assert!(scan_mobius_skel_anims(&noise).is_empty());
    }
}
