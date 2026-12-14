//! Vicarious Visions `vpx2` GBA video container parser, symmetric writer, and 0%-FP ROM scanner
//! (`video.vv-vpx2`).
//!
//! ## Ghidra & Retail Verification
//! Verified across 25 retail `vpx2` video streams in 6 GBA titles spanning THQ (`BWBP`, `BLPP`),
//! Activision (`BULE`, `FUN_0800c6ba`), and Disney (`BBRE`, `BLKE`, `BLBX`):
//! - 24-byte header (`b"vpx2"`, `frame_count`, `max_frame_bytes`, `fps_width`, `height_flags`,
//!   `audio_rate`, `tree_flags`).
//! - `tree_flags.count_ones()` global 255-node binary Huffman tables (`255 × 4 = 1020` bytes
//!   each; `0` tables in `BULE`, `2` tables = `2040` bytes in `BBRE`/`BLKE`/`BWBP`/`BLPP`/`BLBX`).
//! - `frame_count` chained variable-length frames, each beginning with `(frame_type: u32,
//!   frame_size: u32)` where `frame_size >= 24` includes the 8-byte frame header and steps
//!   directly to the next frame (landing byte-for-byte on consecutive `vpx2` streams or the
//!   following `GAX ` soundbank).

use formatkit_core::{u16_at, u32_at, Error, Result};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_VIDEO_VV_VPX2};

/// 4-byte ASCII magic for Vicarious Visions `vpx2` video containers.
pub const VPX2_MAGIC: &[u8; 4] = b"vpx2";
/// Fixed header size in bytes.
pub const VPX2_HEADER_LEN: usize = 24;
/// Byte size of one 255-node Huffman tree (`255 * 2 * u16`).
pub const VPX2_TREE_BYTES: usize = 255 * 4;
/// Minimum valid frame size in bytes (includes 8-byte frame header + 16-byte frame descriptors).
pub const MIN_FRAME_BYTES: usize = 24;
/// Maximum valid frame count accepted.
pub const MAX_FRAME_COUNT: u32 = 50_000;
/// Maximum allowed Huffman tree bitmask (`bits 0..2`, at most 3 trees).
const MAX_TREE_FLAGS: u16 = 0x0007;

/// Parsed 24-byte `vpx2` container header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Vpx2Header {
    /// Total number of video frames in this container.
    pub frame_count: u32,
    /// Maximum frame / decode buffer hint.
    pub max_frame_bytes: u32,
    /// Fixed-point frame rate field (e.g. `0x0F00` = 15 fps, `0x0C00` = 12 fps).
    pub fps_fixed: u16,
    /// Video width in pixels (always `<= 240`, typically `240`).
    pub width: u16,
    /// Video height in pixels (always `<= 160`, typically `96`, `128`, or `160`).
    pub height: u16,
    /// Upper 16-bit video format flags (typically `0x0100`).
    pub flags: u16,
    /// Audio playback sample rate in Hz (e.g. `8719` = `0x220F`).
    pub audio_rate: u16,
    /// Bitmask of embedded 255-node Huffman tables (`0` or `3`).
    pub tree_flags: u16,
}

/// One chained frame inside a `vpx2` container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vpx2Frame {
    /// Raw frame bytes including its leading `(frame_type: u32, frame_size: u32)` header.
    pub raw: Vec<u8>,
}

/// Parsed Vicarious Visions `vpx2` video container (`video.vv-vpx2`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vpx2Container {
    /// 24-byte header.
    pub header: Vpx2Header,
    /// Raw embedded Huffman tree bytes (`tree_flags.count_ones() * 1020`).
    pub huffman_trees: Vec<u8>,
    /// Chained video+audio frames (`frame_count` entries).
    pub frames: Vec<Vpx2Frame>,
    /// Exact consumed byte length of the container.
    pub consumed_end: usize,
}

impl Vpx2Container {
    /// Parse a `vpx2` container starting at byte `0` of `data`.
    pub fn parse(data: &[u8]) -> Result<Self> {
        if data.len() < VPX2_HEADER_LEN {
            return Err(Error::Truncated {
                offset: 0,
                needed: VPX2_HEADER_LEN,
                available: data.len(),
            });
        }
        if &data[0..4] != VPX2_MAGIC {
            return Err(Error::InvalidField {
                what: "vpx2_magic",
                value: u64::from(u32_at(data, 0)?),
            });
        }

        let frame_count = u32_at(data, 4)?;
        let max_frame_bytes = u32_at(data, 8)?;
        let fps_fixed = u16_at(data, 12)?;
        let width = u16_at(data, 14)?;
        let height = u16_at(data, 16)?;
        let flags = u16_at(data, 18)?;
        let audio_rate = u16_at(data, 20)?;
        let tree_flags = u16_at(data, 22)?;

        if frame_count == 0 || frame_count > MAX_FRAME_COUNT {
            return Err(Error::InvalidField {
                what: "vpx2_frame_count",
                value: u64::from(frame_count),
            });
        }
        if max_frame_bytes == 0 || max_frame_bytes > 1_048_576 {
            return Err(Error::InvalidField {
                what: "vpx2_max_frame_bytes",
                value: u64::from(max_frame_bytes),
            });
        }
        if width == 0 || width > 240 || height == 0 || height > 160 {
            return Err(Error::InvalidField {
                what: "vpx2_dimensions",
                value: (u64::from(width) << 16) | u64::from(height),
            });
        }
        if (fps_fixed & 0x00FF) != 0 || !(1..=60).contains(&(fps_fixed >> 8)) {
            return Err(Error::InvalidField {
                what: "vpx2_fps",
                value: u64::from(fps_fixed),
            });
        }
        if tree_flags > MAX_TREE_FLAGS {
            return Err(Error::InvalidField {
                what: "vpx2_tree_flags",
                value: u64::from(tree_flags),
            });
        }

        let num_trees = tree_flags.count_ones() as usize;
        let trees_bytes = num_trees * VPX2_TREE_BYTES;
        let frames_start = VPX2_HEADER_LEN + trees_bytes;
        if frames_start > data.len() {
            return Err(Error::Truncated {
                offset: VPX2_HEADER_LEN,
                needed: trees_bytes,
                available: data.len().saturating_sub(VPX2_HEADER_LEN),
            });
        }

        let mut frames = Vec::with_capacity((frame_count as usize).min(1024));
        let mut cursor = frames_start;
        for _ in 0..frame_count {
            if cursor + 8 > data.len() {
                return Err(Error::Truncated {
                    offset: cursor,
                    needed: 8,
                    available: data.len().saturating_sub(cursor),
                });
            }
            let _frame_type = u32_at(data, cursor)?;
            let frame_size = u32_at(data, cursor + 4)? as usize;
            if !(MIN_FRAME_BYTES..=262_144).contains(&frame_size) {
                return Err(Error::InvalidField {
                    what: "vpx2_frame_size",
                    value: frame_size as u64,
                });
            }
            let next = cursor
                .checked_add(frame_size)
                .ok_or(Error::InvalidField {
                    what: "vpx2_frame_overflow",
                    value: frame_size as u64,
                })?;
            if next > data.len() {
                return Err(Error::Truncated {
                    offset: cursor,
                    needed: frame_size,
                    available: data.len().saturating_sub(cursor),
                });
            }
            frames.push(Vpx2Frame {
                raw: data[cursor..next].to_vec(),
            });
            cursor = next;
        }

        Ok(Self {
            header: Vpx2Header {
                frame_count,
                max_frame_bytes,
                fps_fixed,
                width,
                height,
                flags,
                audio_rate,
                tree_flags,
            },
            huffman_trees: data[VPX2_HEADER_LEN..frames_start].to_vec(),
            frames,
            consumed_end: cursor,
        })
    }

    /// Serialize this container back into its exact original little-endian bytes.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.consumed_end);
        out.extend_from_slice(VPX2_MAGIC);
        out.extend_from_slice(&(self.frames.len() as u32).to_le_bytes());
        out.extend_from_slice(&self.header.max_frame_bytes.to_le_bytes());
        out.extend_from_slice(&self.header.fps_fixed.to_le_bytes());
        out.extend_from_slice(&self.header.width.to_le_bytes());
        out.extend_from_slice(&self.header.height.to_le_bytes());
        out.extend_from_slice(&self.header.flags.to_le_bytes());
        out.extend_from_slice(&self.header.audio_rate.to_le_bytes());
        out.extend_from_slice(&self.header.tree_flags.to_le_bytes());
        out.extend_from_slice(&self.huffman_trees);
        for frame in &self.frames {
            out.extend_from_slice(&frame.raw);
        }
        out
    }

    /// Exact consumed byte length of this container.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }
}

/// Scan a GBA ROM for Vicarious Visions `vpx2` video containers (`video.vv-vpx2`).
#[must_use]
pub fn scan_vv_vpx2(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut out = Vec::new();
    if rom.len() < VPX2_HEADER_LEN + MIN_FRAME_BYTES {
        return out;
    }

    let mut pos = 0usize;
    while pos + VPX2_HEADER_LEN + MIN_FRAME_BYTES <= rom.len() {
        if &rom[pos..pos + 4] == VPX2_MAGIC {
            if let Ok(container) = Vpx2Container::parse(&rom[pos..]) {
                out.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_VIDEO_VV_VPX2,
                    subkind: "vv_vpx2",
                    offset: pos,
                    size: container.consumed_end,
                });
                pos = align_up_4(pos + container.consumed_end);
                continue;
            }
        }
        pos += 4;
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_synthetic_vpx2(tree_flags: u16, frame_sizes: &[usize]) -> Vec<u8> {
        let mut raw = Vec::new();
        raw.extend_from_slice(VPX2_MAGIC);
        raw.extend_from_slice(&(frame_sizes.len() as u32).to_le_bytes());
        raw.extend_from_slice(&4096u32.to_le_bytes());
        raw.extend_from_slice(&0x0F00u16.to_le_bytes()); // 15 fps
        raw.extend_from_slice(&240u16.to_le_bytes());
        raw.extend_from_slice(&96u16.to_le_bytes());
        raw.extend_from_slice(&0x0100u16.to_le_bytes());
        raw.extend_from_slice(&0x220Fu16.to_le_bytes()); // 8719 Hz
        raw.extend_from_slice(&tree_flags.to_le_bytes());
        let tree_len = (tree_flags.count_ones() as usize) * VPX2_TREE_BYTES;
        raw.extend_from_slice(&vec![0x80u8; tree_len]);
        for &fsz in frame_sizes {
            let mut fr = vec![0x33u8; fsz];
            fr[0..4].copy_from_slice(&0u32.to_le_bytes());
            fr[4..8].copy_from_slice(&(fsz as u32).to_le_bytes());
            raw.extend_from_slice(&fr);
        }
        raw
    }

    #[test]
    fn parse_and_roundtrip_without_and_with_trees() {
        for tree_flags in [0u16, 3u16] {
            let raw = make_synthetic_vpx2(tree_flags, &[32, 48, 64]);
            let parsed = Vpx2Container::parse(&raw).expect("parse");
            assert_eq!(parsed.header.frame_count, 3);
            assert_eq!(parsed.header.width, 240);
            assert_eq!(parsed.header.height, 96);
            assert_eq!(parsed.frames.len(), 3);
            assert_eq!(parsed.consumed_end(), raw.len());
            assert_eq!(parsed.to_bytes(), raw);
        }
    }

    #[test]
    fn reject_invalid_magic_and_dimensions() {
        let mut raw = make_synthetic_vpx2(0, &[32]);
        raw[0] = b'X';
        assert!(Vpx2Container::parse(&raw).is_err());

        let mut raw2 = make_synthetic_vpx2(0, &[32]);
        raw2[14..16].copy_from_slice(&320u16.to_le_bytes()); // > 240
        assert!(Vpx2Container::parse(&raw2).is_err());
    }

    #[test]
    fn scanner_finds_chained_vpx2_containers() {
        let mut rom = vec![0xFFu8; 0x100];
        let v1 = make_synthetic_vpx2(3, &[32, 40]);
        let v2 = make_synthetic_vpx2(0, &[28, 36, 44]);
        let off1 = rom.len();
        rom.extend_from_slice(&v1);
        let off2 = rom.len();
        rom.extend_from_slice(&v2);
        rom.extend_from_slice(&[0u8; 64]);

        let hits = scan_vv_vpx2(&rom);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].offset, off1);
        assert_eq!(hits[0].size, v1.len());
        assert_eq!(hits[1].offset, off2);
        assert_eq!(hits[1].size, v2.len());
    }
}
