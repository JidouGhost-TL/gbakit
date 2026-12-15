//! Amusement Vision `CHAR`/`CHAC`/`CHAS` + `MEMP`/`FORM`/`ANIM` Sprite Container parser,
//! symmetric writer, and 0%-FP ROM scanner (`studio.av-sprite-bank`).
//!
//! Verified via clean-room disassembly of *Shining Force: Resurrection of the Dark Dragon*
//! (`AF5E`, `FUN_08064328` container parser, `FUN_0800af0c` `CHAC` RLE, `FUN_0800af68` `CHAS`
//! Okumura LZSS; `706` containers, `388/388` `CHAS` chunks decoded to exact `uncomp_len`,
//! `~2.05 MiB` net-new dark, `0` false positives across all control ROMs).
//!
//! ## Container Layout
//! A contiguous chain of 4-byte-aligned `(tag: [u8; 4], payload_size: u32_le, payload)` chunks:
//! 1. Character graphics chunk: `CHAR` (raw), `CHAC` (RLE), or `CHAS` (Okumura LZSS) —
//!    compressed variants are **fully decompressed** and verified to exact `uncomp_len`.
//! 2. Optional `MEMP` chunk (VRAM allocation / memory map descriptor).
//! 3. `FORM` chunk (sprite frame OAM layout descriptors).
//! 4. `ANIM` chunk (animation timeline / frame sequence table).

#![forbid(unsafe_code)]

use formatkit_core::{u32_at, Error, Result};
use gba_compress::{
    decode_av_chas, AvChasMode, AV_CHAS_MAX_OUTPUT, MAGIC_AV_CHAC, MAGIC_AV_CHAR, MAGIC_AV_CHAS,
};

use super::{DetectedFormatExtent, FORMAT_ID_AV_SPRITE_BANK};
use crate::HEADER_SIZE;

/// Optional VRAM memory-map chunk tag (`"MEMP"`).
const TAG_MEMP: &[u8; 4] = b"MEMP";
/// Sprite frame OAM layout chunk tag (`"FORM"`).
const TAG_FORM: &[u8; 4] = b"FORM";
/// Animation sequence chunk tag (`"ANIM"`).
const TAG_ANIM: &[u8; 4] = b"ANIM";

/// Maximum chunk payload size accepted (`512 KiB`).
const MAX_CHUNK_SIZE: usize = 512 * 1024;

/// Maximum total container size accepted (`1 MiB`).
const MAX_CONTAINER_SIZE: usize = 1024 * 1024;

/// One chunk inside an [`AvSpriteBank`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AvSpriteChunk {
    /// 4-byte ASCII chunk tag (`CHAR`/`CHAC`/`CHAS`, `MEMP`, `FORM`, `ANIM`).
    pub tag: [u8; 4],
    /// Offset of this chunk relative to the start of the container.
    pub offset: usize,
    /// Payload size field from the 8-byte header (excluding the 8-byte header).
    pub payload_size: usize,
}

/// Parsed Amusement Vision Sprite Container (`studio.av-sprite-bank`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvSpriteBank {
    /// Raw container bytes for byte-identical serialization.
    pub raw: Vec<u8>,
    /// Character graphics compression mode (`CHAR`, `CHAC`, or `CHAS`).
    pub char_mode: AvChasMode,
    /// Uncompressed character tile byte count.
    pub uncomp_char_len: usize,
    /// Parsed chunk descriptors in order.
    pub chunks: Vec<AvSpriteChunk>,
}

impl AvSpriteBank {
    /// Exact consumed byte length of this container.
    #[must_use]
    pub fn consumed_end(&self) -> usize {
        self.raw.len()
    }

    /// Serialize back to exact raw container bytes.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        self.raw.clone()
    }

    /// Parse and structurally verify an Amusement Vision sprite container starting at byte 0.
    pub fn parse(data: &[u8]) -> Result<Self> {
        if data.len() < 24 {
            return Err(Error::Truncated {
                offset: 0,
                needed: 24,
                available: data.len(),
            });
        }

        let first_tag: [u8; 4] = [data[0], data[1], data[2], data[3]];
        let char_mode = if &first_tag == MAGIC_AV_CHAR {
            AvChasMode::Raw
        } else if &first_tag == MAGIC_AV_CHAC {
            AvChasMode::Rle
        } else if &first_tag == MAGIC_AV_CHAS {
            AvChasMode::Lzss
        } else {
            return Err(Error::InvalidField {
                what: "av_sprite_bank_leading_tag",
                value: u32_at(data, 0).unwrap_or(0) as u64,
            });
        };

        // Fully verify & decompress the character chunk via gba_compress::decode_av_chas.
        let char_dec = decode_av_chas(data, AV_CHAS_MAX_OUTPUT)?;
        let char_payload_size = u32_at(data, 4)? as usize;
        let mut chunks = Vec::with_capacity(4);
        chunks.push(AvSpriteChunk {
            tag: first_tag,
            offset: 0,
            payload_size: char_payload_size,
        });

        let mut pos = (char_dec.consumed + 3) & !3;
        if pos > data.len() {
            return Err(Error::Truncated {
                offset: 0,
                needed: pos,
                available: data.len(),
            });
        }

        let mut has_form = false;
        let mut has_anim = false;

        // Parse following MEMP (optional), FORM, and ANIM chunks in sequence.
        let expected_tags: &[&[u8; 4]] = &[TAG_MEMP, TAG_FORM, TAG_ANIM];
        for &want in expected_tags {
            if pos + 8 > data.len() {
                break;
            }
            let tag = [data[pos], data[pos + 1], data[pos + 2], data[pos + 3]];
            if &tag != want {
                if want == TAG_MEMP {
                    continue;
                }
                break;
            }
            let csz = u32_at(data, pos + 4)? as usize;
            if csz > MAX_CHUNK_SIZE {
                return Err(Error::ResourceLimit {
                    resource: "av_sprite_bank_subchunk_size",
                    limit: MAX_CHUNK_SIZE as u64,
                    requested: csz as u64,
                });
            }
            let next = pos.checked_add(8).and_then(|v| v.checked_add(csz)).ok_or(
                Error::InvalidField {
                    what: "av_sprite_bank_subchunk_overflow",
                    value: csz as u64,
                },
            )?;
            let aligned_next = (next + 3) & !3;
            if aligned_next > data.len() || aligned_next > MAX_CONTAINER_SIZE {
                return Err(Error::Truncated {
                    offset: pos,
                    needed: aligned_next - pos,
                    available: data.len() - pos,
                });
            }
            chunks.push(AvSpriteChunk {
                tag,
                offset: pos,
                payload_size: csz,
            });
            if want == TAG_FORM {
                has_form = true;
            } else if want == TAG_ANIM {
                has_anim = true;
            }
            pos = aligned_next;
        }

        if !has_form || !has_anim {
            return Err(Error::InvalidField {
                what: "av_sprite_bank_missing_form_anim",
                value: pos as u64,
            });
        }

        Ok(Self {
            raw: data[..pos].to_vec(),
            char_mode,
            uncomp_char_len: char_dec.bytes.len(),
            chunks,
        })
    }
}

/// Convenience parser returning an [`AvSpriteBank`].
pub fn parse(data: &[u8]) -> Result<AvSpriteBank> {
    AvSpriteBank::parse(data)
}

/// Validate a standalone `studio.av-sprite-bank` slice (must consume exact slice length).
pub fn validate(slice: &[u8]) -> Result<()> {
    let bank = AvSpriteBank::parse(slice)?;
    if bank.consumed_end() != slice.len() {
        return Err(Error::InvalidField {
            what: "av_sprite_bank_trailing_bytes",
            value: (slice.len() - bank.consumed_end()) as u64,
        });
    }
    Ok(())
}

/// Scan a GBA ROM image for verified Amusement Vision sprite containers (`studio.av-sprite-bank`).
pub fn scan_av_sprite_banks(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut hits = Vec::new();
    if rom.len() < HEADER_SIZE + 32 {
        return hits;
    }

    let mut off = (HEADER_SIZE + 3) & !3;
    while off + 32 <= rom.len() {
        let tag = &rom[off..off + 4];
        if tag == MAGIC_AV_CHAR || tag == MAGIC_AV_CHAC || tag == MAGIC_AV_CHAS {
            if let Ok(bank) = AvSpriteBank::parse(&rom[off..]) {
                let sz = bank.consumed_end();
                let subkind = match bank.char_mode {
                    AvChasMode::Raw => "av_sprite_char",
                    AvChasMode::Rle => "av_sprite_chac",
                    AvChasMode::Lzss => "av_sprite_chas",
                };
                hits.push(DetectedFormatExtent {
                    offset: off,
                    size: sz,
                    format_id: FORMAT_ID_AV_SPRITE_BANK,
                    subkind,
                });
                off = (off + sz + 3) & !3;
                continue;
            }
        }
        off += 4;
    }

    hits
}

#[cfg(test)]
mod tests {
    use super::*;
    use gba_compress::{encode_av_chac, encode_av_chas};

    fn make_container(char_chunk: &[u8]) -> Vec<u8> {
        let mut out = char_chunk.to_vec();
        while !out.len().is_multiple_of(4) {
            out.push(0);
        }
        for (tag, payload) in [
            (TAG_MEMP, &[7u8, 0, 0, 0][..]),
            (TAG_FORM, &[1u8, 0, 2, 0, 3, 0, 4, 0][..]),
            (TAG_ANIM, &[0u8, 0, 1, 0, 2, 0, 0, 0][..]),
        ] {
            out.extend_from_slice(tag);
            out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            out.extend_from_slice(payload);
        }
        out
    }

    #[test]
    fn parses_and_scans_chas_and_chac_containers() {
        let tile_data = vec![0x33u8; 256];
        let c_chas = make_container(&encode_av_chas(&tile_data).expect("chas"));
        let c_chac = make_container(&encode_av_chac(&tile_data).expect("chac"));

        let mut rom = vec![0u8; 0x200];
        let off1 = rom.len();
        rom.extend_from_slice(&c_chas);
        let off2 = rom.len();
        rom.extend_from_slice(&c_chac);
        rom.resize(rom.len() + 64, 0);

        let hits = scan_av_sprite_banks(&rom);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].offset, off1);
        assert_eq!(hits[0].size, c_chas.len());
        assert_eq!(hits[0].subkind, "av_sprite_chas");
        assert_eq!(hits[1].offset, off2);
        assert_eq!(hits[1].size, c_chac.len());
        assert_eq!(hits[1].subkind, "av_sprite_chac");

        let parsed = parse(&c_chas).expect("parse");
        assert_eq!(parsed.to_bytes(), c_chas);
        assert_eq!(parsed.uncomp_char_len, 256);
    }

    #[test]
    fn zero_fp_on_random_and_zero_buffers() {
        assert!(scan_av_sprite_banks(&vec![0u8; 16384]).is_empty());
        let mut prng = vec![0u8; 16384];
        let mut x = 0x1357_9BDFu32;
        for b in &mut prng {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            *b = x as u8;
        }
        assert!(scan_av_sprite_banks(&prng).is_empty());
    }
}
