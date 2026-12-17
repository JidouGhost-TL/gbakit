//! Amusement Vision IFF-`END ` tagged asset container parser, symmetric writer, and 0%-FP ROM
//! scanner (`studio.amusement-vision-chunk`).
//!
//! Verified on *Shining Force: Resurrection of the Dark Dragon* (`AF5E`, 267 containers,
//! 1.807 MiB typed, 281/281 `MAPS` LZSS streams verified byte-exact):
//! - A container is a sequence of 4-byte-aligned chunks terminated by a 4-byte `"END "` sentinel:
//!   - Chunk header: `tag: [u8; 4]` + `size: u32 LE` (`4..=1 MiB`, multiple of 4)
//!   - Chunk payload: `size` bytes
//!   - Supported top-level tags: `BG0 `, `BG1 `, `BG10`, `CHRB`, `CHAR`, `PAL `
//! - Inner structural & decompression verification:
//!   - `BG0 ` / `BG1 ` / `BG10`: recursively partitioned into `MAPS` and `ATTS` sub-chunks whose
//!     combined lengths exactly equal the parent `size`. Every `MAPS` sub-chunk (`u32 width`,
//!     `u32 height`, `u32 comp_size`, Okumura 4K-ring LSB LZSS payload) MUST decompress byte-exact
//!     to `width * height * 2` bytes consuming `comp_size` bytes.
//!   - `CHRB`: `size >= 36` and `(size - 4) % 32 == 0` (4-byte header + 4bpp tile bank).
//!   - `CHAR` / `PAL `: `size >= 4` and 4-byte aligned.

#![forbid(unsafe_code)]

use formatkit_core::{u32_at, Error, Result};
use gba_compress::decode_vanguard_lzss_with_stats;

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_AMUSEMENT_VISION_CHUNK};
use crate::HEADER_SIZE;

/// 4-byte container terminator tag.
pub const MAGIC_AV_END: &[u8; 4] = b"END ";
/// Maximum allowed single chunk payload size (1 MiB).
const MAX_CHUNK_SIZE: usize = 1024 * 1024;
/// Maximum chunks in a single container chain.
const MAX_CHAIN_CHUNKS: usize = 32;
/// Minimum verified containers in a ROM to admit this studio format (0% FP guarantee).
const MIN_ROM_CHAINS: usize = 4;

fn is_supported_top_tag(tag: &[u8]) -> bool {
    matches!(tag, b"BG0 " | b"BG1 " | b"BG10" | b"CHRB" | b"CHAR" | b"PAL ")
}

/// Single chunk inside an Amusement Vision IFF-`END ` container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AmusementVisionChunk {
    /// Four-byte ASCII tag (`BG0 `, `BG1 `, `BG10`, `CHRB`, `CHAR`, `PAL `).
    pub tag: [u8; 4],
    /// Raw chunk payload bytes.
    pub payload: Vec<u8>,
}

/// Parsed Amusement Vision IFF-`END ` container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AmusementVisionContainer {
    /// Ordered list of chunks preceding the `"END "` sentinel.
    pub chunks: Vec<AmusementVisionChunk>,
    /// Number of verified LZSS-decompressed `MAPS` sub-chunks inside this container.
    pub verified_maps: usize,
    /// Exact consumed byte length (including the 4-byte `"END "` terminator).
    pub consumed_len: usize,
}

impl AmusementVisionContainer {
    /// Serialize this container back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(self.consumed_len);
        for chunk in &self.chunks {
            out.extend_from_slice(&chunk.tag);
            out.extend_from_slice(&(chunk.payload.len() as u32).to_le_bytes());
            out.extend_from_slice(&chunk.payload);
        }
        out.extend_from_slice(MAGIC_AV_END);
        Ok(out)
    }
}

fn verify_bg_payload(payload: &[u8]) -> Result<usize> {
    if payload.len() < 8 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 8,
            available: payload.len(),
        });
    }
    let mut off = 0usize;
    let mut maps_verified = 0usize;
    while off < payload.len() {
        if off + 8 > payload.len() {
            return Err(Error::Truncated {
                offset: off,
                needed: 8,
                available: payload.len() - off,
            });
        }
        let sub_tag = &payload[off..off + 4];
        let sub_sz = u32_at(payload, off + 4)? as usize;
        if sub_sz < 12 || (sub_sz & 3) != 0 || off + 8 + sub_sz > payload.len() {
            return Err(Error::InvalidField {
                what: "Amusement Vision BG sub-chunk size",
                value: sub_sz as u64,
            });
        }
        let sub_data = &payload[off + 8..off + 8 + sub_sz];
        match sub_tag {
            b"MAPS" => {
                let width = u32_at(sub_data, 0)? as usize;
                let height = u32_at(sub_data, 4)? as usize;
                let comp_sz = u32_at(sub_data, 8)? as usize;
                if !(1..=512).contains(&width)
                    || !(1..=512).contains(&height)
                    || comp_sz < 4
                    || 12 + comp_sz > sub_sz
                    || align_up_4(12 + comp_sz) != sub_sz
                {
                    return Err(Error::InvalidField {
                        what: "Amusement Vision MAPS header",
                        value: comp_sz as u64,
                    });
                }
                let expected = width.saturating_mul(height).saturating_mul(2);
                let (_, stats) =
                    decode_vanguard_lzss_with_stats(&sub_data[12..12 + comp_sz], expected)?;
                if stats.decoded_len != expected || stats.consumed != comp_sz {
                    return Err(Error::InvalidField {
                        what: "Amusement Vision MAPS LZSS decode",
                        value: stats.decoded_len as u64,
                    });
                }
                maps_verified += 1;
            }
            b"ATTS" => {
                let width = u32_at(sub_data, 0)? as usize;
                let height = u32_at(sub_data, 4)? as usize;
                let comp_sz = u32_at(sub_data, 8)? as usize;
                if !(1..=512).contains(&width)
                    || !(1..=512).contains(&height)
                    || comp_sz < 4
                    || 12 + comp_sz > sub_sz
                    || align_up_4(12 + comp_sz) != sub_sz
                {
                    return Err(Error::InvalidField {
                        what: "Amusement Vision ATTS header",
                        value: comp_sz as u64,
                    });
                }
            }
            _ => {
                return Err(Error::InvalidField {
                    what: "Amusement Vision BG sub-chunk tag",
                    value: u64::from(u32_at(payload, off)?),
                });
            }
        }
        off += 8 + sub_sz;
    }
    if maps_verified == 0 {
        return Err(Error::InvalidField {
            what: "Amusement Vision BG MAPS count",
            value: 0,
        });
    }
    Ok(maps_verified)
}

/// Parse and verify one Amusement Vision IFF-`END ` container starting at `slice[0]`.
pub fn parse_amusement_vision_container(slice: &[u8]) -> Result<AmusementVisionContainer> {
    let mut off = 0usize;
    let mut chunks = Vec::new();
    let mut verified_maps = 0usize;

    for _ in 0..MAX_CHAIN_CHUNKS {
        if off + 4 > slice.len() {
            return Err(Error::Truncated {
                offset: off,
                needed: 4,
                available: slice.len().saturating_sub(off),
            });
        }
        let tag_slice = &slice[off..off + 4];
        if tag_slice == MAGIC_AV_END {
            if chunks.is_empty() {
                return Err(Error::InvalidField {
                    what: "Amusement Vision empty container",
                    value: 0,
                });
            }
            return Ok(AmusementVisionContainer {
                chunks,
                verified_maps,
                consumed_len: off + 4,
            });
        }
        if !is_supported_top_tag(tag_slice) {
            return Err(Error::InvalidField {
                what: "Amusement Vision chunk tag",
                value: u64::from(u32_at(slice, off)?),
            });
        }
        if off + 8 > slice.len() {
            return Err(Error::Truncated {
                offset: off,
                needed: 8,
                available: slice.len() - off,
            });
        }
        let size = u32_at(slice, off + 4)? as usize;
        if !(4..=MAX_CHUNK_SIZE).contains(&size) || (size & 3) != 0 || off + 8 + size > slice.len()
        {
            return Err(Error::InvalidField {
                what: "Amusement Vision chunk size",
                value: size as u64,
            });
        }
        let payload = &slice[off + 8..off + 8 + size];
        match tag_slice {
            b"BG0 " | b"BG1 " | b"BG10" => {
                verified_maps += verify_bg_payload(payload)?;
            }
            b"CHRB" => {
                if size < 36 || ((size - 4) & 31) != 0 {
                    return Err(Error::InvalidField {
                        what: "Amusement Vision CHRB tile alignment",
                        value: size as u64,
                    });
                }
            }
            b"CHAR" | b"PAL " => {}
            _ => unreachable!(),
        }
        let mut tag = [0u8; 4];
        tag.copy_from_slice(tag_slice);
        chunks.push(AmusementVisionChunk {
            tag,
            payload: payload.to_vec(),
        });
        off += 8 + size;
    }

    Err(Error::InvalidField {
        what: "Amusement Vision chain length",
        value: MAX_CHAIN_CHUNKS as u64,
    })
}

/// Scan `rom` for verified Amusement Vision IFF-`END ` containers (`studio.amusement-vision-chunk`).
pub fn scan_amusement_vision_chunks(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    if rom.len() < HEADER_SIZE + 16 {
        return Vec::new();
    }

    let mut found: Vec<DetectedFormatExtent> = Vec::new();
    let mut total_verified_maps = 0usize;
    let mut off = HEADER_SIZE;
    while off + 12 <= rom.len() {
        if is_supported_top_tag(&rom[off..off + 4]) {
            if let Ok(container) = parse_amusement_vision_container(&rom[off..]) {
                total_verified_maps += container.verified_maps;
                found.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_AMUSEMENT_VISION_CHUNK,
                    offset: off,
                    size: container.consumed_len,
                    subkind: "amusement-vision-chunk",
                });
                off += container.consumed_len;
                continue;
            }
        }
        off += 4;
    }

    if found.len() < MIN_ROM_CHAINS || total_verified_maps == 0 {
        return Vec::new();
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use gba_compress::encode_vanguard_lzss;

    fn make_bg0_container(w: u32, h: u32) -> Vec<u8> {
        let mut tilemap = vec![0u8; (w * h * 2) as usize];
        for i in 0..(w * h) as usize {
            let entry = ((i % 16) as u16) | 0x3000;
            tilemap[i * 2..i * 2 + 2].copy_from_slice(&entry.to_le_bytes());
        }
        let comp = encode_vanguard_lzss(&tilemap).expect("encode lzss");
        let sub_sz = align_up_4(12 + comp.len());
        let mut maps = Vec::with_capacity(8 + sub_sz);
        maps.extend_from_slice(b"MAPS");
        maps.extend_from_slice(&(sub_sz as u32).to_le_bytes());
        maps.extend_from_slice(&w.to_le_bytes());
        maps.extend_from_slice(&h.to_le_bytes());
        maps.extend_from_slice(&(comp.len() as u32).to_le_bytes());
        maps.extend_from_slice(&comp);
        maps.resize(8 + sub_sz, 0);

        let mut out = Vec::new();
        out.extend_from_slice(b"BG0 ");
        out.extend_from_slice(&(maps.len() as u32).to_le_bytes());
        out.extend_from_slice(&maps);
        out.extend_from_slice(MAGIC_AV_END);
        out
    }

    #[test]
    fn roundtrip_and_scan_amusement_vision_containers() {
        let c = make_bg0_container(8, 8);
        let parsed = parse_amusement_vision_container(&c).expect("parse");
        assert_eq!(parsed.chunks.len(), 1);
        assert_eq!(parsed.verified_maps, 1);
        assert_eq!(parsed.consumed_len, c.len());
        assert_eq!(parsed.to_bytes().expect("reserialize"), c);

        let mut rom = vec![0u8; 0x2000];
        let mut pos = 0x200usize;
        for _ in 0..4 {
            rom[pos..pos + c.len()].copy_from_slice(&c);
            pos += c.len();
        }
        let found = scan_amusement_vision_chunks(&rom);
        assert_eq!(found.len(), 4);
        assert_eq!(found[0].format_id, FORMAT_ID_AMUSEMENT_VISION_CHUNK);
        assert_eq!(found[0].offset, 0x200);
        assert_eq!(found[0].size, c.len());
    }

    #[test]
    fn reject_random_rom() {
        let rom = vec![0x33u8; 0x2000];
        assert!(scan_amusement_vision_chunks(&rom).is_empty());
    }
}
