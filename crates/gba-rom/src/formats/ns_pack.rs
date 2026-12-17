//! Epoch / Sunsoft `ns\xFF\xFF` named compressed asset pack parser, symmetric writer, and 0%-FP
//! ROM scanner (`studio.ns-pack`).
//!
//! Verified from Thumb disassembly in *Shanghai Advance* (`ASVJ`, `0x08006DBC..0x08006F2C`) and
//! *Kidou Tenshi Angelic Layer: Misaki to Yume no Tenshi-tachi* (`AALJ`):
//! - Each record begins with a fixed 32-byte header:
//!   - `+0x00..+0x04`: magic `b"ns\xFF\xFF"` (`0x6E, 0x73, 0xFF, 0xFF`)
//!   - `+0x04..+0x06`: `header_len: u16 LE` (`0x0020`)
//!   - `+0x06..+0x08`: `flags: u16 LE` (`0x0002` = `compress.ns-lz`)
//!   - `+0x08..+0x0C`: `comp_size: u32 LE` (compressed payload byte length)
//!   - `+0x0C..+0x10`: `uncomp_size: u32 LE` (expected decompressed byte length)
//!   - `+0x10..+0x20`: `name: [u8; 16]` (NUL-terminated ASCII filename, `0xFF`/`0x00`-padded)
//! - Immediately followed by `comp_size` bytes of `compress.ns-lz` bitstream.

#![forbid(unsafe_code)]

use formatkit_core::{u16_at, u32_at, Error, Result};
use gba_compress::{decode_ns_lz_with_stats, NS_LZ_MAX_OUTPUT};

use super::{DetectedFormatExtent, FORMAT_ID_NS_PACK};
use crate::HEADER_SIZE;

/// Four-byte `ns\xFF\xFF` record header magic.
pub const MAGIC_NS_PACK: [u8; 4] = [b'n', b's', 0xFF, 0xFF];
/// Fixed 32-byte header size.
pub const NS_PACK_HEADER_LEN: usize = 32;
/// Compression flag indicating `compress.ns-lz` payload.
pub const NS_PACK_FLAG_LZ: u16 = 0x0002;
/// Maximum compressed payload length accepted (4 MiB).
pub const NS_PACK_MAX_COMP: usize = 4 * 1024 * 1024;
/// Minimum verified records in a ROM to admit `studio.ns-pack` (0% FP guarantee).
const MIN_ROM_RECORDS: usize = 2;

/// Parsed `studio.ns-pack` named compressed asset record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NsPack {
    /// Compression/mode flags (`0x0002` = `compress.ns-lz`).
    pub flags: u16,
    /// Raw 16-byte filename field (NUL-terminated, `0xFF`/`0x00`-padded).
    pub raw_name: [u8; 16],
    /// Decoded ASCII filename (up to first NUL byte).
    pub name: String,
    /// Raw compressed payload bytes (`comp_size`).
    pub compressed: Vec<u8>,
    /// Verified decompressed payload bytes (`uncomp_size`).
    pub decoded: Vec<u8>,
    /// Total consumed byte length (`32 + compressed.len()`).
    pub consumed_len: usize,
}

impl NsPack {
    /// Serialize this record back into its exact original byte representation.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(NS_PACK_HEADER_LEN + self.compressed.len());
        out.extend_from_slice(&MAGIC_NS_PACK);
        out.extend_from_slice(&(NS_PACK_HEADER_LEN as u16).to_le_bytes());
        out.extend_from_slice(&self.flags.to_le_bytes());
        out.extend_from_slice(&(self.compressed.len() as u32).to_le_bytes());
        out.extend_from_slice(&(self.decoded.len() as u32).to_le_bytes());
        out.extend_from_slice(&self.raw_name);
        out.extend_from_slice(&self.compressed);
        out
    }
}

fn parse_ns_name(raw: &[u8; 16]) -> Result<String> {
    let nul_pos = raw.iter().position(|&b| b == 0).ok_or(Error::InvalidField {
        what: "ns-pack filename missing NUL",
        value: 0,
    })?;
    if nul_pos == 0 {
        return Err(Error::InvalidField {
            what: "ns-pack empty filename",
            value: 0,
        });
    }
    let name_bytes = &raw[..nul_pos];
    if !name_bytes.iter().all(|&b| (0x20..=0x7E).contains(&b)) {
        return Err(Error::InvalidField {
            what: "ns-pack non-ASCII filename",
            value: u64::from(name_bytes[0]),
        });
    }
    let name = std::str::from_utf8(name_bytes)
        .map_err(|_| Error::InvalidField {
            what: "ns-pack filename UTF-8",
            value: 0,
        })?
        .to_string();
    Ok(name)
}

/// Parse and decompression-verify a `studio.ns-pack` record starting at `slice[0]`.
pub fn parse_ns_pack(slice: &[u8]) -> Result<NsPack> {
    if slice.len() < NS_PACK_HEADER_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: NS_PACK_HEADER_LEN,
            available: slice.len(),
        });
    }
    if slice[0..4] != MAGIC_NS_PACK {
        return Err(Error::BadMagic {
            offset: 0,
            expected: u32::from_le_bytes(MAGIC_NS_PACK),
            found: u32_at(slice, 0)?,
        });
    }
    let header_len = usize::from(u16_at(slice, 4)?);
    if header_len != NS_PACK_HEADER_LEN {
        return Err(Error::InvalidField {
            what: "ns-pack header_len",
            value: header_len as u64,
        });
    }
    let flags = u16_at(slice, 6)?;
    if flags != NS_PACK_FLAG_LZ {
        return Err(Error::InvalidField {
            what: "ns-pack flags",
            value: u64::from(flags),
        });
    }
    let comp_size = u32_at(slice, 8)? as usize;
    let uncomp_size = u32_at(slice, 12)? as usize;
    if comp_size == 0 || comp_size > NS_PACK_MAX_COMP {
        return Err(Error::InvalidField {
            what: "ns-pack comp_size",
            value: comp_size as u64,
        });
    }
    if uncomp_size == 0 || uncomp_size > NS_LZ_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "ns-pack uncomp_size",
            value: uncomp_size as u64,
        });
    }
    let total = NS_PACK_HEADER_LEN
        .checked_add(comp_size)
        .filter(|&end| end <= slice.len())
        .ok_or(Error::Truncated {
            offset: NS_PACK_HEADER_LEN,
            needed: comp_size,
            available: slice.len().saturating_sub(NS_PACK_HEADER_LEN),
        })?;

    let mut raw_name = [0u8; 16];
    raw_name.copy_from_slice(&slice[16..32]);
    let name = parse_ns_name(&raw_name)?;

    let payload = &slice[NS_PACK_HEADER_LEN..total];
    let (dec, _stats) = decode_ns_lz_with_stats(payload, uncomp_size, Some(uncomp_size))?;
    if dec.consumed != comp_size || dec.bytes.len() != uncomp_size {
        return Err(Error::InvalidField {
            what: "ns-pack byte-exact consumed length",
            value: dec.consumed as u64,
        });
    }

    Ok(NsPack {
        flags,
        raw_name,
        name,
        compressed: payload.to_vec(),
        decoded: dec.bytes,
        consumed_len: total,
    })
}

/// Scan a GBA ROM image for verified `studio.ns-pack` records.
#[must_use]
pub fn scan_ns_pack(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    if rom.len() < HEADER_SIZE + NS_PACK_HEADER_LEN + 1 {
        return Vec::new();
    }
    let mut hits = Vec::new();
    let mut pos = HEADER_SIZE;
    while pos + NS_PACK_HEADER_LEN < rom.len() {
        let Some(rel) = rom[pos..].windows(4).position(|w| w == MAGIC_NS_PACK) else {
            break;
        };
        let off = pos + rel;
        if let Ok(pack) = parse_ns_pack(&rom[off..]) {
            hits.push(DetectedFormatExtent {
                format_id: FORMAT_ID_NS_PACK,
                subkind: "ns_lz_record",
                offset: off,
                size: pack.consumed_len,
            });
            pos = off + pack.consumed_len;
        } else {
            pos = off + 1;
        }
    }
    if hits.len() < MIN_ROM_RECORDS {
        return Vec::new();
    }
    hits
}

#[cfg(test)]
mod tests {
    use super::*;
    use gba_compress::encode_ns_lz;

    fn make_record(name: &str, raw: &[u8]) -> Vec<u8> {
        let comp = encode_ns_lz(raw).expect("encode");
        let mut raw_name = [0xFFu8; 16];
        let nb = name.as_bytes();
        raw_name[..nb.len()].copy_from_slice(nb);
        raw_name[nb.len()] = 0;
        let pack = NsPack {
            flags: NS_PACK_FLAG_LZ,
            raw_name,
            name: name.to_string(),
            compressed: comp,
            decoded: raw.to_vec(),
            consumed_len: 0,
        };
        pack.to_bytes()
    }

    #[test]
    fn roundtrip_and_scan() {
        let r0 = make_record("cursor.imb", &[0x11, 0x22, 0x33, 0x44, 0x11, 0x22, 0x33, 0x44]);
        let r1 = make_record("angel.acg", b"HELLO_ANGELIC_LAYER_HELLO_ANGELIC_LAYER!");
        let mut rom = vec![0u8; 0x200];
        let off0 = rom.len();
        rom.extend_from_slice(&r0);
        let off1 = rom.len();
        rom.extend_from_slice(&r1);
        rom.extend_from_slice(&[0u8; 64]);

        let parsed0 = parse_ns_pack(&rom[off0..]).expect("parse r0");
        assert_eq!(parsed0.name, "cursor.imb");
        assert_eq!(parsed0.to_bytes(), r0);

        let hits = scan_ns_pack(&rom);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].offset, off0);
        assert_eq!(hits[0].size, r0.len());
        assert_eq!(hits[1].offset, off1);
        assert_eq!(hits[1].size, r1.len());
    }
}
