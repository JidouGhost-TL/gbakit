//! Skyworks Technologies 1024×1024 Voxel Space Terrain + RGB555 Palette
//! (`studio.skyworks-voxel-terrain`).
//!
//! Verified against retail Skyworks 3D off-road GBA titles:
//! - *Quad Desert Fury* (`BQDE`, descriptor at `0x010F2C` -> `0x011B84`, `+1.801 MiB` net-new)
//! - *ATV: Thunder Ridge Riders* (`B3BE`, descriptor at `0x059080` -> `0x069F28`, `+1.552 MiB` net-new)
//! - *2 Games in 1: Quad Desert Fury + Monster Trucks* (`BWQE`, descriptor at `0x010E9C` -> `0x011AF4`, `+1.787 MiB` net-new)
//!
//! ## Format Specification
//! A 4-byte-aligned 12-byte ROM pointer descriptor `(terrain_ptr, pal_ptr, end_ptr)` anchors a
//! contiguous `0x200200`-byte (`2,097,664` B) Voxel Space terrain asset:
//! - `[0x000000..0x200000]`: 1024×1024 interleaved `(color_idx: u8, height: u8)` texels.
//! - `[0x200000..0x200200]`: 256-color GBA BGR555 palette (all entries have bit 15 clear).

#![forbid(unsafe_code)]

use std::collections::HashSet;

use formatkit_core::{u16_at, u32_at};

use super::{DetectedFormatExtent, FORMAT_ID_SKYWORKS_VOXEL_TERRAIN};
use crate::{HEADER_SIZE, ROM_BUS_BASE};

/// Byte length of the 1024×1024 interleaved `(color_idx, height)` voxel terrain map (`2 MiB`).
pub const SKYWORKS_VOXEL_MAP_BYTES: usize = 0x200000;

/// Byte length of the trailing 256-color GBA BGR555 palette (`512 B`).
pub const SKYWORKS_VOXEL_PAL_BYTES: usize = 0x200;

/// Total byte length of a Skyworks Voxel Space terrain + palette asset (`0x200200`).
pub const SKYWORKS_VOXEL_TOTAL_BYTES: usize = SKYWORKS_VOXEL_MAP_BYTES + SKYWORKS_VOXEL_PAL_BYTES;

/// Validate a `studio.skyworks-voxel-terrain` slice (`0x200200` bytes).
///
/// Enforces:
/// 1. Exact byte length `0x200200`.
/// 2. Trailing 512-byte BGR555 palette has all 256 entries with bit 15 clear (`c & 0x8000 == 0`)
///    and at least 16 distinct colors.
/// 3. Interleaved `(color_idx, height)` channel check: the odd-byte height channel has low
///    adjacent gradient (`avg |dh| < 3.0`) and is at least 3× smoother than the even-byte
///    color-index channel (`avg |dc| > 3.0 * avg |dh|`).
pub fn validate(slice: &[u8]) -> Result<(), String> {
    if slice.len() != SKYWORKS_VOXEL_TOTAL_BYTES {
        return Err(format!(
            "skyworks_voxel_terrain invalid length: {} != {}",
            slice.len(),
            SKYWORKS_VOXEL_TOTAL_BYTES
        ));
    }

    let pal = &slice[SKYWORKS_VOXEL_MAP_BYTES..SKYWORKS_VOXEL_TOTAL_BYTES];
    let mut distinct = HashSet::with_capacity(256);
    for i in 0..256 {
        let c = u16_at(pal, i * 2).map_err(|e| e.to_string())?;
        if (c & 0x8000) != 0 {
            return Err(format!(
                "skyworks_voxel_terrain palette entry {i} has bit 15 set: 0x{c:04X}"
            ));
        }
        distinct.insert(c);
    }
    if distinct.len() < 16 {
        return Err(format!(
            "skyworks_voxel_terrain palette too degenerate: {} distinct colors",
            distinct.len()
        ));
    }

    // Check spatial smoothness of height (odd bytes) vs color index (even bytes) across the first
    // 64 KiB window (32,768 texels = 32 scanlines of 1024 texels).
    let sample = &slice[..65536];
    let texels = sample.len() / 2;
    let mut sum_dh: u64 = 0;
    let mut sum_dc: u64 = 0;
    for i in 0..texels - 1 {
        let c0 = sample[i * 2] as i32;
        let c1 = sample[(i + 1) * 2] as i32;
        let h0 = sample[i * 2 + 1] as i32;
        let h1 = sample[(i + 1) * 2 + 1] as i32;
        sum_dc += (c1 - c0).unsigned_abs() as u64;
        sum_dh += (h1 - h0).unsigned_abs() as u64;
    }

    let pairs = (texels - 1) as u64;
    // avg_dh < 3.0  <=>  sum_dh < 3 * pairs
    if sum_dh >= 3 * pairs {
        return Err(format!(
            "skyworks_voxel_terrain height channel not smooth: avg_dh={:.2}",
            sum_dh as f64 / pairs as f64
        ));
    }
    // avg_dc > 3.0 * avg_dh  <=>  sum_dc > 3 * sum_dh
    if sum_dc <= sum_dh.saturating_mul(3) {
        return Err(format!(
            "skyworks_voxel_terrain color/height contrast too low: avg_dc={:.2} vs avg_dh={:.2}",
            sum_dc as f64 / pairs as f64,
            sum_dh as f64 / pairs as f64
        ));
    }

    Ok(())
}

/// Scan a GBA ROM image for verified Skyworks Technologies 1024×1024 Voxel Space terrain maps.
pub fn scan_skyworks_voxel_terrain(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    if rom.len() < HEADER_SIZE + SKYWORKS_VOXEL_TOTAL_BYTES {
        return found;
    }

    let rom_limit = ROM_BUS_BASE.saturating_add(rom.len() as u32);
    let mut seen_offsets: HashSet<usize> = HashSet::new();

    let mut pos = (HEADER_SIZE + 3) & !3;
    while pos + 12 <= rom.len() {
        let (Ok(p1), Ok(p2), Ok(p3)) = (u32_at(rom, pos), u32_at(rom, pos + 4), u32_at(rom, pos + 8))
        else {
            break;
        };
        if p1 >= ROM_BUS_BASE + HEADER_SIZE as u32
            && p2 == p1.wrapping_add(SKYWORKS_VOXEL_MAP_BYTES as u32)
            && p3 == p2.wrapping_add(SKYWORKS_VOXEL_PAL_BYTES as u32)
            && p3 <= rom_limit
        {
            let off = (p1 - ROM_BUS_BASE) as usize;
            if !seen_offsets.contains(&off)
                && off + SKYWORKS_VOXEL_TOTAL_BYTES <= rom.len()
                && validate(&rom[off..off + SKYWORKS_VOXEL_TOTAL_BYTES]).is_ok()
            {
                seen_offsets.insert(off);
                found.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_SKYWORKS_VOXEL_TERRAIN,
                    subkind: "skyworks_voxel_terrain",
                    offset: off,
                    size: SKYWORKS_VOXEL_TOTAL_BYTES,
                });
            }
        }
        pos += 4;
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_finds_valid_skyworks_voxel_terrain() {
        let total = 0x210000;
        let mut rom = vec![0u8; total];
        let terrain_off = 0x1000usize;
        let pal_off = terrain_off + SKYWORKS_VOXEL_MAP_BYTES;
        let end_off = pal_off + SKYWORKS_VOXEL_PAL_BYTES;

        // Populate descriptor at 0x200.
        rom[0x200..0x204].copy_from_slice(&(ROM_BUS_BASE + terrain_off as u32).to_le_bytes());
        rom[0x204..0x208].copy_from_slice(&(ROM_BUS_BASE + pal_off as u32).to_le_bytes());
        rom[0x208..0x20C].copy_from_slice(&(ROM_BUS_BASE + end_off as u32).to_le_bytes());

        // Populate smooth height (odd) + varied color index (even).
        for i in 0..32768usize {
            rom[terrain_off + i * 2] = ((i * 37) & 0xFF) as u8;
            rom[terrain_off + i * 2 + 1] = (0x40 + ((i / 128) & 0x3F)) as u8;
        }
        // Populate valid 256-color BGR555 palette.
        for i in 0..256usize {
            let c = ((i as u16) * 97) & 0x7FFF;
            rom[pal_off + i * 2..pal_off + i * 2 + 2].copy_from_slice(&c.to_le_bytes());
        }

        let hits = scan_skyworks_voxel_terrain(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, terrain_off);
        assert_eq!(hits[0].size, SKYWORKS_VOXEL_TOTAL_BYTES);
    }

    #[test]
    fn rejects_invalid_palette_bit15() {
        let mut buf = vec![0u8; SKYWORKS_VOXEL_TOTAL_BYTES];
        buf[SKYWORKS_VOXEL_MAP_BYTES..SKYWORKS_VOXEL_MAP_BYTES + 2]
            .copy_from_slice(&0x8000u16.to_le_bytes());
        assert!(validate(&buf).is_err());
    }
}
