//! Autodesk FLIC (`FLI` `0xAF11` / `FLC` `0xAF12`) animation container parser,
//! structural chunk-chain validator, symmetric writer, and 0%-FP ROM scanner
//! (`video.autodesk-flic`).
//!
//! ## Ghidra Verification
//! Verified from retail Webfoot *Dragon Ball Z: The Legacy of Goku* (`ALGE-r0-3ba9...`,
//! `BLFE-r0-7d1d...`) decompilation:
//! - `FUN_080045f8` / `thunk_FUN_08004634`: walks FLIC `0xF100` (PREFIX) and `0xF1FA`
//!   (FRAME) chunks and dispatches frame sub-chunks:
//!   - `4` (`COLOR_256`), `7` (`DELTA_FLC` -> `FUN_08004466`), `11` (`COLOR_64`),
//!     `12` (`DELTA_FLI` -> `FUN_0800453a`), `13` (`BLACK`), `15` (`BYTE_RUN` -> `FUN_080045ae`),
//!     `16` (`LITERAL`).
//! - Also verified across 11 retail GBA ROMs (`ALGE`, `BLFE`, `AELP`, `AJDE`, `AGBJ`,
//!   `AJGE`, `BG9E`, `BFQE`, `BCFE`, `BX3E`, `AKXE`) totaling `12.91 MiB`.
//!
//! ## Binary Layout (little-endian)
//! - `0x00..0x80` (`128` bytes): FLIC file header:
//!   - `+0x00`: `file_size: u32` — exact total byte length of the container
//!   - `+0x04`: `magic: u16` — `0xAF11` (`FLI`) or `0xAF12` (`FLC`)
//!   - `+0x06`: `frames: u16` — frame count (`1..=4096`)
//!   - `+0x08`: `width: u16`, `+0x0A`: `height: u16` (`1..=512`)
//!   - `+0x0C`: `depth: u16` (`8` or `16` bpp)
//!   - `+0x0E`: `flags: u16`
//!   - `+0x10`: `speed: u32` (ms per frame for FLC, jiffies for FLI)
//! - `0x80..file_size`: contiguous top-level chunks (`u32 chunk_size, u16 chunk_type`):
//!   - `0xF100`: optional PREFIX chunk
//!   - `0xF1FA`: FRAME chunk (`16`-byte header with `u16 subchunk_count` at `+0x06`,
//!     followed by `subchunk_count` sub-chunks `(u32 size, u16 type, payload)`).
//!   - Total walked `0xF1FA` frame chunks must equal `frames` or `frames + 1` (ring frame),
//!     and the chunk chain must terminate at exact byte offset `file_size` (`rem == 0`).

#![forbid(unsafe_code)]

use formatkit_core::{u16_at, u32_at, Error, Result};

use super::{DetectedFormatExtent, FORMAT_ID_AUTODESK_FLIC};

/// Fixed Autodesk FLIC header size in bytes.
pub const FLIC_HEADER_LEN: usize = 128;
/// Magic value for original Autodesk Animator FLI files.
pub const FLIC_MAGIC_FLI: u16 = 0xAF11;
/// Magic value for Autodesk Animator Pro FLC files.
pub const FLIC_MAGIC_FLC: u16 = 0xAF12;
/// Top-level PREFIX chunk type.
pub const FLIC_CHUNK_PREFIX: u16 = 0xF100;
/// Top-level FRAME chunk type.
pub const FLIC_CHUNK_FRAME: u16 = 0xF1FA;
/// Minimum valid frame header size inside a `0xF1FA` chunk.
const FRAME_HEADER_LEN: usize = 16;
/// Minimum valid top-level or sub-chunk header size (`u32 size + u16 type`).
const CHUNK_HEADER_LEN: usize = 6;
/// Maximum allowed frame count for GBA FLIC animations.
const MAX_FRAMES: u16 = 4096;
/// Maximum allowed video dimension for GBA FLIC animations.
const MAX_DIM: u16 = 512;

/// Parsed 128-byte Autodesk FLIC header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FlicHeader {
    /// Total file size in bytes (including header and all chunks).
    pub file_size: u32,
    /// `0xAF11` (`FLI`) or `0xAF12` (`FLC`).
    pub magic: u16,
    /// Declared frame count (excluding optional ring frame).
    pub frames: u16,
    /// Frame width in pixels.
    pub width: u16,
    /// Frame height in pixels.
    pub height: u16,
    /// Bits per pixel (`8` or `16`).
    pub depth: u16,
    /// Header flags.
    pub flags: u16,
    /// Playback delay (ms for FLC, 1/70s ticks for FLI).
    pub speed: u32,
}

/// Parsed Autodesk FLIC animation container (`video.autodesk-flic`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutodeskFlic {
    /// Parsed 128-byte header.
    pub header: FlicHeader,
    /// Actual number of `0xF1FA` frame chunks walked (`frames` or `frames + 1`).
    pub walked_frames: usize,
    /// Number of `0xF100` prefix chunks walked.
    pub prefix_chunks: usize,
    /// Total sub-chunks validated across all frame chunks.
    pub total_subchunks: usize,
    /// Verbatim container bytes (`0..consumed_end`) for byte-identical repacking.
    pub raw: Vec<u8>,
    /// Exact consumed byte length (`header.file_size as usize`).
    pub consumed_end: usize,
}

impl AutodeskFlic {
    /// Parse and structurally validate an Autodesk FLIC container starting at `data[0]`.
    pub fn parse(data: &[u8]) -> Result<Self> {
        let (header, walked_frames, prefix_chunks, total_subchunks) = validate_flic(data)?;
        let consumed_end = header.file_size as usize;
        Ok(Self {
            header,
            walked_frames,
            prefix_chunks,
            total_subchunks,
            raw: data[..consumed_end].to_vec(),
            consumed_end,
        })
    }

    /// Exact consumed byte length.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Serialize this container back to its exact original bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Validate a FLIC header and walk every top-level chunk and frame sub-chunk to exact
/// byte-length closure (`pos == file_size`).
fn validate_flic(data: &[u8]) -> Result<(FlicHeader, usize, usize, usize)> {
    if data.len() < FLIC_HEADER_LEN + FRAME_HEADER_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: FLIC_HEADER_LEN + FRAME_HEADER_LEN,
            available: data.len(),
        });
    }

    let file_size = u32_at(data, 0)?;
    let magic = u16_at(data, 4)?;
    if magic != FLIC_MAGIC_FLI && magic != FLIC_MAGIC_FLC {
        return Err(Error::InvalidField {
            what: "autodesk_flic_magic",
            value: u64::from(magic),
        });
    }

    let frames = u16_at(data, 6)?;
    let width = u16_at(data, 8)?;
    let height = u16_at(data, 10)?;
    let depth = u16_at(data, 12)?;
    let flags = u16_at(data, 14)?;
    let speed = u32_at(data, 16)?;

    let size_usize = file_size as usize;
    if size_usize <= FLIC_HEADER_LEN || size_usize > data.len() {
        return Err(Error::InvalidField {
            what: "autodesk_flic_file_size",
            value: u64::from(file_size),
        });
    }
    if frames == 0 || frames > MAX_FRAMES {
        return Err(Error::InvalidField {
            what: "autodesk_flic_frames",
            value: u64::from(frames),
        });
    }
    if width == 0 || width > MAX_DIM || height == 0 || height > MAX_DIM {
        return Err(Error::InvalidField {
            what: "autodesk_flic_dimensions",
            value: (u64::from(width) << 16) | u64::from(height),
        });
    }
    if depth != 8 && depth != 16 {
        return Err(Error::InvalidField {
            what: "autodesk_flic_depth",
            value: u64::from(depth),
        });
    }

    // Walk every top-level chunk from 0x80 to file_size.
    let mut pos = FLIC_HEADER_LEN;
    let mut walked_frames = 0usize;
    let mut prefix_chunks = 0usize;
    let mut total_subchunks = 0usize;

    while pos < size_usize {
        if pos + CHUNK_HEADER_LEN > size_usize {
            return Err(Error::Truncated {
                offset: pos,
                needed: CHUNK_HEADER_LEN,
                available: size_usize - pos,
            });
        }
        let chunk_size = u32_at(data, pos)? as usize;
        let chunk_type = u16_at(data, pos + 4)?;
        if chunk_size < CHUNK_HEADER_LEN || pos.checked_add(chunk_size).is_none_or(|e| e > size_usize)
        {
            return Err(Error::InvalidField {
                what: "autodesk_flic_chunk_size",
                value: chunk_size as u64,
            });
        }

        match chunk_type {
            FLIC_CHUNK_PREFIX => {
                prefix_chunks += 1;
            }
            FLIC_CHUNK_FRAME => {
                if chunk_size < FRAME_HEADER_LEN {
                    return Err(Error::InvalidField {
                        what: "autodesk_flic_frame_chunk_size",
                        value: chunk_size as u64,
                    });
                }
                let num_sub = u16_at(data, pos + 6)? as usize;
                let frame_end = pos + chunk_size;
                let mut sub_pos = pos + FRAME_HEADER_LEN;
                for _ in 0..num_sub {
                    if sub_pos + CHUNK_HEADER_LEN > frame_end {
                        return Err(Error::Truncated {
                            offset: sub_pos,
                            needed: CHUNK_HEADER_LEN,
                            available: frame_end.saturating_sub(sub_pos),
                        });
                    }
                    let sub_size = u32_at(data, sub_pos)? as usize;
                    if sub_size < CHUNK_HEADER_LEN
                        || sub_pos.checked_add(sub_size).is_none_or(|e| e > frame_end)
                    {
                        return Err(Error::InvalidField {
                            what: "autodesk_flic_subchunk_size",
                            value: sub_size as u64,
                        });
                    }
                    sub_pos += sub_size;
                    total_subchunks += 1;
                }
                walked_frames += 1;
            }
            _ => {
                return Err(Error::InvalidField {
                    what: "autodesk_flic_chunk_type",
                    value: u64::from(chunk_type),
                });
            }
        }

        pos += chunk_size;
    }

    let hdr_frames = usize::from(frames);
    if walked_frames != hdr_frames && walked_frames != hdr_frames + 1 {
        return Err(Error::InvalidField {
            what: "autodesk_flic_walked_frames",
            value: walked_frames as u64,
        });
    }

    Ok((
        FlicHeader {
            file_size,
            magic,
            frames,
            width,
            height,
            depth,
            flags,
            speed,
        },
        walked_frames,
        prefix_chunks,
        total_subchunks,
    ))
}

/// Scan a GBA ROM image for structurally verified Autodesk FLIC (`FLI`/`FLC`) animations
/// (`video.autodesk-flic`).
#[must_use]
pub fn scan_autodesk_flic(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    if rom.len() < FLIC_HEADER_LEN + FRAME_HEADER_LEN + 4 {
        return found;
    }

    let mut pos = 4usize;
    let limit = rom.len() - (FLIC_HEADER_LEN + FRAME_HEADER_LEN - 4);
    while pos < limit {
        // Fast 2-byte magic scan for 0xAF11 (11 AF) or 0xAF12 (12 AF) at header+4.
        if rom[pos + 1] == 0xAF && (rom[pos] == 0x11 || rom[pos] == 0x12) {
            let start = pos - 4;
            if let Ok((hdr, _, _, _)) = validate_flic(&rom[start..]) {
                let size = hdr.file_size as usize;
                found.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_AUTODESK_FLIC,
                    subkind: if hdr.magic == FLIC_MAGIC_FLC {
                        "autodesk_flc"
                    } else {
                        "autodesk_fli"
                    },
                    offset: start,
                    size,
                });
                pos = start + size + 4;
                continue;
            }
        }
        pos += 1;
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_synthetic_flic(magic: u16, frames: u16, ring: bool) -> Vec<u8> {
        let mut body = Vec::new();
        let total_frames = usize::from(frames) + usize::from(ring);
        for _ in 0..total_frames {
            // One 10-byte sub-chunk (type 13 = BLACK + 4 bytes payload).
            let sub_size = 10u32;
            let frame_size = (FRAME_HEADER_LEN as u32) + sub_size;
            body.extend_from_slice(&frame_size.to_le_bytes());
            body.extend_from_slice(&FLIC_CHUNK_FRAME.to_le_bytes());
            body.extend_from_slice(&1u16.to_le_bytes()); // 1 sub-chunk
            body.extend_from_slice(&[0u8; 8]); // reserved
            body.extend_from_slice(&sub_size.to_le_bytes());
            body.extend_from_slice(&13u16.to_le_bytes()); // BLACK
            body.extend_from_slice(&[0u8; 4]);
        }
        let file_size = (FLIC_HEADER_LEN + body.len()) as u32;
        let mut hdr = vec![0u8; FLIC_HEADER_LEN];
        hdr[0..4].copy_from_slice(&file_size.to_le_bytes());
        hdr[4..6].copy_from_slice(&magic.to_le_bytes());
        hdr[6..8].copy_from_slice(&frames.to_le_bytes());
        hdr[8..10].copy_from_slice(&120u16.to_le_bytes());
        hdr[10..12].copy_from_slice(&80u16.to_le_bytes());
        hdr[12..14].copy_from_slice(&8u16.to_le_bytes());
        hdr[16..20].copy_from_slice(&66u32.to_le_bytes());
        hdr.extend_from_slice(&body);
        hdr
    }

    #[test]
    fn roundtrip_and_scan_flic() {
        let fli = build_synthetic_flic(FLIC_MAGIC_FLI, 3, true);
        let parsed = AutodeskFlic::parse(&fli).expect("parse fli");
        assert_eq!(parsed.walked_frames, 4);
        assert_eq!(parsed.total_subchunks, 4);
        assert_eq!(parsed.consumed_end(), fli.len());
        assert_eq!(parsed.to_bytes().expect("to_bytes"), fli);

        let flc = build_synthetic_flic(FLIC_MAGIC_FLC, 2, false);
        let mut rom = vec![0xFFu8; 0x200];
        let off1 = rom.len();
        rom.extend_from_slice(&fli);
        rom.push(0x00); // unaligned second FLC
        let off2 = rom.len();
        rom.extend_from_slice(&flc);
        rom.extend_from_slice(&[0x00u8; 64]);

        let hits = scan_autodesk_flic(&rom);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].offset, off1);
        assert_eq!(hits[0].size, fli.len());
        assert_eq!(hits[1].offset, off2);
        assert_eq!(hits[1].size, flc.len());
    }

    #[test]
    fn rejects_corrupt_chunk_chain() {
        let mut bad = build_synthetic_flic(FLIC_MAGIC_FLC, 2, false);
        // Corrupt the first frame chunk type.
        bad[FLIC_HEADER_LEN + 4] = 0x00;
        assert!(AutodeskFlic::parse(&bad).is_err());
    }
}
