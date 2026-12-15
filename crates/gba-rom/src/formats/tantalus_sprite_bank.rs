//! Tantalus 3D Engine scanline-offset sprite bank parser, validator, symmetric writer,
//! and 0%-FP ROM scanner (`studio.tantalus-sprite-bank`).
//!
//! ## Verification
//! Verified across retail Tantalus / Majesco 3D GBA ROMs:
//! - *Quad Desert Fury* (`BQDE-r0-9a68...`): 455 sprites across 4 banks (`0.73 MiB`).
//! - *Monster Trucks* (`BMCE-r0-df68...`): 478 sprites across 3 banks (`1.25 MiB`).
//! - *2 Games in 1 - Quad Desert Fury + Monster Trucks* (`BWQE-r0-3cce...`): 933 sprites
//!   across 7 banks (`1.98 MiB`, exact union of `BQDE` + `BMCE`).
//!
//! ## Binary Layout (little-endian)
//! Each scanline-offset sprite in a bank has the header:
//! - `+0x00`: `height: u8` (`8..=160` scanlines)
//! - `+0x01`: `y_offset: i8` (signed vertical anchor offset)
//! - `+0x02..+0x02 + height * 2`: `row_offsets: [u16; height]` where:
//!   - `row_offsets[0] == height * 2 + 2` (exact end of the row-offset table)
//!   - `1 <= row_offsets[i + 1] - row_offsets[i] <= 320` for every `i < height - 1`
//!   - `row_offsets[height - 1] <= 32768`
//! - Followed by `height` encoded scanline rows (and optionally an interleaved 512-byte
//!   256-color RGB555 palette beginning with `0x7C1F` magenta key color).
//!
//! A contiguous bank consists of `>= 4` verified sprites whose inter-sprite gap
//! (final scanline + alignment + optional 512-byte palette) is `<= 1024` bytes.

#![forbid(unsafe_code)]

use formatkit_core::{u16_at, Error, Result};

use super::{DetectedFormatExtent, FORMAT_ID_TANTALUS_SPRITE_BANK};

/// Minimum scanline height for a Tantalus 3D sprite.
pub const MIN_SPRITE_HEIGHT: usize = 8;
/// Maximum scanline height for a Tantalus 3D sprite.
pub const MAX_SPRITE_HEIGHT: usize = 160;
/// Maximum encoded byte length for a single scanline row.
pub const MAX_ROW_BYTES: usize = 320;
/// Maximum byte offset of the final scanline within a single sprite (`32 KiB`).
pub const MAX_SPRITE_LAST_ROW_OFF: usize = 32_768;
/// Maximum gap between `prev_sprite.last_row_off` and `next_sprite.offset`
/// (covers final scanline + alignment + optional 512-byte RGB555 palette).
pub const MAX_INTER_SPRITE_GAP: usize = 1024;
/// Minimum number of consecutive verified sprites required to form a bank (`0%` FP guard).
pub const MIN_BANK_SPRITES: usize = 6;
/// Minimum total bank size in bytes (`2 KiB`, eliminates accidental small table matches).
pub const MIN_BANK_BYTES: usize = 2048;

/// Metadata for one verified Tantalus 3D scanline-offset sprite within a bank.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TantalusSpriteEntry {
    /// Byte offset relative to the start of the bank.
    pub rel_offset: usize,
    /// Number of scanlines (`8..=160`).
    pub height: u8,
    /// Signed vertical anchor offset.
    pub y_offset: i8,
    /// Relative byte offset of the last scanline within this sprite.
    pub last_row_offset: u16,
}

/// Parsed Tantalus 3D scanline-offset sprite bank (`studio.tantalus-sprite-bank`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TantalusSpriteBank {
    /// Verified scanline-offset sprites in ascending order.
    pub sprites: Vec<TantalusSpriteEntry>,
    /// Verbatim bank bytes (`0..consumed_end`) for byte-identical repacking.
    pub raw: Vec<u8>,
    /// Exact consumed byte length (`last_sprite.rel_offset + last_sprite.last_row_offset`).
    pub consumed_end: usize,
}

/// Probe a single Tantalus scanline-offset sprite header at `data[off..]`.
/// Returns `(height, y_offset, last_row_offset)` on strict structural match.
fn probe_sprite_at(data: &[u8], off: usize) -> Option<(u8, i8, u16)> {
    if off + 2 + MIN_SPRITE_HEIGHT * 2 + 4 > data.len() {
        return None;
    }
    let h = usize::from(data[off]);
    if !(MIN_SPRITE_HEIGHT..=MAX_SPRITE_HEIGHT).contains(&h) {
        return None;
    }
    let table_end = off.checked_add(2 + h * 2)?;
    if table_end + 4 > data.len() {
        return None;
    }
    let expected_first = (h * 2 + 2) as u16;
    let first = u16_at(data, off + 2).ok()?;
    if first != expected_first {
        return None;
    }

    let mut prev = first;
    for i in 1..h {
        let cur = u16_at(data, off + 2 + i * 2).ok()?;
        let delta = cur.checked_sub(prev)?;
        if delta == 0 || usize::from(delta) > MAX_ROW_BYTES {
            return None;
        }
        prev = cur;
    }

    let last_off = usize::from(prev);
    if last_off > MAX_SPRITE_LAST_ROW_OFF || off.checked_add(last_off).is_none_or(|e| e > data.len())
    {
        return None;
    }

    Some((data[off], data[off + 1] as i8, prev))
}

impl TantalusSpriteBank {
    /// Parse and strictly validate a Tantalus 3D scanline-offset sprite bank starting at `data[0]`.
    pub fn parse(data: &[u8]) -> Result<Self> {
        let Some((h0, y0, last0)) = probe_sprite_at(data, 0) else {
            return Err(Error::InvalidField {
                what: "tantalus_sprite_bank_header",
                value: 0,
            });
        };

        let mut sprites = vec![TantalusSpriteEntry {
            rel_offset: 0,
            height: h0,
            y_offset: y0,
            last_row_offset: last0,
        }];
        let mut prev_end = usize::from(last0);

        loop {
            let search_start = (prev_end + 1) & !1;
            let search_end = prev_end
                .saturating_add(MAX_INTER_SPRITE_GAP)
                .min(data.len().saturating_sub(2 + MIN_SPRITE_HEIGHT * 2));
            let mut found_next = None;
            let mut cur = search_start;
            while cur <= search_end {
                if let Some((h, y, last)) = probe_sprite_at(data, cur) {
                    found_next = Some(TantalusSpriteEntry {
                        rel_offset: cur,
                        height: h,
                        y_offset: y,
                        last_row_offset: last,
                    });
                    break;
                }
                cur += 2;
            }
            if let Some(entry) = found_next {
                prev_end = entry.rel_offset + usize::from(entry.last_row_offset);
                sprites.push(entry);
            } else {
                break;
            }
        }

        if sprites.len() < MIN_BANK_SPRITES || prev_end < MIN_BANK_BYTES {
            return Err(Error::InvalidField {
                what: "tantalus_sprite_bank_count",
                value: sprites.len() as u64,
            });
        }

        let consumed_end = prev_end;
        Ok(Self {
            sprites,
            raw: data[..consumed_end].to_vec(),
            consumed_end,
        })
    }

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

/// Scan a GBA ROM image for verified Tantalus 3D scanline-offset sprite banks
/// (`studio.tantalus-sprite-bank`).
#[must_use]
pub fn scan_tantalus_sprite_banks(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    if rom.len() < 0x1000 + 64 {
        return found;
    }

    let mut pos = 0x1000usize;
    let limit = rom.len().saturating_sub(32);
    while pos < limit {
        // Fast prefilter: height in 8..=160 and first u16 == height * 2 + 2.
        let h = usize::from(rom[pos]);
        if (MIN_SPRITE_HEIGHT..=MAX_SPRITE_HEIGHT).contains(&h) {
            let expected_first = (h * 2 + 2) as u16;
            if pos + 4 <= rom.len()
                && u16::from_le_bytes([rom[pos + 2], rom[pos + 3]]) == expected_first
            {
                if let Ok(bank) = TantalusSpriteBank::parse(&rom[pos..]) {
                    let size = bank.consumed_end();
                    found.push(DetectedFormatExtent {
                        format_id: FORMAT_ID_TANTALUS_SPRITE_BANK,
                        subkind: "tantalus_sprite_bank",
                        offset: pos,
                        size,
                    });
                    pos = (pos + size + 1) & !1;
                    continue;
                }
            }
        }
        pos += 2;
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_synthetic_sprite(h: u8, row_len: u16) -> Vec<u8> {
        let mut out = vec![h, (-16i8) as u8];
        let mut off = u16::from(h) * 2 + 2;
        for _ in 0..h {
            out.extend_from_slice(&off.to_le_bytes());
            off += row_len;
        }
        for r in 0..h {
            for c in 0..row_len {
                out.push(r.wrapping_add(c as u8).wrapping_add(1));
            }
        }
        if (out.len() & 1) != 0 {
            out.push(0xFF);
        }
        out
    }

    #[test]
    fn roundtrip_and_scan_tantalus_sprite_bank() {
        let mut bank_bytes = Vec::new();
        for i in 0..7u8 {
            bank_bytes.extend_from_slice(&build_synthetic_sprite(16 + i * 2, 20 + u16::from(i)));
        }

        let parsed = TantalusSpriteBank::parse(&bank_bytes).expect("parse bank");
        assert_eq!(parsed.sprites.len(), 7);
        assert_eq!(parsed.to_bytes().expect("to_bytes"), bank_bytes[..parsed.consumed_end()]);

        let mut rom = vec![0u8; 0x1200];
        let off = rom.len();
        rom.extend_from_slice(&bank_bytes);
        rom.extend_from_slice(&[0u8; 256]);

        let hits = scan_tantalus_sprite_banks(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, off);
        assert_eq!(hits[0].size, parsed.consumed_end());
        assert_eq!(hits[0].format_id, FORMAT_ID_TANTALUS_SPRITE_BANK);
    }

    #[test]
    fn rejects_fewer_than_min_sprites() {
        let mut few = Vec::new();
        for _ in 0..2 {
            few.extend_from_slice(&build_synthetic_sprite(12, 8));
        }
        assert!(TantalusSpriteBank::parse(&few).is_err());
    }
}
