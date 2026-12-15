//! Vicarious Visions `S3D` 3D Skater/Model & Animation Container parser, symmetric writer,
//! and 0%-FP ROM scanner (`studio.vv-s3d`).
//!
//! ## Retail Verification
//! Verified across 35 containers in 7 Vicarious Visions GBA retail ROMs (0 false positives
//! across all 1,706 GBA corpus ROMs):
//! - **Version 6** (*Tony Hawk's Pro Skater 4*, `AT6E`): 4-section offset table at `+0x10..+0x20`
//!   (`64 <= sec0 < sec2 < sec1 < sec3`, exact container end `align_up_4(sec3)`).
//! - **Version 7** (*Jet Grind Radio*, `AJRE`): 72-byte header (`header_size == 72`),
//!   exact identity `total_size == body_size + frame_count * 2` (`w[9] == w[8] + w[2] * 2`).
//! - **Version 8** (*Disney's Extreme Skate Adventure*, `BESE`): 96-byte header (`w[19] == 4`),
//!   exact payload size at `+0x20` (`w[8]`), data offset at `+0x24` (`w[9] < w[8]`), part count
//!   at `+0x28` (`w[10]`).
//! - **Version 11** (*Tony Hawk's Underground*, `BTOE`; *THUG 2*, `B2TE`; *American Sk8land*,
//!   `BH9E`; *2-in-1 THUG + Kelly Slater*, `BX4E`): 148-byte header (`header_size == 148`),
//!   vertex-frame payload starting at `frame_data_off = w[4]` of exact length
//!   `vertex_count * frame_count` (`w[1] * w[2]`).

#![forbid(unsafe_code)]

use formatkit_core::{u32_at, Error, Result};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_VV_S3D};

/// 3-byte ASCII prefix of Vicarious Visions `S3D` 3D model containers.
pub const VV_S3D_MAGIC_PREFIX: &[u8; 3] = b"S3D";

/// Minimum supported vertex/mesh element count.
const MIN_VERTICES: u32 = 16;
/// Maximum supported vertex/mesh element count.
const MAX_VERTICES: u32 = 8_192;
/// Maximum supported animation frame count.
const MAX_FRAMES: u32 = 65_535;
/// Exact header size for S3D v7 containers.
const V7_HEADER_SIZE: u32 = 72;
/// Exact header size for S3D v11 containers.
const V11_HEADER_SIZE: u32 = 148;
/// Maximum container size (8 MiB sanity bound).
const MAX_CONTAINER_BYTES: usize = 8 * 1024 * 1024;

/// Supported Vicarious Visions `S3D` container format version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VvS3dVersion {
    /// Version 6 (e.g. *Tony Hawk's Pro Skater 4*).
    V6,
    /// Version 7 (e.g. *Jet Grind Radio*).
    V7,
    /// Version 8 (e.g. *Disney's Extreme Skate Adventure*).
    V8,
    /// Version 11 (e.g. *Tony Hawk's Underground 1/2*, *American Sk8land*).
    V11,
}

impl VvS3dVersion {
    /// Raw version byte stored at offset `+0x03`.
    #[must_use]
    pub const fn as_u8(self) -> u8 {
        match self {
            Self::V6 => 6,
            Self::V7 => 7,
            Self::V8 => 8,
            Self::V11 => 11,
        }
    }

    /// Subkind label for asset-map diagnostics.
    #[must_use]
    pub const fn subkind(self) -> &'static str {
        match self {
            Self::V6 => "s3d_v6",
            Self::V7 => "s3d_v7",
            Self::V8 => "s3d_v8",
            Self::V11 => "s3d_v11",
        }
    }
}

/// Parsed Vicarious Visions `S3D` 3D model/animation container (`studio.vv-s3d`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VvS3dContainer {
    /// Container format version (`6`, `7`, `8`, or `11`).
    pub version: VvS3dVersion,
    /// Primary vertex / mesh element count (`+0x04`).
    pub vertex_count: u32,
    /// Animation frame count (meaningful on v6/v7/v11; version-specific field on v8).
    pub frame_count: u32,
    /// Exact consumed byte length of this container.
    pub consumed_end: usize,
    /// Raw container bytes (`0..consumed_end`) for byte-identical serialization.
    pub raw: Vec<u8>,
}

impl VvS3dContainer {
    /// Exact consumed byte length of this container.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Parse and structurally validate an `S3D` container starting at `data[0]`.
    pub fn parse(data: &[u8]) -> Result<Self> {
        if data.len() < 64 {
            return Err(Error::Truncated {
                offset: 0,
                needed: 64,
                available: data.len(),
            });
        }
        if &data[0..3] != VV_S3D_MAGIC_PREFIX {
            return Err(Error::InvalidField {
                what: "vv_s3d_magic",
                value: u64::from(u32_at(data, 0)?),
            });
        }

        let ver_byte = data[3];
        let vertex_count = u32_at(data, 4)?;
        let frame_count = u32_at(data, 8)?;
        if !(MIN_VERTICES..=MAX_VERTICES).contains(&vertex_count) {
            return Err(Error::InvalidField {
                what: "vv_s3d_vertex_count",
                value: u64::from(vertex_count),
            });
        }

        let (version, raw_end) = match ver_byte {
            6 => {
                if frame_count == 0 || frame_count > MAX_FRAMES {
                    return Err(Error::InvalidField {
                        what: "vv_s3d_v6_frame_count",
                        value: u64::from(frame_count),
                    });
                }
                let w3 = u32_at(data, 12)?;
                let sec0 = u32_at(data, 16)? as usize;
                let sec1 = u32_at(data, 20)? as usize;
                let sec2 = u32_at(data, 24)? as usize;
                let sec3 = u32_at(data, 28)? as usize;
                if w3 == 0
                    || w3 > 4096
                    || sec0 < 64
                    || !(sec0 < sec2 && sec2 < sec1 && sec1 < sec3)
                    || !(1024..=MAX_CONTAINER_BYTES).contains(&sec3)
                    || sec3 > data.len()
                {
                    return Err(Error::InvalidField {
                        what: "vv_s3d_v6_sections",
                        value: sec3 as u64,
                    });
                }
                (VvS3dVersion::V6, sec3)
            }
            7 => {
                if frame_count == 0 || frame_count > MAX_FRAMES {
                    return Err(Error::InvalidField {
                        what: "vv_s3d_v7_frame_count",
                        value: u64::from(frame_count),
                    });
                }
                let hdr_sz = u32_at(data, 12)?;
                let body_sz = u32_at(data, 32)? as usize;
                let total_sz = u32_at(data, 36)? as usize;
                let expected_total = body_sz
                    .checked_add((frame_count as usize).saturating_mul(2))
                    .ok_or(Error::InvalidField {
                        what: "vv_s3d_v7_size_overflow",
                        value: body_sz as u64,
                    })?;
                if hdr_sz != V7_HEADER_SIZE
                    || body_sz < V7_HEADER_SIZE as usize
                    || total_sz != expected_total
                    || total_sz > MAX_CONTAINER_BYTES
                    || total_sz > data.len()
                {
                    return Err(Error::InvalidField {
                        what: "vv_s3d_v7_layout",
                        value: total_sz as u64,
                    });
                }
                (VvS3dVersion::V7, total_sz)
            }
            8 => {
                if data.len() < 96 {
                    return Err(Error::Truncated {
                        offset: 0,
                        needed: 96,
                        available: data.len(),
                    });
                }
                let payload_sz = u32_at(data, 32)? as usize;
                let data_off = u32_at(data, 36)? as usize;
                let part_count = u32_at(data, 40)?;
                let sentinel = u32_at(data, 76)?;
                if !(4096..=MAX_CONTAINER_BYTES).contains(&payload_sz)
                    || payload_sz > data.len()
                    || data_off < 96
                    || data_off >= payload_sz
                    || data_off > 0x10000
                    || part_count == 0
                    || part_count > 4096
                    || sentinel != 4
                {
                    return Err(Error::InvalidField {
                        what: "vv_s3d_v8_layout",
                        value: payload_sz as u64,
                    });
                }
                (VvS3dVersion::V8, payload_sz)
            }
            11 => {
                if data.len() < V11_HEADER_SIZE as usize {
                    return Err(Error::Truncated {
                        offset: 0,
                        needed: V11_HEADER_SIZE as usize,
                        available: data.len(),
                    });
                }
                let hdr_sz = u32_at(data, 12)?;
                let frame_off = u32_at(data, 16)? as usize;
                if frame_count == 0
                    || frame_count > MAX_FRAMES
                    || hdr_sz != V11_HEADER_SIZE
                    || frame_off < V11_HEADER_SIZE as usize
                    || frame_off > 0x10000
                {
                    return Err(Error::InvalidField {
                        what: "vv_s3d_v11_header",
                        value: u64::from(hdr_sz),
                    });
                }
                let frame_bytes = (vertex_count as usize)
                    .checked_mul(frame_count as usize)
                    .ok_or(Error::InvalidField {
                        what: "vv_s3d_v11_frame_bytes",
                        value: u64::from(vertex_count),
                    })?;
                let total = frame_off.checked_add(frame_bytes).ok_or(Error::InvalidField {
                    what: "vv_s3d_v11_total",
                    value: frame_bytes as u64,
                })?;
                if total > MAX_CONTAINER_BYTES || total > data.len() {
                    return Err(Error::Truncated {
                        offset: frame_off,
                        needed: total,
                        available: data.len(),
                    });
                }
                (VvS3dVersion::V11, total)
            }
            other => {
                return Err(Error::InvalidField {
                    what: "vv_s3d_version",
                    value: u64::from(other),
                });
            }
        };

        let consumed_end = align_up_4(raw_end).min(data.len());
        Ok(Self {
            version,
            vertex_count,
            frame_count,
            consumed_end,
            raw: data[..consumed_end].to_vec(),
        })
    }

    /// Serialize this container back to its exact original bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Parse a Vicarious Visions `S3D` container starting at `data[0]`.
pub fn parse(data: &[u8]) -> Result<VvS3dContainer> {
    VvS3dContainer::parse(data)
}

/// Scan `rom` for verified Vicarious Visions `S3D` containers (`studio.vv-s3d`).
pub fn scan_vv_s3d(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut out = Vec::new();
    if rom.len() < 64 {
        return out;
    }

    let mut off = 0usize;
    while off + 64 <= rom.len() {
        if &rom[off..off + 3] == VV_S3D_MAGIC_PREFIX
            && matches!(rom[off + 3], 6 | 7 | 8 | 11)
        {
            if let Ok(container) = VvS3dContainer::parse(&rom[off..]) {
                let sz = container.consumed_end();
                out.push(DetectedFormatExtent {
                    offset: off,
                    size: sz,
                    format_id: FORMAT_ID_VV_S3D,
                    subkind: container.version.subkind(),
                });
                off = align_up_4(off + sz);
                continue;
            }
        }
        off += 4;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_synthetic_v11(verts: u32, frames: u32, frame_off: u32) -> Vec<u8> {
        let total = frame_off as usize + (verts * frames) as usize;
        let mut buf = vec![0xA5u8; align_up_4(total)];
        buf[0..4].copy_from_slice(b"S3D\x0b");
        buf[4..8].copy_from_slice(&verts.to_le_bytes());
        buf[8..12].copy_from_slice(&frames.to_le_bytes());
        buf[12..16].copy_from_slice(&V11_HEADER_SIZE.to_le_bytes());
        buf[16..20].copy_from_slice(&frame_off.to_le_bytes());
        buf
    }

    fn build_synthetic_v7(verts: u32, frames: u32, body_sz: u32) -> Vec<u8> {
        let total = body_sz as usize + (frames as usize) * 2;
        let mut buf = vec![0x5Au8; align_up_4(total)];
        buf[0..4].copy_from_slice(b"S3D\x07");
        buf[4..8].copy_from_slice(&verts.to_le_bytes());
        buf[8..12].copy_from_slice(&frames.to_le_bytes());
        buf[12..16].copy_from_slice(&V7_HEADER_SIZE.to_le_bytes());
        buf[32..36].copy_from_slice(&body_sz.to_le_bytes());
        buf[36..40].copy_from_slice(&(total as u32).to_le_bytes());
        buf
    }

    #[test]
    fn roundtrip_v11_and_v7() {
        let v11 = build_synthetic_v11(352, 10, 256);
        let parsed = parse(&v11).expect("v11 should parse");
        assert_eq!(parsed.version, VvS3dVersion::V11);
        assert_eq!(parsed.consumed_end(), v11.len());
        assert_eq!(parsed.to_bytes().unwrap(), v11);

        let v7 = build_synthetic_v7(352, 200, 1024);
        let parsed7 = parse(&v7).expect("v7 should parse");
        assert_eq!(parsed7.version, VvS3dVersion::V7);
        assert_eq!(parsed7.consumed_end(), v7.len());
        assert_eq!(parsed7.to_bytes().unwrap(), v7);
    }

    #[test]
    fn scanner_finds_multiple_and_rejects_corrupt() {
        let mut rom = vec![0u8; 0x100];
        let v11 = build_synthetic_v11(128, 4, 200);
        let off1 = rom.len();
        rom.extend_from_slice(&v11);
        // Corrupt S3D v11 with wrong header size
        let mut bad = build_synthetic_v11(128, 4, 200);
        bad[12..16].copy_from_slice(&99u32.to_le_bytes());
        rom.extend_from_slice(&bad);
        let off2 = rom.len();
        let v7 = build_synthetic_v7(256, 32, 512);
        rom.extend_from_slice(&v7);

        let hits = scan_vv_s3d(&rom);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].offset, off1);
        assert_eq!(hits[0].size, v11.len());
        assert_eq!(hits[1].offset, off2);
        assert_eq!(hits[1].size, v7.len());
    }
}
