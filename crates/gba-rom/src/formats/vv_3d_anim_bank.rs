//! Vicarious Visions 3D Skater Model + Vertex Animation Frame Bank parser, validator,
//! and 0%-FP ROM scanner (`studio.vv-3d-anim-bank`).
//!
//! ## Ghidra Verification
//! Verified clean-room from retail Vicarious Visions GBA decompilation:
//! - *Tony Hawk's Pro Skater 2* (`ATHE-r0-2b499d56f17ffe89`):
//!   - `FUN_08022714(obj, model_hdr, frames_bank, ...)` and `FUN_08001320(anim, obj, frames_bank,
//!     clip_table, frame_map)` called with literal-pool quad at `0x08013b40`:
//!     - `model_hdr   = 0x08775cdc` (32-byte `Vv3dModelHeader`, `frame_stride = 864 = 0x360`)
//!     - `frames_bank = 0x080383bc` (`4,772` frames × `864` B = `4,123,008` B = `3.932 MiB`)
//!     - `clip_table  = 0x08775cfc` (`221` entries × 4 B `(start_idx: u16, count: u16)`,
//!       `max(start + count) = 7,874`)
//!     - `frame_map   = 0x08776070` (`7,874` × `u16` frame indices, `max + 1 = 4,772`)
//!     - `tris_ptr    = 0x08779df4` (`266` triangles × 8 B `[v0, v1, v2, n0, n1, n2, color, 0]`)
//!
//! ## Binary Layout (little-endian, GBA ROM bus base `0x0800_0000`)
//! - **32-byte `Vv3dModelHeader`**:
//!   - `+0x00`: `frame_stride: u32`
//!   - `+0x04..+0x0B`: `vert_counts: [u8; 8]` (8 body-part vertex counts)
//!   - `+0x0C..+0x13`: `normal_counts: [u8; 8]` (8 body-part normal counts)
//!   - `+0x14..+0x1B`: `tri_counts: [u8; 8]` (8 body-part triangle counts)
//!   - `+0x1C`: `tris_ptr: u32` (ROM pointer to `sum(tri_counts) * 8`-byte triangle array)
//! - **Exact Frame-Stride Invariant** (from `FUN_08022714`):
//!   ```text
//!   frame_stride == 4
//!                 + sum(((vert_counts[i] + 3) >> 2) * 12)
//!                 + sum(((normal_counts[i] + 1) >> 1) * 4)
//!   ```
//! - **Frame Record** (`frame_stride` bytes each):
//!   - `+0x00..+0x03`: 3-byte root/bounds offset `[x, y, z]` + 1-byte alignment pad `0x00`.
//!   - Followed by 8 body-part packed vertex blocks (`i8` triples, padded to multiples of 4 verts)
//!     and 8 body-part packed normal blocks (2 bytes per normal, padded to multiples of 2 normals).

#![forbid(unsafe_code)]

use formatkit_core::{u16_at, u32_at, Error, Result};

use super::{DetectedFormatExtent, FORMAT_ID_VV_3D_ANIM_BANK};
use crate::{HEADER_SIZE, ROM_BUS_BASE};

/// Size of the 32-byte `Vv3dModelHeader`.
pub const MODEL_HEADER_SIZE: usize = 32;

/// Number of articulated body parts in a VV 3D model.
pub const PART_COUNT: usize = 8;

/// Size of one triangle record `[v0, v1, v2, n0, n1, n2, color, flags]` in bytes.
pub const TRI_RECORD_SIZE: usize = 8;

/// Minimum frame stride in bytes.
const MIN_FRAME_STRIDE: usize = 64;

/// Maximum frame stride in bytes.
const MAX_FRAME_STRIDE: usize = 4096;

/// Minimum animation frames in a verified vertex animation bank.
const MIN_BANK_FRAMES: usize = 16;

/// Parsed 32-byte Vicarious Visions 3D model header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Vv3dModelHeader {
    /// Byte stride of one vertex+normal animation frame.
    pub frame_stride: u32,
    /// Per-part vertex counts (8 parts).
    pub vert_counts: [u8; PART_COUNT],
    /// Per-part normal counts (8 parts).
    pub normal_counts: [u8; PART_COUNT],
    /// Per-part triangle counts (8 parts).
    pub tri_counts: [u8; PART_COUNT],
    /// GBA ROM bus pointer to the contiguous triangle array.
    pub tris_ptr: u32,
}

impl Vv3dModelHeader {
    /// Compute the exact frame stride dictated by `FUN_08022714`.
    #[must_use]
    pub fn expected_frame_stride(&self) -> u32 {
        let mut stride: u32 = 4;
        for &vc in &self.vert_counts {
            stride += ((u32::from(vc) + 3) >> 2) * 12;
        }
        for &nc in &self.normal_counts {
            stride += ((u32::from(nc) + 1) >> 1) * 4;
        }
        stride
    }

    /// Total triangle count across all 8 body parts.
    #[must_use]
    pub fn total_tris(&self) -> usize {
        self.tri_counts.iter().map(|&c| usize::from(c)).sum()
    }

    /// Total vertex count across all 8 body parts.
    #[must_use]
    pub fn total_verts(&self) -> usize {
        self.vert_counts.iter().map(|&c| usize::from(c)).sum()
    }

    /// Parse and structurally verify a 32-byte `Vv3dModelHeader`.
    pub fn parse(data: &[u8]) -> Result<Self> {
        if data.len() < MODEL_HEADER_SIZE {
            return Err(Error::Truncated {
                offset: 0,
                needed: MODEL_HEADER_SIZE,
                available: data.len(),
            });
        }
        let frame_stride = u32_at(data, 0)?;
        let mut vert_counts = [0u8; PART_COUNT];
        let mut normal_counts = [0u8; PART_COUNT];
        let mut tri_counts = [0u8; PART_COUNT];
        vert_counts.copy_from_slice(&data[4..12]);
        normal_counts.copy_from_slice(&data[12..20]);
        tri_counts.copy_from_slice(&data[20..28]);
        let tris_ptr = u32_at(data, 28)?;

        let hdr = Self {
            frame_stride,
            vert_counts,
            normal_counts,
            tri_counts,
            tris_ptr,
        };
        if !(MIN_FRAME_STRIDE as u32..=MAX_FRAME_STRIDE as u32).contains(&frame_stride)
            || !frame_stride.is_multiple_of(4)
            || hdr.expected_frame_stride() != frame_stride
            || hdr.total_verts() < 8
            || hdr.total_tris() < 4
        {
            return Err(Error::InvalidField {
                what: "vv_3d_model_frame_stride",
                value: u64::from(frame_stride),
            });
        }
        Ok(hdr)
    }

    /// Verify all triangle vertex/normal indices for all 8 body parts.
    pub fn verify_tris(&self, tris_slice: &[u8]) -> bool {
        let total_bytes = self.total_tris() * TRI_RECORD_SIZE;
        if tris_slice.len() < total_bytes {
            return false;
        }
        let mut off = 0usize;
        for part in 0..PART_COUNT {
            let vc = self.vert_counts[part];
            let nc = self.normal_counts[part];
            let tc = usize::from(self.tri_counts[part]);
            for _ in 0..tc {
                let rec = &tris_slice[off..off + TRI_RECORD_SIZE];
                if rec[0] >= vc
                    || rec[1] >= vc
                    || rec[2] >= vc
                    || rec[3] >= nc
                    || rec[4] >= nc
                    || rec[5] >= nc
                {
                    return false;
                }
                off += TRI_RECORD_SIZE;
            }
        }
        true
    }
}

/// Validate a standalone `studio.vv-3d-anim-bank` slice (either the metadata+tris block
/// or the vertex+normal animation frame bank).
pub fn validate(slice: &[u8]) -> std::result::Result<(), String> {
    if slice.len() < MODEL_HEADER_SIZE {
        return Err(format!("vv_3d_anim_bank slice too short: {}", slice.len()));
    }

    // Case 1: Metadata block (Vv3dModelHeader + clip table + frame map + triangle table).
    if let Ok(hdr) = Vv3dModelHeader::parse(slice) {
        let tris_bytes = hdr.total_tris() * TRI_RECORD_SIZE;
        if slice.len() >= MODEL_HEADER_SIZE + tris_bytes {
            let tris_start = slice.len() - tris_bytes;
            if hdr.verify_tris(&slice[tris_start..]) {
                return Ok(());
            }
        }
    }

    // Case 2: Contiguous vertex+normal animation frame bank (n_frames * frame_stride bytes,
    // where every frame has byte[3] == 0x00 alignment pad).
    if slice.len() >= MIN_FRAME_STRIDE * MIN_BANK_FRAMES && slice.len().is_multiple_of(4) {
        for stride in (MIN_FRAME_STRIDE..=MAX_FRAME_STRIDE).step_by(4) {
            if !slice.len().is_multiple_of(stride) {
                continue;
            }
            let n_frames = slice.len() / stride;
            if n_frames < MIN_BANK_FRAMES {
                continue;
            }
            if (0..n_frames).all(|i| slice[i * stride + 3] == 0) {
                return Ok(());
            }
        }
    }

    Err("invalid vv_3d_anim_bank slice (neither verified metadata block nor frame bank)".into())
}

/// Scan a GBA ROM image for verified Vicarious Visions 3D model + vertex animation frame banks.
pub fn scan_vv_3d_anim_banks(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut out = Vec::new();
    if rom.len() < HEADER_SIZE + MODEL_HEADER_SIZE + 64 {
        return out;
    }

    let rom_end_bus = ROM_BUS_BASE + rom.len() as u32;
    let min_bus = ROM_BUS_BASE + HEADER_SIZE as u32;

    // Look for 4-word literal-pool quads `[model_hdr_ptr, frames_bank_ptr, clip_table_ptr, frame_map_ptr]`
    // where `clip_table_ptr == model_hdr_ptr + 32` and `model_hdr` + `tris` + `frame_map` + `frames_bank`
    // all cross-verify with 0 ambiguity.
    let mut seen_models: Vec<usize> = Vec::new();
    let mut seen_banks: Vec<usize> = Vec::new();

    let mut off = HEADER_SIZE & !3;
    while off + 16 <= rom.len() {
        let p0 = match u32_at(rom, off) {
            Ok(v) => v,
            Err(_) => {
                off += 4;
                continue;
            }
        };
        let p1 = u32_at(rom, off + 4).unwrap_or(0);
        let p2 = u32_at(rom, off + 8).unwrap_or(0);
        let p3 = u32_at(rom, off + 12).unwrap_or(0);

        if p0 >= min_bus
            && p0 < rom_end_bus
            && (p0 & 3) == 0
            && p1 >= min_bus
            && p1 < rom_end_bus
            && (p1 & 3) == 0
            && p2 == p0.wrapping_add(MODEL_HEADER_SIZE as u32)
            && p3 > p2
            && p3 < rom_end_bus
            && (p3 & 3) == 0
        {
            let hdr_off = (p0 - ROM_BUS_BASE) as usize;
            let bank_off = (p1 - ROM_BUS_BASE) as usize;
            let clip_off = (p2 - ROM_BUS_BASE) as usize;
            let map_off = (p3 - ROM_BUS_BASE) as usize;

            if let Ok(hdr) = Vv3dModelHeader::parse(&rom[hdr_off..]) {
                let tris_ptr = hdr.tris_ptr;
                if tris_ptr > p3 && tris_ptr < rom_end_bus && (tris_ptr & 3) == 0 {
                    let tris_off = (tris_ptr - ROM_BUS_BASE) as usize;
                    let tris_bytes = hdr.total_tris() * TRI_RECORD_SIZE;
                    let map_bytes = tris_off - map_off;
                    let clip_bytes = map_off - clip_off;

                    if tris_off + tris_bytes <= rom.len()
                        && clip_bytes >= 4
                        && clip_bytes.is_multiple_of(4)
                        && map_bytes >= 2
                        && map_bytes.is_multiple_of(2)
                        && hdr.verify_tris(&rom[tris_off..tris_off + tris_bytes])
                    {
                        let map_len = map_bytes / 2;
                        // Verify clip table entries reference valid ranges inside frame_map.
                        let mut max_clip_end = 0usize;
                        let mut non_empty_clips = 0usize;
                        let mut clips_ok = true;
                        let mut cpos = clip_off;
                        while cpos < map_off {
                            let s = u16_at(rom, cpos).unwrap_or(u16::MAX) as usize;
                            let c = u16_at(rom, cpos + 2).unwrap_or(u16::MAX) as usize;
                            if s == 0 && c == 0 {
                                cpos += 4;
                                continue;
                            }
                            if c == 0 || s + c > map_len {
                                clips_ok = false;
                                break;
                            }
                            non_empty_clips += 1;
                            if s + c > max_clip_end {
                                max_clip_end = s + c;
                            }
                            cpos += 4;
                        }

                        if clips_ok && non_empty_clips > 0 && max_clip_end == map_len {
                            let mut max_frame_idx = 0usize;
                            for i in 0..map_len {
                                let idx = u16_at(rom, map_off + i * 2).unwrap_or(0) as usize;
                                if idx > max_frame_idx {
                                    max_frame_idx = idx;
                                }
                            }
                            let n_frames = max_frame_idx + 1;
                            let stride = hdr.frame_stride as usize;
                            let bank_size = n_frames.saturating_mul(stride);

                            if n_frames >= MIN_BANK_FRAMES
                                && bank_off + bank_size <= rom.len()
                                && (0..n_frames).all(|i| rom[bank_off + i * stride + 3] == 0)
                            {
                                if !seen_banks.contains(&bank_off) {
                                    seen_banks.push(bank_off);
                                    out.push(DetectedFormatExtent {
                                        offset: bank_off,
                                        size: bank_size,
                                        format_id: FORMAT_ID_VV_3D_ANIM_BANK,
                                        subkind: "vv_3d_anim_frames",
                                    });
                                }
                                let meta_size = (tris_off + tris_bytes) - hdr_off;
                                if !seen_models.contains(&hdr_off) {
                                    seen_models.push(hdr_off);
                                    out.push(DetectedFormatExtent {
                                        offset: hdr_off,
                                        size: meta_size,
                                        format_id: FORMAT_ID_VV_3D_ANIM_BANK,
                                        subkind: "vv_3d_model_meta",
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }
        off += 4;
    }

    out.sort_by_key(|e| e.offset);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_and_validates_synthetic_vv_3d_anim_bank() {
        let mut rom = vec![0u8; 0x200];
        let vc = [8u8, 4, 0, 0, 0, 0, 0, 0];
        let nc = [8u8, 4, 0, 0, 0, 0, 0, 0];
        let tc = [4u8, 2, 0, 0, 0, 0, 0, 0];
        // stride = 4 + (2+1)*12 + (4+2)*4 = 4 + 36 + 24 = 64
        let stride = 64usize;
        let n_frames = 20usize;

        let bank_off = rom.len();
        for f in 0..n_frames {
            let mut frame = vec![0x55u8; stride];
            frame[0] = f as u8;
            frame[1] = 1;
            frame[2] = 2;
            frame[3] = 0; // alignment pad
            rom.extend_from_slice(&frame);
        }

        let hdr_off = rom.len();
        let clip_off = hdr_off + MODEL_HEADER_SIZE;
        let map_off = clip_off + 8; // 2 clips
        let tris_off = map_off + n_frames * 2;
        let tris_ptr = ROM_BUS_BASE + tris_off as u32;

        // Write Vv3dModelHeader
        rom.extend_from_slice(&(stride as u32).to_le_bytes());
        rom.extend_from_slice(&vc);
        rom.extend_from_slice(&nc);
        rom.extend_from_slice(&tc);
        rom.extend_from_slice(&tris_ptr.to_le_bytes());

        // Write 2 clips covering 0..20
        rom.extend_from_slice(&0u16.to_le_bytes());
        rom.extend_from_slice(&10u16.to_le_bytes());
        rom.extend_from_slice(&10u16.to_le_bytes());
        rom.extend_from_slice(&10u16.to_le_bytes());

        // Write frame_map 0..20
        for f in 0..n_frames {
            rom.extend_from_slice(&(f as u16).to_le_bytes());
        }

        // Write 6 valid triangles (4 for part 0, 2 for part 1)
        for _ in 0..4 {
            rom.extend_from_slice(&[0, 1, 2, 0, 1, 2, 0x8b, 0]);
        }
        for _ in 0..2 {
            rom.extend_from_slice(&[0, 1, 2, 0, 1, 2, 0x8b, 0]);
        }

        // Write literal pool quad at 0x100
        let quad = [
            ROM_BUS_BASE + hdr_off as u32,
            ROM_BUS_BASE + bank_off as u32,
            ROM_BUS_BASE + clip_off as u32,
            ROM_BUS_BASE + map_off as u32,
        ];
        for (i, w) in quad.iter().enumerate() {
            rom[0x100 + i * 4..0x104 + i * 4].copy_from_slice(&w.to_le_bytes());
        }

        let hits = scan_vv_3d_anim_banks(&rom);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].offset, bank_off);
        assert_eq!(hits[0].size, n_frames * stride);
        assert_eq!(hits[1].offset, hdr_off);
        assert_eq!(hits[1].size, (tris_off + 6 * 8) - hdr_off);

        for h in &hits {
            assert!(validate(&rom[h.offset..h.offset + h.size]).is_ok());
        }
    }

    #[test]
    fn zero_fp_on_random_and_zeros() {
        let zeros = vec![0u8; 8192];
        assert!(scan_vv_3d_anim_banks(&zeros).is_empty());
        let mut prng = vec![0u8; 8192];
        let mut x = 0xDEAD_BEEFu32;
        for b in &mut prng {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            *b = (x & 0xFF) as u8;
        }
        assert!(scan_vv_3d_anim_banks(&prng).is_empty());
    }
}
