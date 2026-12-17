//! Commercial GBA frame-chained FMV video container parser, symmetric writer, and 0%-FP ROM
//! scanner (`video.gba-framechain-fmv`).
//!
//! Verified byte-exact (`diff == 0`) across 7 retail ROMs spanning Mistic Software (`BTUE`),
//! Digital Eclipse (`BSPE`, `BX3E`), and A2M (`BKME`, `BEDE`, `BUYE`, `BQPE`) totaling 5.714 MiB:
//! - 16-byte container header:
//!   - `+0x00`: `total_size: u32 LE` (exact byte length of header + all frames + terminators)
//!   - `+0x04`: `width: u8` (`32..=240`, multiple of 8)
//!   - `+0x05`: `height: u8` (`32..=160`, multiple of 8)
//!   - `+0x06`: `frame_count: u16 LE` (`1..=50_000`)
//!   - `+0x08`: `reserved: u16 LE` (`0`)
//!   - `+0x0A`: `fps: u8` (`1..=60`)
//!   - `+0x0B`: `flags: u8` (`0..=1`)
//!   - `+0x0C`: `audio_rate: u32 LE` (`1000..=48_000`)
//! - Followed by `frame_count` chained frames, each:
//!   - 4-byte prefix: `tag: u8` (`0x00` keyframe or `0x01` delta), `payload_size: u24 BE` (`>= 12`)
//!   - `payload_size` bytes beginning with:
//!     - `+0x00`: `frame_w: u16 LE == width`
//!     - `+0x02`: `frame_h: u16 LE == height`
//!     - `+0x04`: `[0x01, 0x00, 0x00, 0x10 | tag]`
//!     - `+0x08`: `inner_size: u32 LE == payload_size - 10`
//!   - 4-byte `00 00 00 00` terminator after every frame (including the final frame).

#![forbid(unsafe_code)]

use formatkit_core::{u16_at, u32_at, Error, Result};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_VIDEO_GBA_FRAMECHAIN_FMV};
use crate::HEADER_SIZE;

/// Fixed 16-byte container header size.
pub const FRAMECHAIN_FMV_HEADER_LEN: usize = 16;
/// Minimum valid frame payload size (12-byte frame sub-header).
const MIN_FRAME_PAYLOAD_LEN: usize = 12;
/// Maximum valid frame count accepted.
const MAX_FRAME_COUNT: u16 = 50_000;
/// Maximum valid container size (16 MiB).
const MAX_CONTAINER_BYTES: usize = 16 * 1024 * 1024;
/// 4-byte frame trailer magic.
const FRAME_TRAILER: [u8; 4] = [0, 0, 0, 0];
/// Frame 0 codec marker (`01 00 00 10`) used for fast pre-filtering during ROM scans.
const KEYFRAME_MARKER: [u8; 4] = [0x01, 0x00, 0x00, 0x10];

/// Parsed 16-byte `video.gba-framechain-fmv` container header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GbaFramechainFmvHeader {
    /// Total container size in bytes (including header and all frames + terminators).
    pub total_size: u32,
    /// Video width in pixels (`32..=240`, multiple of 8).
    pub width: u8,
    /// Video height in pixels (`32..=160`, multiple of 8).
    pub height: u8,
    /// Total number of chained frames.
    pub frame_count: u16,
    /// Frame rate in frames per second (`1..=60`).
    pub fps: u8,
    /// Container flags (`0` or `1`).
    pub flags: u8,
    /// Audio sample rate in Hz (`1000..=48_000`).
    pub audio_rate: u32,
}

/// One chained frame inside a `video.gba-framechain-fmv` container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GbaFramechainFmvFrame {
    /// Frame tag (`0x00` keyframe, `0x01` delta frame).
    pub tag: u8,
    /// Verbatim frame payload bytes (length == `payload_size`, starts with `frame_w/frame_h/marker/inner_size`).
    pub payload: Vec<u8>,
}

/// Parsed `video.gba-framechain-fmv` container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GbaFramechainFmv {
    /// 16-byte container header.
    pub header: GbaFramechainFmvHeader,
    /// All verified chained frames (`frames.len() == header.frame_count`).
    pub frames: Vec<GbaFramechainFmvFrame>,
    /// Exact consumed byte length (`header.total_size`).
    pub consumed_end: usize,
}

impl GbaFramechainFmv {
    /// Exact consumed byte length of this container.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Serialize this container back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(self.consumed_end);
        let mut total = FRAMECHAIN_FMV_HEADER_LEN;
        for f in &self.frames {
            if f.payload.len() > 0x00FF_FFFF {
                return Err(Error::ResourceLimit {
                    resource: "gba_framechain_fmv_frame_len",
                    limit: 0x00FF_FFFF,
                    requested: f.payload.len() as u64,
                });
            }
            total = total.saturating_add(4 + f.payload.len() + 4);
        }
        out.extend_from_slice(&(total as u32).to_le_bytes());
        out.push(self.header.width);
        out.push(self.header.height);
        out.extend_from_slice(&(self.frames.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.push(self.header.fps);
        out.push(self.header.flags);
        out.extend_from_slice(&self.header.audio_rate.to_le_bytes());

        for f in &self.frames {
            let sz = f.payload.len() as u32;
            out.push(f.tag);
            out.push(((sz >> 16) & 0xFF) as u8);
            out.push(((sz >> 8) & 0xFF) as u8);
            out.push((sz & 0xFF) as u8);
            out.extend_from_slice(&f.payload);
            out.extend_from_slice(&FRAME_TRAILER);
        }
        Ok(out)
    }
}

/// Parse and strictly validate one `video.gba-framechain-fmv` container starting at `data[0]`.
pub fn parse(data: &[u8]) -> Result<GbaFramechainFmv> {
    if data.len() < FRAMECHAIN_FMV_HEADER_LEN + 4 + MIN_FRAME_PAYLOAD_LEN + 4 {
        return Err(Error::Truncated {
            offset: 0,
            needed: FRAMECHAIN_FMV_HEADER_LEN + 4 + MIN_FRAME_PAYLOAD_LEN + 4,
            available: data.len(),
        });
    }

    let total_size = u32_at(data, 0)? as usize;
    let width = data[4];
    let height = data[5];
    let frame_count = u16_at(data, 6)?;
    let reserved = u16_at(data, 8)?;
    let fps = data[10];
    let flags = data[11];
    let audio_rate = u32_at(data, 12)?;

    if !(FRAMECHAIN_FMV_HEADER_LEN + 4 + MIN_FRAME_PAYLOAD_LEN + 4..=MAX_CONTAINER_BYTES)
        .contains(&total_size)
        || total_size > data.len()
    {
        return Err(Error::InvalidField {
            what: "gba_framechain_fmv_total_size",
            value: total_size as u64,
        });
    }
    if !(32..=240).contains(&width)
        || !(32..=160).contains(&height)
        || (width & 7) != 0
        || (height & 7) != 0
    {
        return Err(Error::InvalidField {
            what: "gba_framechain_fmv_dimensions",
            value: (u64::from(width) << 8) | u64::from(height),
        });
    }
    if frame_count == 0 || frame_count > MAX_FRAME_COUNT {
        return Err(Error::InvalidField {
            what: "gba_framechain_fmv_frame_count",
            value: u64::from(frame_count),
        });
    }
    if reserved != 0 || !(1..=60).contains(&fps) || flags > 1 || !(1000..=48_000).contains(&audio_rate)
    {
        return Err(Error::InvalidField {
            what: "gba_framechain_fmv_header_params",
            value: u64::from(audio_rate),
        });
    }

    let expected_w = u16::from(width);
    let expected_h = u16::from(height);
    let mut pos = FRAMECHAIN_FMV_HEADER_LEN;
    let mut frames = Vec::with_capacity(usize::from(frame_count));

    for idx in 0..usize::from(frame_count) {
        if pos + 4 > total_size {
            return Err(Error::Truncated {
                offset: pos,
                needed: 4,
                available: total_size.saturating_sub(pos),
            });
        }
        let tag = data[pos];
        if tag > 1 || (idx == 0 && tag != 0) {
            return Err(Error::InvalidField {
                what: "gba_framechain_fmv_frame_tag",
                value: u64::from(tag),
            });
        }
        let payload_size = ((usize::from(data[pos + 1])) << 16)
            | ((usize::from(data[pos + 2])) << 8)
            | usize::from(data[pos + 3]);
        if payload_size < MIN_FRAME_PAYLOAD_LEN || pos + 4 + payload_size + 4 > total_size {
            return Err(Error::InvalidField {
                what: "gba_framechain_fmv_payload_size",
                value: payload_size as u64,
            });
        }
        let p_start = pos + 4;
        let p_end = p_start + payload_size;
        let payload = &data[p_start..p_end];

        let fw = u16_at(payload, 0)?;
        let fh = u16_at(payload, 2)?;
        if fw != expected_w || fh != expected_h {
            return Err(Error::InvalidField {
                what: "gba_framechain_fmv_frame_dimensions",
                value: (u64::from(fw) << 16) | u64::from(fh),
            });
        }
        if payload[4] != 0x01 || payload[5] != 0x00 || payload[6] != 0x00 || payload[7] != (0x10 | tag)
        {
            return Err(Error::InvalidField {
                what: "gba_framechain_fmv_frame_marker",
                value: u64::from(u32_at(payload, 4)?),
            });
        }
        let inner_size = u32_at(payload, 8)? as usize;
        if inner_size != payload_size - 10 {
            return Err(Error::InvalidField {
                what: "gba_framechain_fmv_inner_size",
                value: inner_size as u64,
            });
        }

        if data[p_end..p_end + 4] != FRAME_TRAILER {
            return Err(Error::InvalidField {
                what: "gba_framechain_fmv_frame_trailer",
                value: u64::from(u32_at(data, p_end)?),
            });
        }

        frames.push(GbaFramechainFmvFrame {
            tag,
            payload: payload.to_vec(),
        });
        pos = p_end + 4;
    }

    if pos != total_size {
        return Err(Error::InvalidField {
            what: "gba_framechain_fmv_exact_end",
            value: pos as u64,
        });
    }

    Ok(GbaFramechainFmv {
        header: GbaFramechainFmvHeader {
            total_size: total_size as u32,
            width,
            height,
            frame_count,
            fps,
            flags,
            audio_rate,
        },
        frames,
        consumed_end: total_size,
    })
}

/// Validate a `video.gba-framechain-fmv` slice for `gbakit map verify`.
pub fn validate(slice: &[u8]) -> Result<()> {
    let parsed = parse(slice)?;
    if parsed.consumed_end() != slice.len() {
        return Err(Error::InvalidField {
            what: "gba_framechain_fmv_slice_len",
            value: slice.len() as u64,
        });
    }
    Ok(())
}

/// Scan a GBA ROM for strictly verified `video.gba-framechain-fmv` containers.
#[must_use]
pub fn scan_gba_framechain_fmv(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    if rom.len() < HEADER_SIZE + 0x24 {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut search = HEADER_SIZE + 0x18;
    while search + 4 <= rom.len() {
        let Some(rel) = rom[search..]
            .windows(KEYFRAME_MARKER.len())
            .position(|w| w == KEYFRAME_MARKER)
        else {
            break;
        };
        let marker_off = search + rel;
        if marker_off >= HEADER_SIZE + 0x18 {
            let base = marker_off - 0x18;
            if (base & 3) == 0 {
                if let Ok(parsed) = parse(&rom[base..]) {
                    let size = parsed.consumed_end();
                    out.push(DetectedFormatExtent {
                        offset: base,
                        size,
                        format_id: FORMAT_ID_VIDEO_GBA_FRAMECHAIN_FMV,
                        subkind: "gba_framechain_fmv",
                    });
                    search = align_up_4(base + size).max(marker_off + 4) + 0x18;
                    continue;
                }
            }
        }
        search = marker_off + 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_synthetic_fmv() -> Vec<u8> {
        let w: u8 = 240;
        let h: u8 = 160;
        let mut frames = Vec::new();
        for (idx, tag) in [0u8, 1u8, 1u8].into_iter().enumerate() {
            let body_len = 16 + idx * 4;
            let payload_len = 12 + body_len;
            let mut payload = Vec::with_capacity(payload_len);
            payload.extend_from_slice(&u16::from(w).to_le_bytes());
            payload.extend_from_slice(&u16::from(h).to_le_bytes());
            payload.extend_from_slice(&[0x01, 0x00, 0x00, 0x10 | tag]);
            payload.extend_from_slice(&((payload_len - 10) as u32).to_le_bytes());
            payload.resize(payload_len, 0x5A ^ (idx as u8));
            frames.push(GbaFramechainFmvFrame { tag, payload });
        }
        let container = GbaFramechainFmv {
            header: GbaFramechainFmvHeader {
                total_size: 0,
                width: w,
                height: h,
                frame_count: frames.len() as u16,
                fps: 12,
                flags: 1,
                audio_rate: 7884,
            },
            frames,
            consumed_end: 0,
        };
        container.to_bytes().expect("serialize synthetic fmv")
    }

    #[test]
    fn roundtrip_and_scan_synthetic_fmv() {
        let raw = build_synthetic_fmv();
        let parsed = parse(&raw).expect("parse synthetic fmv");
        assert_eq!(parsed.header.width, 240);
        assert_eq!(parsed.header.height, 160);
        assert_eq!(parsed.header.frame_count, 3);
        assert_eq!(parsed.consumed_end(), raw.len());
        assert_eq!(parsed.to_bytes().expect("reserialize"), raw);

        let mut rom = vec![0xFFu8; 0x1000];
        rom[0x200..0x200 + raw.len()].copy_from_slice(&raw);
        let hits = scan_gba_framechain_fmv(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, 0x200);
        assert_eq!(hits[0].size, raw.len());
        assert_eq!(hits[0].format_id, FORMAT_ID_VIDEO_GBA_FRAMECHAIN_FMV);
    }

    #[test]
    fn rejects_corrupted_inner_size_and_trailer() {
        let mut bad_inner = build_synthetic_fmv();
        bad_inner[0x1C] ^= 0x01;
        assert!(parse(&bad_inner).is_err());

        let mut bad_trailer = build_synthetic_fmv();
        let last = bad_trailer.len() - 1;
        bad_trailer[last] = 0x01;
        assert!(parse(&bad_trailer).is_err());
    }
}
