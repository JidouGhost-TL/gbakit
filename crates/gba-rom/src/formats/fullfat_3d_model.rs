//! Full Fat GBA 3D vertex-animated model container parser, validator, symmetric writer,
//! and ROM scanner (`studio.fullfat-3d-model`).
//!
//! Verified across Full Fat's 3D extreme-sports GBA engine:
//! - *Dave Mirra Freestyle BMX 3* (`AB3E`, 3 models, `1.52 MiB`, `vert_stride = 10`)
//! - *Backyard Skateboarding 2006* (`BS6E`, 1 model, `1.03 MiB`, `vert_stride = 5`)
//! - *Aggressive Inline* (`AILE`, 2 models, `0.75 MiB`, `vert_stride = 16`)
//! - *Freekstyle* (`BFSE`, 1 model, `0.55 MiB`, `vert_stride = 10`)
//!
//! ## Binary Layout (little-endian)
//! - Header (`0x38` = 56 bytes):
//!   - `+0x00`: `frames_offset: u32` — byte offset to keyframe vertex array
//!   - `+0x04`: `num_verts: u16` (`4..=4096`)
//!   - `+0x06`: `num_tris: u16` (`1..=8192`)
//!   - `+0x08`: `base_verts_offset: u32` (always `0x38`)
//!   - `+0x0C`: `tris_offset: u32` (`0x38 + num_verts * vert_stride`)
//!   - `+0x10`: `total_size: u32` (`groups_offset + num_groups * 4`)
//!   - `+0x14`: `anims_offset: u32` (`frames_offset + num_frames * num_verts * vert_stride`)
//!   - `+0x18`: `num_frames: u16` (`1..=16384`)
//!   - `+0x1A`: `num_anims: u16` (`1..=4096`)
//!   - `+0x1C`: `groups_offset: u32` (`anims_offset + num_anims * 8`)
//!   - `+0x20`: `num_groups: u32` (`1..=512`)
//!   - `+0x24..+0x38`: `reserved: [u8; 20]` (all zeros)
//! - Sections (strictly contiguous in order):
//!   1. `base_verts` (`num_verts * vert_stride` bytes, `vert_stride in {4, 5, 6, 8, 10, 12, 16}`)
//!   2. `tris` (`num_tris * 8` bytes)
//!   3. `frames` (`num_frames * num_verts * vert_stride` bytes)
//!   4. `anims` (`num_anims * 8` bytes: `(start_frame: u16, frame_count: u16, speed: u16, flags: u16)`
//!      strictly partitioning `0..num_frames`)
//!   5. `groups` (`num_groups * 4` bytes: `(start_tri: u16, tri_count: u16)`
//!      strictly partitioning `0..num_tris`)

#![forbid(unsafe_code)]

use formatkit_core::{u16_at, u32_at, Error, Result};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_FULLFAT_3D_MODEL};
use crate::HEADER_SIZE;

/// Fixed 56-byte Full Fat 3D model header size.
pub const FULLFAT_3D_HEADER_LEN: usize = 0x38;
/// Byte size of one triangle record.
pub const FULLFAT_3D_TRI_LEN: usize = 8;
/// Byte size of one animation sequence descriptor.
pub const FULLFAT_3D_ANIM_LEN: usize = 8;
/// Byte size of one triangle group descriptor.
pub const FULLFAT_3D_GROUP_LEN: usize = 4;

const MIN_VERTS: usize = 4;
const MAX_VERTS: usize = 4096;
const MIN_TRIS: usize = 1;
const MAX_TRIS: usize = 8192;
const MIN_FRAMES: usize = 1;
const MAX_FRAMES: usize = 16_384;
const MIN_ANIMS: usize = 1;
const MAX_ANIMS: usize = 4096;
const MIN_GROUPS: usize = 1;
const MAX_GROUPS: usize = 512;
const MAX_MODEL_SIZE: usize = 4 * 1024 * 1024;

#[inline]
const fn is_valid_vert_stride(stride: usize) -> bool {
    matches!(stride, 4 | 5 | 6 | 8 | 10 | 12 | 16)
}

/// Parsed 56-byte Full Fat 3D model header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FullFat3dHeader {
    /// Byte offset from model start to keyframe vertex array.
    pub frames_offset: u32,
    /// Number of vertices per frame.
    pub num_verts: u16,
    /// Number of triangles in the mesh.
    pub num_tris: u16,
    /// Byte offset to base pose vertices (always `0x38`).
    pub base_verts_offset: u32,
    /// Byte offset to triangle records.
    pub tris_offset: u32,
    /// Total model container size in bytes.
    pub total_size: u32,
    /// Byte offset to animation sequence table.
    pub anims_offset: u32,
    /// Total number of animation frames.
    pub num_frames: u16,
    /// Number of animation sequences.
    pub num_anims: u16,
    /// Byte offset to triangle group table.
    pub groups_offset: u32,
    /// Number of triangle groups.
    pub num_groups: u32,
    /// Derived per-vertex byte stride (`4, 5, 6, 8, 10, 12, or 16`).
    pub vert_stride: usize,
}

/// One 8-byte animation sequence entry in a Full Fat 3D model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FullFat3dAnim {
    /// First frame index in `0..num_frames`.
    pub start_frame: u16,
    /// Number of frames in this sequence (`>= 1`).
    pub frame_count: u16,
    /// Playback speed / timing parameter.
    pub speed: u16,
    /// Loop / interpolation flags.
    pub flags: u16,
}

/// One 4-byte triangle group entry in a Full Fat 3D model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FullFat3dGroup {
    /// First triangle index in `0..num_tris`.
    pub start_tri: u16,
    /// Number of triangles in this group (`>= 1`).
    pub tri_count: u16,
}

/// Parsed Full Fat 3D vertex-animated model container (`studio.fullfat-3d-model`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FullFat3dModel {
    /// Parsed 56-byte header.
    pub header: FullFat3dHeader,
    /// Parsed animation sequence table.
    pub anims: Vec<FullFat3dAnim>,
    /// Parsed triangle group table.
    pub groups: Vec<FullFat3dGroup>,
    /// Exact verbatim container bytes (`0..consumed_end`) for byte-identical repacking.
    pub raw: Vec<u8>,
    /// Exact consumed byte length.
    pub consumed_end: usize,
}

impl FullFat3dModel {
    /// Exact consumed byte length of this model container.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Serialize this model container back to its exact original bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Strictly parse and validate a 56-byte Full Fat 3D model header at `data[0..0x38]`.
pub fn parse_fullfat_3d_header(data: &[u8]) -> Result<FullFat3dHeader> {
    if data.len() < FULLFAT_3D_HEADER_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: FULLFAT_3D_HEADER_LEN,
            available: data.len(),
        });
    }

    let base_verts_offset = u32_at(data, 0x08)?;
    if base_verts_offset as usize != FULLFAT_3D_HEADER_LEN {
        return Err(Error::InvalidField {
            what: "fullfat_3d_base_verts_offset",
            value: u64::from(base_verts_offset),
        });
    }
    if data[0x24..FULLFAT_3D_HEADER_LEN].iter().any(|&b| b != 0) {
        return Err(Error::InvalidField {
            what: "fullfat_3d_reserved_nonzero",
            value: 1,
        });
    }

    let frames_offset = u32_at(data, 0x00)?;
    let num_verts = u16_at(data, 0x04)?;
    let num_tris = u16_at(data, 0x06)?;
    let tris_offset = u32_at(data, 0x0C)?;
    let total_size = u32_at(data, 0x10)?;
    let anims_offset = u32_at(data, 0x14)?;
    let num_frames = u16_at(data, 0x18)?;
    let num_anims = u16_at(data, 0x1A)?;
    let groups_offset = u32_at(data, 0x1C)?;
    let num_groups = u32_at(data, 0x20)?;

    let nv = usize::from(num_verts);
    let nt = usize::from(num_tris);
    let nf = usize::from(num_frames);
    let na = usize::from(num_anims);
    let ng = num_groups as usize;

    if !(MIN_VERTS..=MAX_VERTS).contains(&nv)
        || !(MIN_TRIS..=MAX_TRIS).contains(&nt)
        || !(MIN_FRAMES..=MAX_FRAMES).contains(&nf)
        || !(MIN_ANIMS..=MAX_ANIMS).contains(&na)
        || !(MIN_GROUPS..=MAX_GROUPS).contains(&ng)
    {
        return Err(Error::InvalidField {
            what: "fullfat_3d_counts",
            value: u64::from(num_verts),
        });
    }

    let tris_off = tris_offset as usize;
    if tris_off <= FULLFAT_3D_HEADER_LEN || !(tris_off - FULLFAT_3D_HEADER_LEN).is_multiple_of(nv) {
        return Err(Error::InvalidField {
            what: "fullfat_3d_tris_offset",
            value: u64::from(tris_offset),
        });
    }
    let vert_stride = (tris_off - FULLFAT_3D_HEADER_LEN) / nv;
    if !is_valid_vert_stride(vert_stride) {
        return Err(Error::InvalidField {
            what: "fullfat_3d_vert_stride",
            value: vert_stride as u64,
        });
    }

    let exp_frames = tris_off
        .checked_add(nt.checked_mul(FULLFAT_3D_TRI_LEN).ok_or(Error::InvalidField {
            what: "fullfat_3d_tri_bytes",
            value: nt as u64,
        })?)
        .ok_or(Error::InvalidField {
            what: "fullfat_3d_frames_offset",
            value: u64::from(frames_offset),
        })?;
    let frame_bytes = nf
        .checked_mul(nv)
        .and_then(|v| v.checked_mul(vert_stride))
        .ok_or(Error::InvalidField {
            what: "fullfat_3d_frame_bytes",
            value: nf as u64,
        })?;
    let exp_anims = exp_frames.checked_add(frame_bytes).ok_or(Error::InvalidField {
        what: "fullfat_3d_anims_offset",
        value: u64::from(anims_offset),
    })?;
    let exp_groups = exp_anims
        .checked_add(na.checked_mul(FULLFAT_3D_ANIM_LEN).ok_or(Error::InvalidField {
            what: "fullfat_3d_anim_bytes",
            value: na as u64,
        })?)
        .ok_or(Error::InvalidField {
            what: "fullfat_3d_groups_offset",
            value: u64::from(groups_offset),
        })?;
    let exp_total = exp_groups
        .checked_add(ng.checked_mul(FULLFAT_3D_GROUP_LEN).ok_or(Error::InvalidField {
            what: "fullfat_3d_group_bytes",
            value: ng as u64,
        })?)
        .ok_or(Error::InvalidField {
            what: "fullfat_3d_total_size",
            value: u64::from(total_size),
        })?;

    if frames_offset as usize != exp_frames
        || anims_offset as usize != exp_anims
        || groups_offset as usize != exp_groups
        || total_size as usize != exp_total
        || exp_total > MAX_MODEL_SIZE
    {
        return Err(Error::InvalidField {
            what: "fullfat_3d_layout_mismatch",
            value: u64::from(total_size),
        });
    }

    Ok(FullFat3dHeader {
        frames_offset,
        num_verts,
        num_tris,
        base_verts_offset,
        tris_offset,
        total_size,
        anims_offset,
        num_frames,
        num_anims,
        groups_offset,
        num_groups,
        vert_stride,
    })
}

/// Parse and strictly validate a Full Fat 3D model container starting at `data[0]`.
pub fn parse_fullfat_3d_model(data: &[u8]) -> Result<FullFat3dModel> {
    let header = parse_fullfat_3d_header(data)?;
    let total = header.total_size as usize;
    if total > data.len() {
        return Err(Error::Truncated {
            offset: 0,
            needed: total,
            available: data.len(),
        });
    }

    // Validate animation sequence table strictly partitions 0..num_frames.
    let na = usize::from(header.num_anims);
    let mut anims = Vec::with_capacity(na);
    let mut expected_frame = 0usize;
    let anims_base = header.anims_offset as usize;
    for k in 0..na {
        let off = anims_base + k * FULLFAT_3D_ANIM_LEN;
        let start_frame = u16_at(data, off)?;
        let frame_count = u16_at(data, off + 2)?;
        let speed = u16_at(data, off + 4)?;
        let flags = u16_at(data, off + 6)?;
        if usize::from(start_frame) != expected_frame || frame_count == 0 {
            return Err(Error::InvalidField {
                what: "fullfat_3d_anim_partition",
                value: u64::from(start_frame),
            });
        }
        expected_frame += usize::from(frame_count);
        anims.push(FullFat3dAnim {
            start_frame,
            frame_count,
            speed,
            flags,
        });
    }
    if expected_frame != usize::from(header.num_frames) {
        return Err(Error::InvalidField {
            what: "fullfat_3d_anim_total_frames",
            value: expected_frame as u64,
        });
    }

    // Validate triangle group table strictly partitions 0..num_tris.
    let ng = header.num_groups as usize;
    let mut groups = Vec::with_capacity(ng);
    let mut expected_tri = 0usize;
    let groups_base = header.groups_offset as usize;
    for k in 0..ng {
        let off = groups_base + k * FULLFAT_3D_GROUP_LEN;
        let start_tri = u16_at(data, off)?;
        let tri_count = u16_at(data, off + 2)?;
        if usize::from(start_tri) != expected_tri || tri_count == 0 {
            return Err(Error::InvalidField {
                what: "fullfat_3d_group_partition",
                value: u64::from(start_tri),
            });
        }
        expected_tri += usize::from(tri_count);
        groups.push(FullFat3dGroup {
            start_tri,
            tri_count,
        });
    }
    if expected_tri != usize::from(header.num_tris) {
        return Err(Error::InvalidField {
            what: "fullfat_3d_group_total_tris",
            value: expected_tri as u64,
        });
    }

    Ok(FullFat3dModel {
        header,
        anims,
        groups,
        raw: data[..total].to_vec(),
        consumed_end: total,
    })
}

/// Validate a standalone `studio.fullfat-3d-model` slice.
pub fn validate(slice: &[u8]) -> std::result::Result<(), String> {
    let model = parse_fullfat_3d_model(slice).map_err(|e| e.to_string())?;
    if model.consumed_end != slice.len() {
        return Err(format!(
            "fullfat_3d_model consumed {} != slice len {}",
            model.consumed_end,
            slice.len()
        ));
    }
    Ok(())
}

/// Scan a GBA ROM image for verified Full Fat 3D vertex-animated model containers.
pub fn scan_fullfat_3d_models(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let n = rom.len();
    if n < HEADER_SIZE + FULLFAT_3D_HEADER_LEN {
        return Vec::new();
    }

    let mut found = Vec::new();
    let mut off = align_up_4(HEADER_SIZE);

    while off + FULLFAT_3D_HEADER_LEN <= n {
        // Fast pre-filter: base_verts_offset (+0x08) == 0x38 LE.
        if rom[off + 8] == 0x38
            && rom[off + 9] == 0
            && rom[off + 10] == 0
            && rom[off + 11] == 0
        {
            if let Ok(model) = parse_fullfat_3d_model(&rom[off..]) {
                let sz = model.consumed_end;
                found.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_FULLFAT_3D_MODEL,
                    subkind: "fullfat_3d_model",
                    offset: off,
                    size: sz,
                });
                off = align_up_4(off + sz);
                continue;
            }
        }
        off += 4;
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_synthetic_model(nv: u16, nt: u16, nf: u16, stride: usize) -> Vec<u8> {
        let base_off = FULLFAT_3D_HEADER_LEN;
        let tris_off = base_off + usize::from(nv) * stride;
        let frames_off = tris_off + usize::from(nt) * FULLFAT_3D_TRI_LEN;
        let anims_off = frames_off + usize::from(nf) * usize::from(nv) * stride;
        let groups_off = anims_off + 2 * FULLFAT_3D_ANIM_LEN;
        let total = groups_off + 2 * FULLFAT_3D_GROUP_LEN;

        let mut buf = vec![0u8; total];
        buf[0x00..0x04].copy_from_slice(&(frames_off as u32).to_le_bytes());
        buf[0x04..0x06].copy_from_slice(&nv.to_le_bytes());
        buf[0x06..0x08].copy_from_slice(&nt.to_le_bytes());
        buf[0x08..0x0C].copy_from_slice(&(base_off as u32).to_le_bytes());
        buf[0x0C..0x10].copy_from_slice(&(tris_off as u32).to_le_bytes());
        buf[0x10..0x14].copy_from_slice(&(total as u32).to_le_bytes());
        buf[0x14..0x18].copy_from_slice(&(anims_off as u32).to_le_bytes());
        buf[0x18..0x1A].copy_from_slice(&nf.to_le_bytes());
        buf[0x1A..0x1C].copy_from_slice(&2u16.to_le_bytes());
        buf[0x1C..0x20].copy_from_slice(&(groups_off as u32).to_le_bytes());
        buf[0x20..0x24].copy_from_slice(&2u32.to_le_bytes());

        // 2 anims partitioning 0..nf
        let half_f = nf / 2;
        buf[anims_off..anims_off + 2].copy_from_slice(&0u16.to_le_bytes());
        buf[anims_off + 2..anims_off + 4].copy_from_slice(&half_f.to_le_bytes());
        buf[anims_off + 4..anims_off + 6].copy_from_slice(&160u16.to_le_bytes());
        buf[anims_off + 6..anims_off + 8].copy_from_slice(&1u16.to_le_bytes());
        buf[anims_off + 8..anims_off + 10].copy_from_slice(&half_f.to_le_bytes());
        buf[anims_off + 10..anims_off + 12].copy_from_slice(&(nf - half_f).to_le_bytes());
        buf[anims_off + 12..anims_off + 14].copy_from_slice(&160u16.to_le_bytes());
        buf[anims_off + 14..anims_off + 16].copy_from_slice(&0xFFu16.to_le_bytes());

        // 2 groups partitioning 0..nt
        let half_t = nt / 2;
        buf[groups_off..groups_off + 2].copy_from_slice(&0u16.to_le_bytes());
        buf[groups_off + 2..groups_off + 4].copy_from_slice(&half_t.to_le_bytes());
        buf[groups_off + 4..groups_off + 6].copy_from_slice(&half_t.to_le_bytes());
        buf[groups_off + 6..groups_off + 8].copy_from_slice(&(nt - half_t).to_le_bytes());
        buf
    }

    #[test]
    fn parse_roundtrip_and_scan() {
        let model_bytes = build_synthetic_model(16, 20, 10, 5);
        assert!(validate(&model_bytes).is_ok());
        let parsed = parse_fullfat_3d_model(&model_bytes).expect("parse");
        assert_eq!(parsed.header.vert_stride, 5);
        assert_eq!(parsed.anims.len(), 2);
        assert_eq!(parsed.groups.len(), 2);
        assert_eq!(parsed.to_bytes().expect("to_bytes"), model_bytes);

        let mut rom = vec![0xFFu8; 0x2000];
        rom[0x400..0x400 + model_bytes.len()].copy_from_slice(&model_bytes);
        let hits = scan_fullfat_3d_models(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, 0x400);
        assert_eq!(hits[0].size, model_bytes.len());
    }

    #[test]
    fn zero_fp_on_random_noise() {
        let mut noise = vec![0u8; 64 * 1024];
        let mut x = 0x1234_5678u32;
        for b in &mut noise {
            x = x.wrapping_mul(1664525).wrapping_add(1013904223);
            *b = (x >> 24) as u8;
        }
        assert!(scan_fullfat_3d_models(&noise).is_empty());
    }
}
