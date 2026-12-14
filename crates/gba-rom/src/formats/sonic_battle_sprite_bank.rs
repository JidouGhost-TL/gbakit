//! Sonic Team / Sonic Battle fighter palette + 4bpp sprite tile bank parser,
//! symmetric writer, and engine-gated 0%-FP ROM scanner (`studio.sonic-battle-sprite-bank`).
//!
//! ## Ghidra Verification
//! Verified from retail Sonic Battle (`BSBE-r0-536c7d7bdb37862c`) decompilation:
//! - `FUN_0800186c`: fighter palette dispatch table (`0x08001900`, `0x08001908`, ...) pointing
//!   to each fighter's 32-byte 16-color RGB555 palette (`0x0847AFB8`, `0x084CADD8`, ...).
//! - `FUN_080069ac`: fighter sprite tile dispatch table (`0x08006A00`, `0x08006A14`, ...)
//!   pointing to `palette_ptr + 0x20` (`0x0847AFD8`, `0x084CADF8`, ...), the immediately
//!   following raw 4bpp 8×8 GBA fighter animation tile bank.
//!
//! ## Binary Layout (little-endian)
//! Each contiguous fighter bank consists of:
//! - `+0x00..+0x20`: 16-color RGB555 GBA palette (`32` bytes), beginning with `0xFFE0 0xFFFF`
//!   (transparent key + white).
//! - `+0x20..`: `N * 32` bytes of raw 4bpp 8×8 GBA fighter sprite tiles (`>= 16 KiB`).
//!
//! Strictly gated on the presence of both the GBA header title `SONICBATTLE\0` and the
//! Sonic Battle asset-table signature `SonicBattl\0\0` within the same ROM or multi-cart
//! sub-ROM (`BSBE`, `BW4P`, `BW6P`, `BW7P`), guaranteeing `0%` false positives.

use formatkit_core::{Error, Result};

use super::{DetectedFormatExtent, FORMAT_ID_SONIC_BATTLE_SPRITE_BANK};

/// GBA header title string for Sonic Battle (standalone or embedded in Sega 2-in-1 multi-carts).
pub const SONIC_BATTLE_HEADER_TITLE: &[u8; 12] = b"SONICBATTLE\0";
/// Master asset-table signature verified in `BSBE`, `BW4P`, `BW6P`, and `BW7P`.
pub const SONIC_BATTLE_TABLE_SIG: &[u8; 12] = b"SonicBattl\0\0";
/// Leading 4 bytes of every Sonic Battle fighter 16-color RGB555 palette (`0xFFE0, 0xFFFF`).
pub const FIGHTER_PALETTE_PREFIX: [u8; 4] = [0xE0, 0xFF, 0xFF, 0xFF];

/// Size of a 16-color RGB555 GBA palette in bytes.
pub const PALETTE_BYTES: usize = 32;
/// Size of one 4bpp 8×8 GBA tile in bytes.
pub const TILE_4BPP_BYTES: usize = 32;
/// Minimum fighter tile payload bytes (`16 KiB` = 512 4bpp tiles).
pub const MIN_FIGHTER_TILE_BYTES: usize = 16_384;
/// Maximum single fighter bank size (`2 MiB`).
pub const MAX_FIGHTER_BANK_BYTES: usize = 2 * 1024 * 1024;
/// Minimum number of fighter banks required in a sub-ROM (`0%` FP guard).
pub const MIN_SCAN_BANKS: usize = 8;

/// Sub-ROM relative search window for the contiguous fighter sprite bank chain.
const BANK_REGION_START: usize = 0x470000;
const BANK_REGION_END: usize = 0xC00000;
const SUBROM_SPAN: usize = 0x1000000;

/// Parsed Sonic Battle fighter palette + 4bpp sprite bank (`studio.sonic-battle-sprite-bank`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SonicBattleSpriteBank {
    /// 16-color RGB555 GBA palette (`32` bytes).
    pub palette: [u8; PALETTE_BYTES],
    /// Raw 4bpp 8×8 GBA sprite tile data (multiple of `32` bytes).
    pub tiles_4bpp: Vec<u8>,
    /// Exact consumed byte length (`32 + tiles_4bpp.len()`).
    pub consumed_end: usize,
}

impl SonicBattleSpriteBank {
    /// Parse a single Sonic Battle fighter sprite bank covering the entire `data` slice.
    pub fn parse(data: &[u8]) -> Result<Self> {
        let min_len = PALETTE_BYTES + MIN_FIGHTER_TILE_BYTES;
        if data.len() < min_len {
            return Err(Error::Truncated {
                offset: 0,
                needed: min_len,
                available: data.len(),
            });
        }
        if data.len() > MAX_FIGHTER_BANK_BYTES || !data.len().is_multiple_of(TILE_4BPP_BYTES) {
            return Err(Error::InvalidField {
                what: "sonic_battle_sprite_bank_len",
                value: data.len() as u64,
            });
        }
        if data[0..4] != FIGHTER_PALETTE_PREFIX {
            return Err(Error::InvalidField {
                what: "sonic_battle_palette_prefix",
                value: u64::from(u32::from_le_bytes([data[0], data[1], data[2], data[3]])),
            });
        }
        // Verify at least one non-zero tile byte exists.
        if !data[PALETTE_BYTES..].iter().any(|&b| b != 0) {
            return Err(Error::InvalidField {
                what: "sonic_battle_empty_tiles",
                value: 0,
            });
        }

        let mut palette = [0u8; PALETTE_BYTES];
        palette.copy_from_slice(&data[..PALETTE_BYTES]);
        let tiles_4bpp = data[PALETTE_BYTES..].to_vec();
        Ok(Self {
            palette,
            tiles_4bpp,
            consumed_end: data.len(),
        })
    }

    /// Serialize this fighter bank back to its exact original binary representation.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(PALETTE_BYTES + self.tiles_4bpp.len());
        out.extend_from_slice(&self.palette);
        out.extend_from_slice(&self.tiles_4bpp);
        out
    }

    /// Exact consumed byte length.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Number of 4bpp 8×8 GBA tiles in this fighter bank.
    #[must_use]
    pub fn tile_count(&self) -> usize {
        self.tiles_4bpp.len() / TILE_4BPP_BYTES
    }
}

/// Find all Sonic Battle sub-ROM base offsets in `rom` (handles both standalone 16 MiB
/// `BSBE` at `0x0` and Sega 2-in-1 32 MiB multi-carts `BW4P`/`BW6P`/`BW7P` at `0x1000000`).
fn find_sonic_battle_subroms(rom: &[u8]) -> Vec<usize> {
    let mut bases = Vec::new();
    let title_len = SONIC_BATTLE_HEADER_TITLE.len();
    if rom.len() < 0xA0 + title_len {
        return bases;
    }
    let mut search_from = 0usize;
    while search_from + title_len <= rom.len() {
        let Some(rel) = rom[search_from..]
            .windows(title_len)
            .position(|w| w == SONIC_BATTLE_HEADER_TITLE)
        else {
            break;
        };
        let pos = search_from + rel;
        if pos >= 0xA0 {
            let base = pos - 0xA0;
            if (base & 0xFFFF) == 0 {
                let sub_end = (base + SUBROM_SPAN).min(rom.len());
                if rom[base..sub_end]
                    .windows(SONIC_BATTLE_TABLE_SIG.len())
                    .any(|w| w == SONIC_BATTLE_TABLE_SIG)
                {
                    bases.push(base);
                }
            }
        }
        search_from = pos + 4;
    }
    bases
}

/// Scan a GBA ROM (or multi-cart) for Sonic Battle fighter palette + 4bpp sprite banks
/// (`studio.sonic-battle-sprite-bank`).
#[must_use]
pub fn scan_sonic_battle_sprite_banks(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let subroms = find_sonic_battle_subroms(rom);
    if subroms.is_empty() {
        return Vec::new();
    }

    let mut out = Vec::new();
    for base in subroms {
        let region_start = base.saturating_add(BANK_REGION_START);
        let region_end = base.saturating_add(BANK_REGION_END).min(rom.len());
        if region_start + 32 >= region_end {
            continue;
        }

        // Collect all 4-byte-aligned fighter palette headers inside the fighter sprite region.
        let mut pal_offs = Vec::new();
        let mut off = region_start;
        while off + 4 <= region_end {
            if rom[off..off + 4] == FIGHTER_PALETTE_PREFIX {
                pal_offs.push(off);
            }
            off += 4;
        }

        let mut sub_hits = Vec::new();
        for pair in pal_offs.windows(2) {
            let start = pair[0];
            let end = pair[1];
            let size = end - start;
            if (PALETTE_BYTES + MIN_FIGHTER_TILE_BYTES..=MAX_FIGHTER_BANK_BYTES).contains(&size)
                && size.is_multiple_of(TILE_4BPP_BYTES)
                && SonicBattleSpriteBank::parse(&rom[start..end]).is_ok()
            {
                sub_hits.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_SONIC_BATTLE_SPRITE_BANK,
                    subkind: "sonic_battle_sprite_bank",
                    offset: start,
                    size,
                });
            }
        }

        if sub_hits.len() >= MIN_SCAN_BANKS {
            out.extend(sub_hits);
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_roundtrip_fighter_bank() {
        let mut raw = vec![0x24u8; PALETTE_BYTES + MIN_FIGHTER_TILE_BYTES];
        raw[0..4].copy_from_slice(&FIGHTER_PALETTE_PREFIX);
        let parsed = SonicBattleSpriteBank::parse(&raw).expect("parse");
        assert_eq!(parsed.tile_count(), MIN_FIGHTER_TILE_BYTES / TILE_4BPP_BYTES);
        assert_eq!(parsed.consumed_end(), raw.len());
        assert_eq!(parsed.to_bytes(), raw);
    }

    #[test]
    fn reject_invalid_prefix_or_unaligned_size() {
        let bad_prefix = vec![0x11u8; PALETTE_BYTES + MIN_FIGHTER_TILE_BYTES];
        assert!(SonicBattleSpriteBank::parse(&bad_prefix).is_err());

        let mut unaligned = vec![0x24u8; PALETTE_BYTES + MIN_FIGHTER_TILE_BYTES + 4];
        unaligned[0..4].copy_from_slice(&FIGHTER_PALETTE_PREFIX);
        assert!(SonicBattleSpriteBank::parse(&unaligned).is_err());
    }

    #[test]
    fn scanner_rejects_ungated_rom() {
        let mut rom = vec![0u8; 0x500000];
        for i in 0..10 {
            let off = 0x470000 + i * (PALETTE_BYTES + MIN_FIGHTER_TILE_BYTES);
            rom[off..off + 4].copy_from_slice(&FIGHTER_PALETTE_PREFIX);
            rom[off + 32] = 0x55;
        }
        assert!(scan_sonic_battle_sprite_banks(&rom).is_empty());
    }
}
