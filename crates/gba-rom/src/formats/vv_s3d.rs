//! Vicarious Visions `S3D` 3D Skater / Model / Animation Bank parser, symmetric writer,
//! and 0%-FP ROM scanner (`studio.vv-s3d`).
//!
//! ## Retail & Ghidra Verification
//! Verified across 7 retail Vicarious Visions GBA titles (`0` false positives across 1,706 ROMs):
//! - **v6** (`b"S3D\x06"`): *Tony Hawk's Pro Skater 4* (`AT6E`, `1.85 MiB` at `0x0C8550`)
//! - **v7** (`b"S3D\x07"`): *Jet Grind Radio* (`AJRE`, `4` banks = `0.95 MiB` at `0x317BD8..0x3FFF98`)
//! - **v8** (`b"S3D\x08"`): *Extreme Skate Adventure* (`BESE`, `4` banks = `3.09 MiB` at `0x481EAC..0x797F80`)
//! - **v11** (`b"S3D\x0b"`): *Tony Hawk's Underground* (`BTOE`, `9` banks = `2.00 MiB`),
//!   *Tony Hawk's Underground 2* (`B2TE`, `4` banks = `1.88 MiB`),
//!   *Tony Hawk's American Sk8land* (`BH9E`, `4` banks = `1.99 MiB`),
//!   *2 in 1 Game Pack - THUG + Kelly Slater* (`BX4E`, `9` banks = `2.00 MiB`).
//!
//! ## Binary Layout (little-endian, 4-byte aligned)
//! All 4 versions begin with 4-byte magic `b"S3D"` followed by the version byte (`6`, `7`, `8`,
//! or `11`), then `+0x04: u32 frame_bytes` (`0x40..=0x400`, multiple of 4):
//! - **v6**: `+0x08: n_frames`, `+0x0C: n_anims`, `+0x1C: anim_table_off`; ends at
//!   `anim_table_off + n_anims * 4`. Every `(start_frame, count)` entry satisfies
//!   `start_frame + count <= n_frames`.
//! - **v7**: `+0x08: n_frames`, `+0x0C: n_anims`, `+0x20: frame_idx_off`, `+0x24: anim_table_off`
//!   (`anim_table_off - frame_idx_off == n_frames * 2`); ends at `anim_table_off + n_anims * 4`.
//! - **v8**: `+0x20: anim_table_off`, `+0x28: n_anims`; cumulative `(start_frame, count)` table
//!   at `anim_table_off` (`entry[0].start == 0`, `entry[i+1].start == entry[i].start + entry[i].count`);
//!   ends at `anim_table_off + n_anims * 4`.
//! - **v11**: `+0x08: n_frames`, `+0x0C: hdr_size (== 0x94)`, `+0x10: frames_off`; core ends at
//!   `frames_off + n_frames * frame_bytes`, optionally followed immediately by a cumulative
//!   `(start_frame, count)` animation table summing to `n_frames`.

#![forbid(unsafe_code)]

use formatkit_core::{u16_at, u32_at, Error, Result};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_VV_S3D};
use crate::HEADER_SIZE;

/// 3-byte ASCII magic prefix for Vicarious Visions `S3D` 3D model/animation containers.
pub const VV_S3D_MAGIC_PREFIX: &[u8; 3] = b"S3D";

/// Minimum header size needed to validate any supported `S3D` version.
pub const VV_S3D_MIN_HEADER: usize = 0x40;

/// Minimum frame stride in bytes (`0x40`).
const MIN_FRAME_BYTES: usize = 0x40;
/// Maximum frame stride in bytes (`0x400`).
const MAX_FRAME_BYTES: usize = 0x400;
/// Maximum number of frames in a single bank.
const MAX_FRAMES: usize = 65_535;
/// Maximum number of animations in a single bank.
const MAX_ANIMS: usize = 1024;
/// Fixed header size field (`+0x0C`) for `S3D` v11 banks.
const V11_HEADER_SIZE: usize = 0x94;

/// Parsed Vicarious Visions `S3D` 3D model/animation bank (`studio.vv-s3d`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VvS3dBank {
    /// Format version byte (`6`, `7`, `8`, or `11`).
    pub version: u8,
    /// Per-frame vertex/pose stride in bytes.
    pub frame_bytes: u32,
    /// Total number of frames in this bank.
    pub num_frames: u32,
    /// Number of animation index entries (if embedded at bank tail).
    pub num_anims: u32,
    /// Exact serialized byte length of this bank.
    pub consumed_end: usize,
    /// Raw bytes (`0..consumed_end`) for byte-identical repacking.
    pub raw: Vec<u8>,
}

impl VvS3dBank {
    /// Exact byte length of this `S3D` bank.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Serialize this bank back to its exact original bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

fn validate_anim_pairs_bounded(
    slice: &[u8],
    table_off: usize,
    n_anims: usize,
    n_frames: usize,
) -> bool {
    let table_bytes = match n_anims.checked_mul(4) {
        Some(b) => b,
        None => return false,
    };
    if table_off.checked_add(table_bytes).is_none_or(|e| e > slice.len()) {
        return false;
    }
    let mut non_zero = 0usize;
    for i in 0..n_anims {
        let Ok(start) = u16_at(slice, table_off + i * 4) else {
            return false;
        };
        let Ok(count) = u16_at(slice, table_off + i * 4 + 2) else {
            return false;
        };
        if count == 0 || (start as usize) + (count as usize) > n_frames + 1 {
            return false;
        }
        if start > 0 {
            non_zero += 1;
        }
    }
    non_zero > 0 || n_anims <= 2
}

fn validate_cumulative_anim_table(slice: &[u8], table_off: usize, n_anims: usize) -> Option<usize> {
    let table_bytes = n_anims.checked_mul(4)?;
    if table_off.checked_add(table_bytes)? > slice.len() {
        return None;
    }
    let mut cur = 0usize;
    for i in 0..n_anims {
        let start = u16_at(slice, table_off + i * 4).ok()? as usize;
        let count = u16_at(slice, table_off + i * 4 + 2).ok()? as usize;
        if start != cur || count == 0 {
            return None;
        }
        cur = cur.checked_add(count)?;
    }
    Some(cur)
}

fn parse_optional_trailing_cumulative_table(
    slice: &[u8],
    start_off: usize,
    expected_total_frames: usize,
) -> Option<(usize, usize)> {
    if expected_total_frames < 16 || start_off + 8 > slice.len() {
        return None;
    }
    let mut cur = 0usize;
    let mut n = 0usize;
    while n < MAX_ANIMS && start_off + (n + 1) * 4 <= slice.len() {
        let sf = u16_at(slice, start_off + n * 4).ok()? as usize;
        let cnt = u16_at(slice, start_off + n * 4 + 2).ok()? as usize;
        if sf != cur || cnt == 0 {
            break;
        }
        cur += cnt;
        n += 1;
        if cur == expected_total_frames {
            return Some((n, start_off + n * 4));
        }
        if cur > expected_total_frames {
            return None;
        }
    }
    None
}

/// Parse and structurally verify a Vicarious Visions `S3D` bank starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<VvS3dBank> {
    if slice.len() < VV_S3D_MIN_HEADER {
        return Err(Error::Truncated {
            offset: 0,
            needed: VV_S3D_MIN_HEADER,
            available: slice.len(),
        });
    }
    if &slice[0..3] != VV_S3D_MAGIC_PREFIX {
        return Err(Error::BadMagic {
            offset: 0,
            expected: u32::from_le_bytes(*b"S3D\0"),
            found: u32_at(slice, 0)?,
        });
    }

    let version = slice[3];
    let frame_bytes = u32_at(slice, 4)? as usize;
    if !(MIN_FRAME_BYTES..=MAX_FRAME_BYTES).contains(&frame_bytes) || (frame_bytes & 3) != 0 {
        return Err(Error::InvalidField {
            what: "vv_s3d_frame_bytes",
            value: frame_bytes as u64,
        });
    }

    let (num_frames, num_anims, consumed_end) = match version {
        6 => {
            let n_frames = u32_at(slice, 8)? as usize;
            let n_anims = u32_at(slice, 12)? as usize;
            let anim_off = u32_at(slice, 0x1C)? as usize;
            if !(1..=MAX_FRAMES).contains(&n_frames)
                || !(1..=MAX_ANIMS).contains(&n_anims)
                || anim_off < 0x400
                || !validate_anim_pairs_bounded(slice, anim_off, n_anims, n_frames)
            {
                return Err(Error::Malformed("invalid S3D v6 header or anim table".into()));
            }
            (n_frames as u32, n_anims as u32, anim_off + n_anims * 4)
        }
        7 => {
            let n_frames = u32_at(slice, 8)? as usize;
            let n_anims = u32_at(slice, 12)? as usize;
            let frame_idx_off = u32_at(slice, 0x20)? as usize;
            let anim_off = u32_at(slice, 0x24)? as usize;
            if !(1..=MAX_FRAMES).contains(&n_frames)
                || !(1..=MAX_ANIMS).contains(&n_anims)
                || frame_idx_off < 0x200
                || anim_off != frame_idx_off.saturating_add(n_frames * 2)
                || !validate_anim_pairs_bounded(slice, anim_off, n_anims, n_frames)
            {
                return Err(Error::Malformed("invalid S3D v7 header or anim table".into()));
            }
            (n_frames as u32, n_anims as u32, anim_off + n_anims * 4)
        }
        8 => {
            let anim_off = u32_at(slice, 0x20)? as usize;
            let n_anims = u32_at(slice, 0x28)? as usize;
            if !(4..=MAX_ANIMS).contains(&n_anims) || anim_off < 0x400 || (anim_off & 3) != 0 {
                return Err(Error::Malformed("invalid S3D v8 header".into()));
            }
            let total_frames = validate_cumulative_anim_table(slice, anim_off, n_anims)
                .ok_or_else(|| Error::Malformed("invalid S3D v8 cumulative anim table".into()))?;
            (total_frames as u32, n_anims as u32, anim_off + n_anims * 4)
        }
        11 => {
            let n_frames = u32_at(slice, 8)? as usize;
            let hdr_size = u32_at(slice, 12)? as usize;
            let frames_off = u32_at(slice, 16)? as usize;
            if hdr_size != V11_HEADER_SIZE
                || !(1..=MAX_FRAMES).contains(&n_frames)
                || frames_off < V11_HEADER_SIZE
                || (frames_off & 3) != 0
            {
                return Err(Error::Malformed("invalid S3D v11 header".into()));
            }
            let core_end = frames_off
                .checked_add(n_frames.checked_mul(frame_bytes).ok_or(Error::InvalidField {
                    what: "vv_s3d_v11_size",
                    value: u64::MAX,
                })?)
                .ok_or(Error::InvalidField {
                    what: "vv_s3d_v11_end",
                    value: u64::MAX,
                })?;
            if core_end > slice.len() {
                return Err(Error::Truncated {
                    offset: frames_off,
                    needed: core_end - frames_off,
                    available: slice.len().saturating_sub(frames_off),
                });
            }
            if let Some((n_anims, tail_end)) =
                parse_optional_trailing_cumulative_table(slice, core_end, n_frames)
            {
                (n_frames as u32, n_anims as u32, tail_end)
            } else {
                (n_frames as u32, 0, core_end)
            }
        }
        _ => {
            return Err(Error::InvalidField {
                what: "vv_s3d_version",
                value: version as u64,
            });
        }
    };

    Ok(VvS3dBank {
        version,
        frame_bytes: frame_bytes as u32,
        num_frames,
        num_anims,
        consumed_end,
        raw: slice[..consumed_end].to_vec(),
    })
}

/// Scan a GBA ROM image for verified Vicarious Visions `S3D` 3D model/animation banks.
pub fn scan_vv_s3d(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    if rom.len() < HEADER_SIZE + VV_S3D_MIN_HEADER {
        return found;
    }

    let mut pos = align_up_4(HEADER_SIZE);
    while pos + VV_S3D_MIN_HEADER <= rom.len() {
        let Some(rel) = rom[pos..].windows(3).position(|w| w == VV_S3D_MAGIC_PREFIX) else {
            break;
        };
        let off = pos + rel;
        if (off & 3) == 0 && off + VV_S3D_MIN_HEADER <= rom.len() {
            let ver = rom[off + 3];
            if matches!(ver, 6 | 7 | 8 | 11) {
                if let Ok(bank) = parse(&rom[off..]) {
                    let subkind = match bank.version {
                        6 => "vv-s3d-v6",
                        7 => "vv-s3d-v7",
                        8 => "vv-s3d-v8",
                        _ => "vv-s3d-v11",
                    };
                    found.push(DetectedFormatExtent {
                        format_id: FORMAT_ID_VV_S3D,
                        subkind,
                        offset: off,
                        size: bank.consumed_end,
                    });
                    pos = align_up_4(off + bank.consumed_end).max(off + 4);
                    continue;
                }
            }
        }
        pos = align_up_4(off + 1);
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_synthetic_v11(n_frames: u32, frame_bytes: u32, with_anim_table: bool) -> Vec<u8> {
        let frames_off = 0x100u32;
        let core_end = frames_off as usize + (n_frames * frame_bytes) as usize;
        let mut buf = vec![0u8; core_end];
        buf[0..4].copy_from_slice(b"S3D\x0b");
        buf[4..8].copy_from_slice(&frame_bytes.to_le_bytes());
        buf[8..12].copy_from_slice(&n_frames.to_le_bytes());
        buf[12..16].copy_from_slice(&(V11_HEADER_SIZE as u32).to_le_bytes());
        buf[16..20].copy_from_slice(&frames_off.to_le_bytes());
        if with_anim_table {
            // Two animations summing to n_frames
            let a0 = (n_frames / 2) as u16;
            let a1 = (n_frames - a0 as u32) as u16;
            buf.extend_from_slice(&0u16.to_le_bytes());
            buf.extend_from_slice(&a0.to_le_bytes());
            buf.extend_from_slice(&a0.to_le_bytes());
            buf.extend_from_slice(&a1.to_le_bytes());
        }
        buf
    }

    #[test]
    fn parse_and_scan_v11_and_v8() {
        let mut rom = vec![0u8; 0x4000];
        let v11 = make_synthetic_v11(32, 0x80, true);
        rom[0x200..0x200 + v11.len()].copy_from_slice(&v11);

        // Build synthetic v8 bank at 0x2000
        let v8_off = 0x2000usize;
        let anim_off = 0x600usize;
        rom[v8_off..v8_off + 4].copy_from_slice(b"S3D\x08");
        rom[v8_off + 4..v8_off + 8].copy_from_slice(&0x130u32.to_le_bytes());
        rom[v8_off + 0x20..v8_off + 0x24].copy_from_slice(&(anim_off as u32).to_le_bytes());
        rom[v8_off + 0x28..v8_off + 0x2C].copy_from_slice(&4u32.to_le_bytes());
        let pairs: [(u16, u16); 4] = [(0, 10), (10, 15), (25, 20), (45, 12)];
        for (i, (sf, cnt)) in pairs.iter().enumerate() {
            let p = v8_off + anim_off + i * 4;
            rom[p..p + 2].copy_from_slice(&sf.to_le_bytes());
            rom[p + 2..p + 4].copy_from_slice(&cnt.to_le_bytes());
        }

        let hits = scan_vv_s3d(&rom);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].offset, 0x200);
        assert_eq!(hits[0].size, v11.len());
        assert_eq!(hits[0].subkind, "vv-s3d-v11");
        assert_eq!(hits[1].offset, v8_off);
        assert_eq!(hits[1].size, anim_off + 16);
        assert_eq!(hits[1].subkind, "vv-s3d-v8");

        for h in &hits {
            let parsed = parse(&rom[h.offset..h.offset + h.size]).unwrap();
            assert_eq!(parsed.to_bytes().unwrap(), &rom[h.offset..h.offset + h.size]);
        }
    }
}
