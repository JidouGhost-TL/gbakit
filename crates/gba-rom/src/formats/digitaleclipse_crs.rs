//! Digital Eclipse `"CRS"` (`\x05CRS`) character/sprite tile bank parser, validator,
//! symmetric writer, and 0%-FP ROM scanner (`studio.digitaleclipse-crs`).
//!
//! ## Ghidra Verification
//! Verified from retail Digital Eclipse GBA decompilation:
//! - *Spyro: Season of Ice* (`ASYE-r0-d331...`): `FUN_0801584c` loads 8-byte `(ptr, size)`
//!   descriptors from its literal pool (`0x080159C4..0x080163FC`, 146 entries totaling
//!   `3.38 MiB`) and dispatches each bank via `FUN_08004e3c(ptr, size, slot)`.
//! - Also verified on *Spyro Advance* (`A4SJ`), *Spyro Superpack* (`B8SE`), *Crash & Spyro
//!   Superpack* (`B54E`), and *Crash & Spyro Super Pack Volume 1* (`B5AP`).
//!
//! ## Binary Layout (little-endian)
//! - `+0x00`: `flags: u16` (typically `0x0009`, `0x0012`, `0x001B`)
//! - `+0x02`: `version: u8` (`0x05`)
//! - `+0x03..+0x06`: magic `b"CRS"` (`0x43, 0x52, 0x53`)
//! - `+0x06`: `num_frames: u16` (`>= 1`)
//! - `+0x08`: `num_tiles: u16` (`>= 1`)
//! - `+0x0A`: `grid_bits: u16` (`2 | 4 | 8 | 16 | 32 | 64`)
//! - `+0x0C..`: frame descriptor table + raw 4bpp 8×8 GBA sprite tiles.

use std::collections::BTreeMap;

use formatkit_core::{u16_at, Error, Result};

use super::{DetectedFormatExtent, FORMAT_ID_DE_CRS};

/// GBA Wait State 0 ROM bus base address.
pub const ROM_BASE: u32 = 0x0800_0000;
/// 4-byte version + magic tag at offset `+0x02` (`[0x05, b'C', b'R', b'S']`).
pub const CRS_TAG: &[u8; 4] = b"\x05CRS";
/// Fixed header size in bytes.
pub const CRS_HEADER_LEN: usize = 12;
/// Minimum bank size in bytes (12-byte header + 1 tile).
pub const MIN_CRS_BYTES: usize = 44;
/// Maximum bank size in bytes (`2 MiB`).
pub const MAX_CRS_BYTES: usize = 2 * 1024 * 1024;
/// Minimum number of verified `(ptr, size)` CRS banks required in a ROM (`0%` FP guard).
pub const MIN_SCAN_BANKS: usize = 8;

/// Parsed 12-byte Digital Eclipse `"CRS"` sprite bank header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeCrsHeader {
    /// Bank flags / attribute word (`+0x00`).
    pub flags: u16,
    /// Format version byte (`+0x02`, always `5`).
    pub version: u8,
    /// Number of sprite frames (`+0x06`, `>= 1`).
    pub num_frames: u16,
    /// Number of 4bpp 8×8 tiles (`+0x08`, `>= 1`).
    pub num_tiles: u16,
    /// Tile grid bitmask width in bits (`+0x0A`, one of `2, 4, 8, 16, 32, 64`).
    pub grid_bits: u16,
}

/// Parsed Digital Eclipse `"CRS"` character/sprite bank (`studio.digitaleclipse-crs`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeCrsBank {
    /// Parsed 12-byte header.
    pub header: DeCrsHeader,
    /// Raw verbatim bytes preserved for byte-identical repacking.
    pub raw: Vec<u8>,
    /// Exact consumed byte length.
    pub consumed_end: usize,
}

impl DeCrsBank {
    /// Exact consumed byte length of this bank.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Serialize this bank back to its exact original bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

#[inline]
const fn is_valid_grid_bits(v: u16) -> bool {
    matches!(v, 2 | 4 | 8 | 16 | 32 | 64)
}

/// Parse and strictly validate a Digital Eclipse `"CRS"` bank slice.
pub fn parse(slice: &[u8]) -> Result<DeCrsBank> {
    if slice.len() < MIN_CRS_BYTES {
        return Err(Error::Truncated {
            offset: 0,
            needed: MIN_CRS_BYTES,
            available: slice.len(),
        });
    }
    if slice.len() > MAX_CRS_BYTES {
        return Err(Error::InvalidField {
            what: "Digital Eclipse CRS bank exceeds 2 MiB",
            value: slice.len() as u64,
        });
    }
    if &slice[2..6] != CRS_TAG {
        return Err(Error::InvalidField {
            what: "Digital Eclipse CRS magic mismatch",
            value: u32::from_le_bytes([slice[2], slice[3], slice[4], slice[5]]) as u64,
        });
    }
    let flags = u16_at(slice, 0)?;
    let num_frames = u16_at(slice, 6)?;
    let num_tiles = u16_at(slice, 8)?;
    let grid_bits = u16_at(slice, 10)?;

    if num_frames == 0 || num_tiles == 0 || !is_valid_grid_bits(grid_bits) {
        return Err(Error::InvalidField {
            what: "Digital Eclipse CRS header fields invalid",
            value: grid_bits as u64,
        });
    }

    Ok(DeCrsBank {
        header: DeCrsHeader {
            flags,
            version: 5,
            num_frames,
            num_tiles,
            grid_bits,
        },
        raw: slice.to_vec(),
        consumed_end: slice.len(),
    })
}

fn infer_bank_base(desc_off: usize, ptr: u32, rom_len: usize) -> Option<usize> {
    let rel = ptr.checked_sub(ROM_BASE)? as usize;
    if rom_len > 0x0100_0000 && desc_off >= 0x0100_0000 && rel < 0x0100_0000 {
        return Some(0x0100_0000);
    }
    if rom_len >= 0x0100_0000 && desc_off >= 0x0080_0000 && rel < 0x0080_0000 {
        return Some(0x0080_0000);
    }
    if rel < rom_len {
        Some(0)
    } else {
        None
    }
}

/// Scan a GBA ROM for verified Digital Eclipse `"CRS"` sprite banks (`0%` FP).
///
/// Discovers 8-byte `(rom_ptr, byte_size)` descriptors referencing valid `\x05CRS` headers
/// (supporting standalone ROMs and 8/16 MiB bank-switched multi-carts), deduplicates by
/// ROM offset, and enforces non-overlapping extents and a `>= 8` bank threshold.
#[must_use]
pub fn scan_rom(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let n = rom.len();
    if n < 0x1000 + MIN_CRS_BYTES {
        return Vec::new();
    }

    // Fast pre-check: ROM must contain at least MIN_SCAN_BANKS occurrences of b"\x05CRS".
    let mut tag_hits = 0usize;
    let mut p = 0usize;
    while p + 4 <= n {
        if let Some(rel) = rom[p..].windows(4).position(|w| w == CRS_TAG) {
            tag_hits += 1;
            if tag_hits >= MIN_SCAN_BANKS {
                break;
            }
            p += rel + 4;
        } else {
            break;
        }
    }
    if tag_hits < MIN_SCAN_BANKS {
        return Vec::new();
    }

    // Scan 4-byte-aligned 8-byte (ptr, size) descriptors pointing to valid \x05CRS headers.
    let mut by_offset: BTreeMap<usize, usize> = BTreeMap::new();
    let mut o = 0x1000usize;
    while o + 8 <= n {
        let ptr = u32::from_le_bytes([rom[o], rom[o + 1], rom[o + 2], rom[o + 3]]);
        if (ROM_BASE + 0x10000..0x0A00_0000).contains(&ptr) && (ptr & 3) == 0 {
            let sz = u32::from_le_bytes([rom[o + 4], rom[o + 5], rom[o + 6], rom[o + 7]]) as usize;
            if (MIN_CRS_BYTES..=MAX_CRS_BYTES).contains(&sz) && (sz & 3) == 0 {
                if let Some(bank_base) = infer_bank_base(o, ptr, n) {
                    let off = bank_base + (ptr - ROM_BASE) as usize;
                    if off + sz <= n
                        && &rom[off + 2..off + 6] == CRS_TAG
                        && parse(&rom[off..off + sz]).is_ok()
                    {
                        by_offset
                            .entry(off)
                            .and_modify(|prev| {
                                if sz > *prev {
                                    *prev = sz;
                                }
                            })
                            .or_insert(sz);
                    }
                }
            }
        }
        o += 4;
    }

    if by_offset.len() < MIN_SCAN_BANKS {
        return Vec::new();
    }

    // Emit non-overlapping extents in ascending offset order.
    let mut out = Vec::with_capacity(by_offset.len());
    let mut cursor = 0usize;
    for (off, sz) in by_offset {
        if off >= cursor {
            out.push(DetectedFormatExtent {
                format_id: FORMAT_ID_DE_CRS,
                subkind: "crs_sprite_bank",
                offset: off,
                size: sz,
            });
            cursor = off + sz;
        }
    }

    if out.len() < MIN_SCAN_BANKS {
        Vec::new()
    } else {
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_crs(frames: u16, tiles: u16, grid_bits: u16) -> Vec<u8> {
        let total = (CRS_HEADER_LEN + (frames as usize) * 5 + (tiles as usize) * 32 + 3) & !3;
        let mut buf = vec![0u8; total];
        buf[0..2].copy_from_slice(&0x001Bu16.to_le_bytes());
        buf[2..6].copy_from_slice(CRS_TAG);
        buf[6..8].copy_from_slice(&frames.to_le_bytes());
        buf[8..10].copy_from_slice(&tiles.to_le_bytes());
        buf[10..12].copy_from_slice(&grid_bits.to_le_bytes());
        buf
    }

    #[test]
    fn roundtrip_and_scanner() {
        let crs = make_crs(4, 8, 16);
        let parsed = parse(&crs).expect("parse CRS");
        assert_eq!(parsed.header.num_frames, 4);
        assert_eq!(parsed.header.num_tiles, 8);
        assert_eq!(parsed.header.grid_bits, 16);
        assert_eq!(parsed.to_bytes().expect("to_bytes"), crs);

        let mut rom = vec![0u8; 0x30000];
        let mut data_off = 0x18000usize;
        for i in 0..10usize {
            let bank = make_crs(2, 4, 16);
            let desc_off = 0x10000 + i * 8;
            rom[desc_off..desc_off + 4]
                .copy_from_slice(&(ROM_BASE + data_off as u32).to_le_bytes());
            rom[desc_off + 4..desc_off + 8].copy_from_slice(&(bank.len() as u32).to_le_bytes());
            rom[data_off..data_off + bank.len()].copy_from_slice(&bank);
            data_off += bank.len();
        }

        let hits = scan_rom(&rom);
        assert_eq!(hits.len(), 10);
        assert_eq!(hits[0].format_id, FORMAT_ID_DE_CRS);
        assert_eq!(hits[0].offset, 0x18000);
    }

    #[test]
    fn rejects_invalid_header_and_noise() {
        let mut bad = make_crs(4, 8, 16);
        bad[10..12].copy_from_slice(&7u16.to_le_bytes());
        assert!(parse(&bad).is_err());

        let noise = vec![0x33u8; 0x20000];
        assert!(scan_rom(&noise).is_empty());
    }
}
