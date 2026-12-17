//! Will / AI / Banpresto (`comm-010`) 4-section sprite & animation pack parser and 0%-FP ROM
//! scanner (`studio.will-sprite-pack`).
//!
//! Verified across 10 retail GBA ROMs (*Legend of Dynamic: Goushouden* `AVDJ`, *Pukupuku Tennen
//! Kairanban 1/2/3* `APUJ`/`BPQJ`/`B3PJ`, *Magi Nation / Mesia* `BDLJ`, *Pluster World 1/2*
//! `APJJ`/`BPDJ`, *Mech Platoon* `AKGE`, *Gensou Maden Saiyuki* `AGKJ`, *Princess Blue* `A3HJ`):
//! - Each pack starts at a 4-byte-aligned offset with a 16-byte section directory:
//!   - `+0x00`: `sec0_off: u32 LE` — offset to animation/metadata offset table (`>= 0x18`, 4B-aligned)
//!   - `+0x04`: `sec1_off: u32 LE` — offset to frame payload bank (`> sec0_off`, 4B-aligned)
//!   - `+0x08`: `sec2_off: u32 LE` — offset to frame offset table (`> sec1_off`, 4B-aligned)
//!   - `+0x0C`: `total_size: u32 LE` — exact total byte size of the pack (`> sec2_off`, 4B-aligned)
//! - Invariants verified for every pack:
//!   - `u32_at(pack, sec0_off) == 0x10`, and all `u32` entries in `sec0_off..sec1_off` are
//!     4-byte-aligned offsets in `0x10..=sec0_off`.
//!   - `u32_at(pack, sec2_off) == sec1_off`, followed by strictly increasing 4-byte-aligned frame
//!     offsets in `sec1_off..sec2_off`.
//!   - Frame 0 (at `pack + sec1_off`) carries a 32-byte Will frame header whose compression method
//!     at `+0x14` (`u32 LE`, `0..=3`) matches the `compress.will-pack` `Header32` method byte at
//!     `+0x23`, and `decode_will_pack` successfully decompresses the embedded `compress.will-pack`
//!     stream within the frame's byte bounds!

#![forbid(unsafe_code)]

use formatkit_core::{u32_at, Error, Result};
use gba_compress::{decode_will_pack, WILL_PACK_MAX_OUTPUT};

use super::{DetectedFormatExtent, FORMAT_ID_WILL_SPRITE_PACK};
use crate::HEADER_SIZE;

/// Maximum pack size accepted (8 MiB).
pub const WILL_SPRITE_PACK_MAX_SIZE: usize = 8 * 1024 * 1024;
/// Fixed 32-byte per-frame header preceding the `compress.will-pack` `Header32` stream.
pub const WILL_FRAME_HEADER_LEN: usize = 32;

/// Parsed and decompression-verified `studio.will-sprite-pack`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WillSpritePack {
    /// Offset of section 0 (metadata/animation offset table) relative to pack start.
    pub sec0_off: usize,
    /// Offset of section 1 (frame payload bank) relative to pack start.
    pub sec1_off: usize,
    /// Offset of section 2 (frame offset table + trailing data) relative to pack start.
    pub sec2_off: usize,
    /// Total pack byte size (`consumed_len`).
    pub total_size: usize,
    /// Number of section 0 entries (`(sec1_off - sec0_off) / 4`).
    pub sec0_count: usize,
    /// Relative offsets of frames in section 1 discovered from section 2.
    pub frame_offsets: Vec<usize>,
    /// Will-Pack compression method (`0..=3`) verified on frame 0.
    pub frame0_method: u8,
}

/// Parse and decompression-verify a `studio.will-sprite-pack` starting at `slice[0]`.
pub fn parse_will_sprite_pack(slice: &[u8]) -> Result<WillSpritePack> {
    if slice.len() < 0x40 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 0x40,
            available: slice.len(),
        });
    }
    let sec0_off = u32_at(slice, 0)? as usize;
    let sec1_off = u32_at(slice, 4)? as usize;
    let sec2_off = u32_at(slice, 8)? as usize;
    let total_size = u32_at(slice, 12)? as usize;

    if sec0_off < 0x18
        || sec0_off >= sec1_off
        || sec1_off >= sec2_off
        || sec2_off >= total_size
        || total_size > WILL_SPRITE_PACK_MAX_SIZE
        || total_size > slice.len()
        || (sec0_off & 3) != 0
        || (sec1_off & 3) != 0
        || (sec2_off & 3) != 0
        || (total_size & 3) != 0
    {
        return Err(Error::InvalidField {
            what: "will-sprite-pack section offsets",
            value: total_size as u64,
        });
    }

    // Section 0: offset table into [0x10..=sec0_off], starting with 0x10.
    let sec0_count = (sec1_off - sec0_off) / 4;
    if sec0_count == 0 || sec0_count > 16384 {
        return Err(Error::InvalidField {
            what: "will-sprite-pack sec0_count",
            value: sec0_count as u64,
        });
    }
    if u32_at(slice, sec0_off)? != 0x10 {
        return Err(Error::InvalidField {
            what: "will-sprite-pack sec0[0]",
            value: u64::from(u32_at(slice, sec0_off)?),
        });
    }
    for i in 0..sec0_count {
        let v = u32_at(slice, sec0_off + i * 4)? as usize;
        if v < 0x10 || v > sec0_off || (v & 3) != 0 {
            return Err(Error::InvalidField {
                what: "will-sprite-pack sec0 entry",
                value: v as u64,
            });
        }
    }

    // Section 2: starts with strictly increasing 4B-aligned offsets into [sec1_off..sec2_off],
    // beginning at `sec1_off`.
    let first_frame = u32_at(slice, sec2_off)? as usize;
    if first_frame != sec1_off {
        return Err(Error::InvalidField {
            what: "will-sprite-pack sec2[0]",
            value: first_frame as u64,
        });
    }
    let max_sec2_u32s = (total_size - sec2_off) / 4;
    let mut frame_offsets = Vec::with_capacity(max_sec2_u32s.min(64));
    frame_offsets.push(first_frame);
    let mut prev = first_frame;
    for i in 1..max_sec2_u32s {
        let v = u32_at(slice, sec2_off + i * 4)? as usize;
        if v > prev && v < sec2_off && (v & 3) == 0 {
            frame_offsets.push(v);
            prev = v;
        } else {
            break;
        }
    }

    // Verify frame 0 header + real `compress.will-pack` decompression!
    let f0_start = frame_offsets[0];
    let f0_end = if frame_offsets.len() > 1 {
        frame_offsets[1]
    } else {
        sec2_off
    };
    if f0_end.saturating_sub(f0_start) < WILL_FRAME_HEADER_LEN + 4 {
        return Err(Error::Truncated {
            offset: f0_start,
            needed: WILL_FRAME_HEADER_LEN + 4,
            available: f0_end.saturating_sub(f0_start),
        });
    }
    let hdr_method = u32_at(slice, f0_start + 0x14)?;
    let wp_hdr32 = u32_at(slice, f0_start + WILL_FRAME_HEADER_LEN)?;
    let wp_orig = (wp_hdr32 & 0x00FF_FFFF) as usize;
    let wp_method = wp_hdr32 >> 24;
    if hdr_method > 3 || wp_method != hdr_method || wp_orig == 0 || wp_orig > WILL_PACK_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "will-sprite-pack frame0 will-pack header",
            value: u64::from(wp_hdr32),
        });
    }

    // Decompress frame 0 via `gba_compress::decode_will_pack` and verify it fits cleanly.
    let f0_payload = &slice[f0_start + WILL_FRAME_HEADER_LEN..f0_end];
    let dec0 = decode_will_pack(f0_payload, WILL_PACK_MAX_OUTPUT)?;
    if dec0.bytes.len() != wp_orig || dec0.consumed > f0_payload.len() {
        return Err(Error::InvalidField {
            what: "will-sprite-pack frame0 decode mismatch",
            value: dec0.bytes.len() as u64,
        });
    }

    // Also verify up to 3 additional frames when present to eliminate any accidental match.
    for k in 1..frame_offsets.len().min(4) {
        let fs = frame_offsets[k];
        let fe = if k + 1 < frame_offsets.len() {
            frame_offsets[k + 1]
        } else {
            sec2_off
        };
        if fe.saturating_sub(fs) < WILL_FRAME_HEADER_LEN + 4 {
            return Err(Error::Truncated {
                offset: fs,
                needed: WILL_FRAME_HEADER_LEN + 4,
                available: fe.saturating_sub(fs),
            });
        }
        let m = u32_at(slice, fs + 0x14)?;
        let h = u32_at(slice, fs + WILL_FRAME_HEADER_LEN)?;
        if m > 3 || (h >> 24) != m || (h & 0x00FF_FFFF) == 0 {
            return Err(Error::InvalidField {
                what: "will-sprite-pack frame header",
                value: u64::from(h),
            });
        }
        let dec = decode_will_pack(&slice[fs + WILL_FRAME_HEADER_LEN..fe], WILL_PACK_MAX_OUTPUT)?;
        if dec.bytes.len() != (h & 0x00FF_FFFF) as usize {
            return Err(Error::InvalidField {
                what: "will-sprite-pack frame decode mismatch",
                value: dec.bytes.len() as u64,
            });
        }
    }

    Ok(WillSpritePack {
        sec0_off,
        sec1_off,
        sec2_off,
        total_size,
        sec0_count,
        frame_offsets,
        frame0_method: wp_method as u8,
    })
}

/// Scan a GBA ROM image for verified `studio.will-sprite-pack` containers.
#[must_use]
pub fn scan_will_sprite_pack(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    if rom.len() < HEADER_SIZE + 0x40 {
        return Vec::new();
    }
    let mut hits = Vec::new();
    let mut off = HEADER_SIZE;
    while off + 0x40 <= rom.len() {
        let o0 = u32::from_le_bytes([rom[off], rom[off + 1], rom[off + 2], rom[off + 3]]) as usize;
        let o1 =
            u32::from_le_bytes([rom[off + 4], rom[off + 5], rom[off + 6], rom[off + 7]]) as usize;
        let o2 =
            u32::from_le_bytes([rom[off + 8], rom[off + 9], rom[off + 10], rom[off + 11]]) as usize;
        let o3 = u32::from_le_bytes([rom[off + 12], rom[off + 13], rom[off + 14], rom[off + 15]])
            as usize;

        if o0 >= 0x18
            && o0 < o1
            && o1 < o2
            && o2 < o3
            && o3 <= WILL_SPRITE_PACK_MAX_SIZE
            && (o0 & 3) == 0
            && (o1 & 3) == 0
            && (o2 & 3) == 0
            && (o3 & 3) == 0
            && off.saturating_add(o3) <= rom.len()
        {
            if let Ok(pack) = parse_will_sprite_pack(&rom[off..off + o3]) {
                hits.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_WILL_SPRITE_PACK,
                    subkind: "sprite_pack_4sec",
                    offset: off,
                    size: pack.total_size,
                });
                off += pack.total_size;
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
    use gba_compress::encode_will_pack;

    #[test]
    fn synthetic_pack_parses_and_scans() {
        let raw0 = b"WILL_SPRITE_FRAME_0_DATA_WILL_SPRITE_FRAME_0_DATA!";
        let wp0 = encode_will_pack(raw0).expect("encode will-pack");
        let m0 = u32::from(wp0[3]);
        let raw1 = b"WILL_SPRITE_FRAME_1_DATA_REPEAT_REPEAT_REPEAT!";
        let wp1 = encode_will_pack(raw1).expect("encode will-pack");
        let m1 = u32::from(wp1[3]);

        let mut pack = Vec::new();
        // Reserve 16-byte header
        pack.extend_from_slice(&[0u8; 16]);
        // Metadata body at +0x10..+0x20
        pack.extend_from_slice(&[0xCCu8; 16]);
        let sec0_off = pack.len(); // 0x20
        pack.extend_from_slice(&0x10u32.to_le_bytes());
        let sec1_off = pack.len(); // 0x24
        // Frame 0: 32B header + wp0 + pad to 4B
        let mut f0_hdr = [0u8; 32];
        f0_hdr[0x14..0x18].copy_from_slice(&m0.to_le_bytes());
        pack.extend_from_slice(&f0_hdr);
        pack.extend_from_slice(&wp0);
        while (pack.len() & 3) != 0 {
            pack.push(0);
        }
        let f1_off = pack.len();
        let mut f1_hdr = [0u8; 32];
        f1_hdr[0x14..0x18].copy_from_slice(&m1.to_le_bytes());
        pack.extend_from_slice(&f1_hdr);
        pack.extend_from_slice(&wp1);
        while (pack.len() & 3) != 0 {
            pack.push(0);
        }
        let sec2_off = pack.len();
        pack.extend_from_slice(&(sec1_off as u32).to_le_bytes());
        pack.extend_from_slice(&(f1_off as u32).to_le_bytes());
        let total_size = pack.len();
        pack[0..4].copy_from_slice(&(sec0_off as u32).to_le_bytes());
        pack[4..8].copy_from_slice(&(sec1_off as u32).to_le_bytes());
        pack[8..12].copy_from_slice(&(sec2_off as u32).to_le_bytes());
        pack[12..16].copy_from_slice(&(total_size as u32).to_le_bytes());

        let parsed = parse_will_sprite_pack(&pack).expect("parse pack");
        assert_eq!(parsed.frame_offsets.len(), 2);
        assert_eq!(parsed.frame0_method, m0 as u8);
        assert_eq!(parsed.total_size, total_size);

        let mut rom = vec![0u8; 0x200];
        let base = rom.len();
        rom.extend_from_slice(&pack);
        rom.extend_from_slice(&[0u8; 64]);
        let hits = scan_will_sprite_pack(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, base);
        assert_eq!(hits[0].size, total_size);
    }
}
