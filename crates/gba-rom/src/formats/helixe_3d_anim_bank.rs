//! Helixe Studios 3D Character Model + Vertex Animation Clip Bank parser, validator,
//! and 0%-FP ROM scanner (`studio.helixe-3d-anim-bank`).
//!
//! ## Clean-Room Verification
//! Verified from *Star Wars Episode II: The New Droid Army* (`A2WE-r0-9db114eb85b8286f`,
//! Helixe Studios):
//! - `36` contiguous 3D character models spanning `0x008D028..0x030B3D4` (`2.436 MiB`).
//! - Each model consists of:
//!   1. `N` contiguous animation clips starting at `first_clip_off`, where each clip begins
//!      with `[frame_count: u8, flags: u8, 0x00, 0x00]` followed by `frame_count` fixed-stride
//!      vertex+normal animation frames of exact byte stride:
//!      ```text
//!      stride = 4 + align4(n_verts * 3) + align4(n_tris * 2)
//!      ```
//!   2. The mesh triangle/face block immediately following the last clip at `mesh_off`
//!      (`last_clip.end == mesh_off`), extending up to `header_off`.
//!   3. The `Helixe3dModelHeader` at `header_off`:
//!      - `+0x00`: `mesh_ptr: u32` (`0x0800_0000 + mesh_off`)
//!      - `+0x04`: `n_verts: u16` (`4..=512`)
//!      - `+0x06`: `n_tris: u16` (`4..=512`)
//!      - `+0x08`: `flags: u16`
//!      - `+0x0A`: `sub_count: u16`
//!      - `+0x0C`: `aux_ptr_a: u32` (ROM pointer to material/texture metadata)
//!      - `+0x10`: `aux_ptr_b: u32` (ROM pointer to material/texture metadata)
//!      - `+0x14..`: nullable `u32` clip pointer table (`clip_ptrs[..]`, up to `128` slots),
//!        where every unique non-null clip packs strictly contiguously from `first_clip_off`
//!        to `mesh_off`.

#![forbid(unsafe_code)]

use formatkit_core::{u16_at, u32_at};

use super::{DetectedFormatExtent, FORMAT_ID_HELIXE_3D_ANIM_BANK};
use crate::{HEADER_SIZE, ROM_BUS_BASE};

/// Fixed prefix size of `Helixe3dModelHeader` before the `clip_ptrs` array (`20` bytes).
pub const HELIXE_3D_HEADER_PREFIX_LEN: usize = 0x14;

/// Maximum clip pointer slots scanned per model header.
const MAX_CLIP_SLOTS: usize = 128;

/// Maximum consecutive null slots inside a sparse clip pointer table.
const MAX_NULL_RUN: usize = 16;

/// Maximum byte span between `mesh_off` and `header_off` (`128 KiB`).
const MAX_MESH_SPAN: usize = 0x0002_0000;

/// Compute the exact per-frame byte stride for a Helixe 3D model.
#[must_use]
pub const fn helixe_3d_frame_stride(n_verts: u16, n_tris: u16) -> usize {
    let v_bytes = ((n_verts as usize) * 3 + 3) & !3;
    let t_bytes = ((n_tris as usize) * 2 + 3) & !3;
    4 + v_bytes + t_bytes
}

/// Validate a standalone `studio.helixe-3d-anim-bank` slice (`rom[first_clip_off..tbl_end]`).
pub fn validate(slice: &[u8]) -> Result<(), String> {
    if slice.len() < HELIXE_3D_HEADER_PREFIX_LEN + 8 || !slice.len().is_multiple_of(4) {
        return Err(format!("helixe_3d slice invalid len {}", slice.len()));
    }
    // Locate the `Helixe3dModelHeader` near the tail of `slice` (`header_off = slice.len() - 0x14 - slots * 4`).
    let min_hdr = slice
        .len()
        .saturating_sub(HELIXE_3D_HEADER_PREFIX_LEN + MAX_CLIP_SLOTS * 4);
    let max_hdr = slice.len() - HELIXE_3D_HEADER_PREFIX_LEN - 4;
    let mut hdr_rel = max_hdr;
    loop {
        if let Ok(mesh_ptr) = u32_at(slice, hdr_rel) {
            if mesh_ptr >= ROM_BUS_BASE {
                let nv = u16_at(slice, hdr_rel + 4).unwrap_or(0);
                let nt = u16_at(slice, hdr_rel + 6).unwrap_or(0);
                let pa = u32_at(slice, hdr_rel + 12).unwrap_or(0);
                let pb = u32_at(slice, hdr_rel + 16).unwrap_or(0);
                if (4..=512).contains(&nv)
                    && (4..=512).contains(&nt)
                    && pa >= ROM_BUS_BASE
                    && pb >= ROM_BUS_BASE
                {
                    let stride = helixe_3d_frame_stride(nv, nt);
                    let mut clip_ptrs: Vec<u32> = Vec::new();
                    let mut pos = hdr_rel + HELIXE_3D_HEADER_PREFIX_LEN;
                    let mut ptrs_ok = true;
                    while pos + 4 <= slice.len() {
                        let v = u32_at(slice, pos).unwrap_or(0);
                        if v != 0 {
                            if v < ROM_BUS_BASE || v >= mesh_ptr {
                                ptrs_ok = false;
                                break;
                            }
                            clip_ptrs.push(v);
                        }
                        pos += 4;
                    }
                    if ptrs_ok && clip_ptrs.len() >= 2 {
                        clip_ptrs.sort_unstable();
                        clip_ptrs.dedup();
                        let base_bus = clip_ptrs[0];
                        let mesh_rel = (mesh_ptr - base_bus) as usize;
                        if mesh_rel < hdr_rel && hdr_rel - mesh_rel <= MAX_MESH_SPAN {
                            let mut contiguous = true;
                            for i in 0..clip_ptrs.len() {
                                let co = (clip_ptrs[i] - base_bus) as usize;
                                if co + 4 > mesh_rel {
                                    contiguous = false;
                                    break;
                                }
                                let cnt = usize::from(slice[co]);
                                if cnt == 0 || slice[co + 2] != 0 || slice[co + 3] != 0 {
                                    contiguous = false;
                                    break;
                                }
                                let next_off = co.saturating_add(4).saturating_add(cnt * stride);
                                let expected_next = if i + 1 < clip_ptrs.len() {
                                    (clip_ptrs[i + 1] - base_bus) as usize
                                } else {
                                    mesh_rel
                                };
                                if next_off != expected_next {
                                    contiguous = false;
                                    break;
                                }
                            }
                            if contiguous {
                                return Ok(());
                            }
                        }
                    }
                }
            }
        }
        if hdr_rel < min_hdr + 4 {
            break;
        }
        hdr_rel -= 4;
    }

    Err("helixe_3d_anim_bank header/clip-packing verification failed".to_string())
}

/// Scan a GBA ROM for Helixe Studios 3D Character Model + Vertex Animation Clip Banks.
#[must_use]
pub fn scan_helixe_3d_anim_banks(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    if rom.len() < HEADER_SIZE + 0x100 {
        return Vec::new();
    }
    let rom_end_bus = ROM_BUS_BASE + rom.len() as u32;
    let mut found: Vec<DetectedFormatExtent> = Vec::new();

    let mut off = HEADER_SIZE;
    let scan_end = rom.len().saturating_sub(HELIXE_3D_HEADER_PREFIX_LEN + 8);
    while off <= scan_end {
        let mesh_ptr = u32_at(rom, off).unwrap_or(0);
        let hdr_bus = ROM_BUS_BASE + off as u32;
        if mesh_ptr >= ROM_BUS_BASE + HEADER_SIZE as u32 && mesh_ptr < hdr_bus {
            let mesh_off = (mesh_ptr - ROM_BUS_BASE) as usize;
            if off - mesh_off <= MAX_MESH_SPAN {
                let nv = u16_at(rom, off + 4).unwrap_or(0);
                let nt = u16_at(rom, off + 6).unwrap_or(0);
                let pa = u32_at(rom, off + 12).unwrap_or(0);
                let pb = u32_at(rom, off + 16).unwrap_or(0);
                if (4..=512).contains(&nv)
                    && (4..=512).contains(&nt)
                    && pa >= ROM_BUS_BASE
                    && pa < rom_end_bus
                    && pb >= ROM_BUS_BASE
                    && pb < rom_end_bus
                {
                    let stride = helixe_3d_frame_stride(nv, nt);
                    let mut clips: Vec<(usize, usize)> = Vec::new();
                    let mut pos = off + HELIXE_3D_HEADER_PREFIX_LEN;
                    let mut null_run = 0usize;
                    let mut last_nonnull_end = pos;

                    while pos + 4 <= rom.len()
                        && (pos - (off + HELIXE_3D_HEADER_PREFIX_LEN)) / 4 < MAX_CLIP_SLOTS
                    {
                        let v = u32_at(rom, pos).unwrap_or(0);
                        if v == 0 {
                            null_run += 1;
                            if null_run > MAX_NULL_RUN {
                                break;
                            }
                            pos += 4;
                            continue;
                        }
                        if v < ROM_BUS_BASE + HEADER_SIZE as u32 || v >= mesh_ptr {
                            break;
                        }
                        let co = (v - ROM_BUS_BASE) as usize;
                        if co + 4 > mesh_off {
                            break;
                        }
                        let cnt = usize::from(rom[co]);
                        if cnt == 0 || rom[co + 2] != 0 || rom[co + 3] != 0 {
                            break;
                        }
                        clips.push((co, cnt));
                        null_run = 0;
                        pos += 4;
                        last_nonnull_end = pos;
                    }

                    if clips.len() >= 2 {
                        clips.sort_unstable();
                        clips.dedup();
                        if clips.len() >= 2 {
                            let mut ok = true;
                            for i in 0..clips.len() {
                                let (co, cnt) = clips[i];
                                let next_end = co.saturating_add(4).saturating_add(cnt * stride);
                                let expected = if i + 1 < clips.len() {
                                    clips[i + 1].0
                                } else {
                                    mesh_off
                                };
                                if next_end != expected {
                                    ok = false;
                                    break;
                                }
                            }
                            if ok {
                                let start = clips[0].0;
                                let size = last_nonnull_end - start;
                                found.push(DetectedFormatExtent {
                                    offset: start,
                                    size,
                                    format_id: FORMAT_ID_HELIXE_3D_ANIM_BANK,
                                    subkind: "helixe_3d_model",
                                });
                                off = last_nonnull_end;
                                continue;
                            }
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
    use super::*;

    #[test]
    fn scans_and_validates_synthetic_helixe_3d_model() {
        let nv: u16 = 16;
        let nt: u16 = 20;
        let stride = helixe_3d_frame_stride(nv, nt);
        assert_eq!(stride, 4 + 48 + 40);

        let mut rom = vec![0u8; 0x2000];
        let clip0 = 0x200usize;
        let clip1 = clip0 + 4 + 3 * stride;
        let mesh_off = clip1 + 4 + 2 * stride;
        let hdr_off = mesh_off + 64;

        rom[clip0] = 3;
        rom[clip0 + 1] = 1;
        rom[clip1] = 2;
        rom[clip1 + 1] = 1;

        rom[hdr_off..hdr_off + 4].copy_from_slice(&(ROM_BUS_BASE + mesh_off as u32).to_le_bytes());
        rom[hdr_off + 4..hdr_off + 6].copy_from_slice(&nv.to_le_bytes());
        rom[hdr_off + 6..hdr_off + 8].copy_from_slice(&nt.to_le_bytes());
        rom[hdr_off + 8..hdr_off + 10].copy_from_slice(&8u16.to_le_bytes());
        rom[hdr_off + 10..hdr_off + 12].copy_from_slice(&1u16.to_le_bytes());
        rom[hdr_off + 12..hdr_off + 16].copy_from_slice(&(ROM_BUS_BASE + 0x100).to_le_bytes());
        rom[hdr_off + 16..hdr_off + 20].copy_from_slice(&(ROM_BUS_BASE + 0x104).to_le_bytes());
        rom[hdr_off + 20..hdr_off + 24]
            .copy_from_slice(&(ROM_BUS_BASE + clip0 as u32).to_le_bytes());
        rom[hdr_off + 24..hdr_off + 28].copy_from_slice(&0u32.to_le_bytes()); // sparse null slot
        rom[hdr_off + 28..hdr_off + 32]
            .copy_from_slice(&(ROM_BUS_BASE + clip1 as u32).to_le_bytes());

        let found = scan_helixe_3d_anim_banks(&rom);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].offset, clip0);
        assert_eq!(found[0].size, (hdr_off + 32) - clip0);
        validate(&rom[found[0].offset..found[0].offset + found[0].size]).expect("validate");
    }
}
