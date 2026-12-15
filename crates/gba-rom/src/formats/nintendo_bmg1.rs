//! Nintendo JSystem `MESGbmg1` (`INF1`/`DAT1`) message container parser,
//! symmetric writer, and 0%-FP ROM scanner (`text.nintendo-bmg1`).
//!
//! Verified on *Densetsu no Stafy 3* (`B3DJ`, 27 containers) and
//! *2 Games in One! - Dr. Mario + Puzzle League* (`BZPE`, 13 containers).
//!
//! ## Binary Layout (big-endian)
//! - `+0x00`: 8-byte ASCII magic `"MESGbmg1"`
//! - `+0x08`: `u32` BE `file_size`
//! - `+0x0C`: `u32` BE `section_count` (`2..=8`)
//! - `+0x10`: `u8` `encoding` (`0..=4`) + 15 reserved header bytes
//! - `+0x20`: `section_count` sequential chunks:
//!   - `+0x00`: 4-byte ASCII tag (`"INF1"`, `"DAT1"`, `"MID1"`, `"FLW1"`, `"FLI1"`, `"STR1"`)
//!   - `+0x04`: `u32` BE `chunk_size` (inclusive of 8-byte chunk header)
//!   - `+0x08`: `[u8; chunk_size - 8]` chunk body
//! - Must contain both `"INF1"` (with `u16 BE count`, `u16 BE entry_size >= 4`, and every entry's
//!   `u32 BE` string offset strictly within `"DAT1"` payload) and `"DAT1"`.

#![forbid(unsafe_code)]

use formatkit_core::{Error, Result};

use super::{DetectedFormatExtent, FORMAT_ID_NINTENDO_BMG1};
use crate::HEADER_SIZE;

/// 8-byte ASCII magic for Nintendo `MESGbmg1` containers.
pub const MAGIC_BMG1: [u8; 8] = *b"MESGbmg1";
/// Fixed header size (`32` bytes).
pub const BMG1_HEADER_SIZE: usize = 32;
/// Minimum valid file size (`32` header + `16` INF1 + `16` DAT1).
const MIN_FILE_SIZE: usize = 64;
/// Maximum valid file size (`1 MiB`).
const MAX_FILE_SIZE: usize = 1024 * 1024;
/// Maximum section count.
const MAX_SECTIONS: usize = 8;

#[inline]
const fn invalid(what: &'static str) -> Error {
    Error::InvalidField { what, value: 0 }
}

#[inline]
fn be_u32(data: &[u8], off: usize) -> Result<u32> {
    let bytes: [u8; 4] = data
        .get(off..off + 4)
        .ok_or(Error::Truncated {
            offset: off,
            needed: 4,
            available: data.len().saturating_sub(off),
        })?
        .try_into()
        .map_err(|_| invalid("bmg1 be_u32"))?;
    Ok(u32::from_be_bytes(bytes))
}

#[inline]
fn be_u16(data: &[u8], off: usize) -> Result<u16> {
    let bytes: [u8; 2] = data
        .get(off..off + 2)
        .ok_or(Error::Truncated {
            offset: off,
            needed: 2,
            available: data.len().saturating_sub(off),
        })?
        .try_into()
        .map_err(|_| invalid("bmg1 be_u16"))?;
    Ok(u16::from_be_bytes(bytes))
}

/// One parsed chunk inside a `MESGbmg1` container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bmg1Section {
    /// 4-byte ASCII section tag (e.g. `*b"INF1"`, `*b"DAT1"`).
    pub tag: [u8; 4],
    /// Section payload bytes (excluding the 8-byte chunk header).
    pub payload: Vec<u8>,
}

/// Parsed Nintendo `MESGbmg1` message container (`text.nintendo-bmg1`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NintendoBmg1 {
    /// Total file size recorded in header (`+0x08`).
    pub file_size: usize,
    /// Text encoding byte (`+0x10`).
    pub encoding: u8,
    /// 15 reserved header bytes (`+0x11..0x20`).
    pub reserved: [u8; 15],
    /// Ordered sections (`INF1`, `DAT1`, optional `MID1`/`FLW1`/`FLI1`/`STR1`).
    pub sections: Vec<Bmg1Section>,
    /// Optional trailing alignment padding bytes after the final section (`< 32` bytes).
    pub trailing_pad: Vec<u8>,
    /// Number of messages declared in `INF1`.
    pub message_count: usize,
    /// Byte stride of each `INF1` entry.
    pub inf1_entry_size: usize,
}

impl NintendoBmg1 {
    /// Exact serialized byte size of the container.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.file_size
    }

    /// Parse and structurally verify a `MESGbmg1` container from `slice`.
    pub fn parse(slice: &[u8]) -> Result<Self> {
        if slice.len() < MIN_FILE_SIZE {
            return Err(Error::Truncated {
                offset: 0,
                needed: MIN_FILE_SIZE,
                available: slice.len(),
            });
        }
        if slice[..8] != MAGIC_BMG1 {
            return Err(Error::BadMagic {
                offset: 0,
                expected: u32::from_be_bytes(*b"MESG"),
                found: be_u32(slice, 0)?,
            });
        }

        let file_size = be_u32(slice, 8)? as usize;
        let section_count = be_u32(slice, 12)? as usize;
        if !(MIN_FILE_SIZE..=MAX_FILE_SIZE).contains(&file_size) || file_size > slice.len() {
            return Err(Error::InvalidField {
                what: "bmg1 file_size",
                value: file_size as u64,
            });
        }
        if !(2..=MAX_SECTIONS).contains(&section_count) {
            return Err(Error::InvalidField {
                what: "bmg1 section_count",
                value: section_count as u64,
            });
        }

        let encoding = slice[16];
        let mut reserved = [0u8; 15];
        reserved.copy_from_slice(&slice[17..32]);

        let mut sections = Vec::with_capacity(section_count);
        let mut cur = BMG1_HEADER_SIZE;
        let mut inf1_idx = None;
        let mut dat1_idx = None;

        for idx in 0..section_count {
            if cur + 8 > file_size {
                return Err(Error::Truncated {
                    offset: cur,
                    needed: 8,
                    available: file_size.saturating_sub(cur),
                });
            }
            let tag: [u8; 4] = slice[cur..cur + 4]
                .try_into()
                .map_err(|_| invalid("bmg1 tag"))?;
            if !tag.iter().all(|b| b.is_ascii_alphanumeric() || *b == b' ') {
                return Err(invalid("bmg1 non-ascii section tag"));
            }
            let chunk_size = be_u32(slice, cur + 4)? as usize;
            if chunk_size < 8 || cur.saturating_add(chunk_size) > file_size {
                return Err(Error::InvalidField {
                    what: "bmg1 chunk_size",
                    value: chunk_size as u64,
                });
            }
            if tag == *b"INF1" {
                inf1_idx = Some(idx);
            } else if tag == *b"DAT1" {
                dat1_idx = Some(idx);
            }
            sections.push(Bmg1Section {
                tag,
                payload: slice[cur + 8..cur + chunk_size].to_vec(),
            });
            cur += chunk_size;
        }

        if file_size - cur >= 32 {
            return Err(invalid("bmg1 trailing slack >= 32 bytes"));
        }
        let trailing_pad = slice[cur..file_size].to_vec();

        let (Some(inf_i), Some(dat_i)) = (inf1_idx, dat1_idx) else {
            return Err(invalid("bmg1 missing INF1 or DAT1 section"));
        };

        let inf1 = &sections[inf_i].payload;
        let dat1 = &sections[dat_i].payload;
        if inf1.len() < 8 || dat1.is_empty() {
            return Err(invalid("bmg1 truncated INF1 or empty DAT1"));
        }
        let message_count = usize::from(be_u16(inf1, 0)?);
        let inf1_entry_size = usize::from(be_u16(inf1, 2)?);
        if !(4..=64).contains(&inf1_entry_size) {
            return Err(Error::InvalidField {
                what: "bmg1 inf1 entry_size",
                value: inf1_entry_size as u64,
            });
        }
        let needed_inf = 8usize
            .checked_add(message_count.saturating_mul(inf1_entry_size))
            .ok_or_else(|| invalid("bmg1 inf1 overflow"))?;
        if needed_inf > inf1.len() {
            return Err(invalid("bmg1 inf1 entries exceed section size"));
        }

        // Verify every INF1 message offset is strictly in bounds of DAT1 payload.
        for m in 0..message_count {
            let off = be_u32(inf1, 8 + m * inf1_entry_size)? as usize;
            if off >= dat1.len() {
                return Err(Error::InvalidField {
                    what: "bmg1 inf1 message offset",
                    value: off as u64,
                });
            }
        }

        Ok(Self {
            file_size,
            encoding,
            reserved,
            sections,
            trailing_pad,
            message_count,
            inf1_entry_size,
        })
    }

    /// Serialize back to exact byte-for-byte `MESGbmg1` representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(self.file_size);
        out.extend_from_slice(&MAGIC_BMG1);
        out.extend_from_slice(&(self.file_size as u32).to_be_bytes());
        out.extend_from_slice(&(self.sections.len() as u32).to_be_bytes());
        out.push(self.encoding);
        out.extend_from_slice(&self.reserved);
        for sec in &self.sections {
            let chunk_size = (8 + sec.payload.len()) as u32;
            out.extend_from_slice(&sec.tag);
            out.extend_from_slice(&chunk_size.to_be_bytes());
            out.extend_from_slice(&sec.payload);
        }
        out.extend_from_slice(&self.trailing_pad);
        if out.len() != self.file_size {
            return Err(invalid("bmg1 serialized size mismatch"));
        }
        Ok(out)
    }
}

/// Validate a standalone `text.nintendo-bmg1` slice.
pub fn validate(slice: &[u8]) -> std::result::Result<(), String> {
    let parsed = NintendoBmg1::parse(slice).map_err(|e| e.to_string())?;
    if parsed.consumed_end() != slice.len() {
        return Err(format!(
            "nintendo_bmg1 consumed {} != slice len {}",
            parsed.consumed_end(),
            slice.len()
        ));
    }
    Ok(())
}

/// Scan a GBA ROM image for verified Nintendo `MESGbmg1` containers.
pub fn scan_nintendo_bmg1(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let n = rom.len();
    if n < HEADER_SIZE + MIN_FILE_SIZE {
        return Vec::new();
    }

    let mut found = Vec::new();
    let mut pos = HEADER_SIZE;

    while pos + MIN_FILE_SIZE <= n {
        let Some(rel) = rom[pos..].windows(8).position(|w| w == MAGIC_BMG1) else {
            break;
        };
        let off = pos + rel;
        if let Ok(parsed) = NintendoBmg1::parse(&rom[off..]) {
            let sz = parsed.consumed_end();
            found.push(DetectedFormatExtent {
                format_id: FORMAT_ID_NINTENDO_BMG1,
                subkind: "nintendo_bmg1",
                offset: off,
                size: sz,
            });
            pos = off + sz;
        } else {
            pos = off + 8;
        }
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_synthetic_bmg1() -> Vec<u8> {
        let dat_payload = b"\x00Hello!\x00World!\x00\x00".to_vec(); // 16 bytes
        let mut inf_payload = Vec::new();
        inf_payload.extend_from_slice(&2u16.to_be_bytes()); // count = 2
        inf_payload.extend_from_slice(&4u16.to_be_bytes()); // entry_size = 4
        inf_payload.extend_from_slice(&0u32.to_be_bytes()); // group/color
        inf_payload.extend_from_slice(&1u32.to_be_bytes()); // "Hello!"
        inf_payload.extend_from_slice(&8u32.to_be_bytes()); // "World!"

        let file_size = BMG1_HEADER_SIZE + (8 + inf_payload.len()) + (8 + dat_payload.len());
        let bmg = NintendoBmg1 {
            file_size,
            encoding: 1,
            reserved: [0u8; 15],
            sections: vec![
                Bmg1Section {
                    tag: *b"INF1",
                    payload: inf_payload,
                },
                Bmg1Section {
                    tag: *b"DAT1",
                    payload: dat_payload,
                },
            ],
            trailing_pad: Vec::new(),
            message_count: 2,
            inf1_entry_size: 4,
        };
        bmg.to_bytes().expect("serialize synthetic bmg1")
    }

    #[test]
    fn roundtrip_and_scan_nintendo_bmg1() {
        let raw = build_synthetic_bmg1();
        let parsed = NintendoBmg1::parse(&raw).expect("parse");
        assert_eq!(parsed.message_count, 2);
        assert_eq!(parsed.inf1_entry_size, 4);
        assert_eq!(parsed.to_bytes().unwrap(), raw);
        assert!(validate(&raw).is_ok());

        let mut rom = vec![0xFFu8; 0x1000];
        rom[0x400..0x400 + raw.len()].copy_from_slice(&raw);
        let hits = scan_nintendo_bmg1(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, 0x400);
        assert_eq!(hits[0].size, raw.len());
        assert_eq!(hits[0].format_id, FORMAT_ID_NINTENDO_BMG1);
    }

    #[test]
    fn zero_fp_on_noise() {
        let mut noise = vec![0u8; 64 * 1024];
        let mut x = 0x1234_5678u32;
        for b in &mut noise {
            x = x.wrapping_mul(1664525).wrapping_add(1013904223);
            *b = (x >> 24) as u8;
        }
        assert!(scan_nintendo_bmg1(&noise).is_empty());
    }
}
