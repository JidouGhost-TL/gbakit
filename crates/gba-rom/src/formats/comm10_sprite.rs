//! Shared `comm-010` 4-section sprite/palette/OAM/animation archive pack (`studio.comm10-sprite-pack`).
//!
//! Used across multiple Japanese studio titles in `comm-010`, including:
//! - *Bouken Yuuki Pluster World: Densetsu no Plust Gate* (`BPDJ`, `APJJ`)
//! - *Shin Megami Tensei: Devil Children - Messiah Riser* (`BDLJ`)
//! - *Legend of Dynamic: Goushouden - Houkai no Rondo* (`AVDJ`)
//! - *PukuPuku Tennen Kairanban: Youkoso! Illusion Land e* (`B3PJ`), *Koi no Cupid Daisakusen* (`BPQJ`)
//!
//! ## Container Format
//! - Bytes `0..4`: `01 00 CC CC` (`0xCCCC_0001` LE magic/version)
//! - Bytes `4..8`: `pal_offset = 0x44` (68-byte header)
//! - Bytes `8..12`: `tile_offset` (`>= 0x44`, `(tile_offset - 0x44) % 32 == 0` RGB555 palette banks)
//! - Bytes `12..16`: `oam_offset` (`>= tile_offset`)
//! - Bytes `16..20`: `anim_offset` (`>= oam_offset`)
//! - Bytes `20..24`: `total_size` (`>= anim_offset`, `<= 2 MiB`, 4-byte aligned)

#![forbid(unsafe_code)]

use std::collections::HashSet;

use formatkit_core::{Error, Result};

use super::{DetectedFormatExtent, FORMAT_ID_COMM10_SPRITE_PACK};

/// 4-byte LE magic for `comm-010` sprite archive packs (`01 00 CC CC`).
pub const COMM10_SPRITE_MAGIC: u32 = 0xCCCC_0001;
/// Fixed header size (`0x44` = 68 bytes).
pub const COMM10_SPRITE_HEADER_LEN: usize = 0x44;
/// Maximum accepted pack size (`2 MiB`).
pub const COMM10_SPRITE_MAX_SIZE: usize = 2 * 1024 * 1024;

/// Parsed `comm-010` 4-section sprite/palette/OAM/animation pack (`studio.comm10-sprite-pack`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comm10SpritePack {
    pub header: [u8; COMM10_SPRITE_HEADER_LEN],
    pub pal_offset: usize,
    pub tile_offset: usize,
    pub oam_offset: usize,
    pub anim_offset: usize,
    pub total_size: usize,
    pub payload: Vec<u8>,
}

impl Comm10SpritePack {
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.total_size
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(self.total_size);
        out.extend_from_slice(&self.header);
        out.extend_from_slice(&self.payload);
        Ok(out)
    }
}

/// Parse and strictly validate a `comm-010` sprite archive pack at `slice[0..]`.
pub fn parse(slice: &[u8]) -> Result<Comm10SpritePack> {
    if slice.len() < COMM10_SPRITE_HEADER_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: COMM10_SPRITE_HEADER_LEN,
            available: slice.len(),
        });
    }
    let magic = u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]);
    if magic != COMM10_SPRITE_MAGIC {
        return Err(Error::InvalidField {
            what: "comm10_sprite_magic",
            value: u64::from(magic),
        });
    }
    let pal_offset = u32::from_le_bytes([slice[4], slice[5], slice[6], slice[7]]) as usize;
    let tile_offset = u32::from_le_bytes([slice[8], slice[9], slice[10], slice[11]]) as usize;
    let oam_offset = u32::from_le_bytes([slice[12], slice[13], slice[14], slice[15]]) as usize;
    let anim_offset = u32::from_le_bytes([slice[16], slice[17], slice[18], slice[19]]) as usize;
    let total_size = u32::from_le_bytes([slice[20], slice[21], slice[22], slice[23]]) as usize;

    if pal_offset != COMM10_SPRITE_HEADER_LEN
        || tile_offset < pal_offset
        || ((tile_offset - pal_offset) & 0x1F) != 0
        || oam_offset < tile_offset
        || anim_offset < oam_offset
        || total_size < anim_offset
        || total_size <= COMM10_SPRITE_HEADER_LEN
        || total_size > COMM10_SPRITE_MAX_SIZE
        || (total_size & 3) != 0
    {
        return Err(Error::InvalidField {
            what: "comm10_sprite_section_layout",
            value: total_size as u64,
        });
    }
    if total_size > slice.len() {
        return Err(Error::Truncated {
            offset: 0,
            needed: total_size,
            available: slice.len(),
        });
    }

    let mut header = [0u8; COMM10_SPRITE_HEADER_LEN];
    header.copy_from_slice(&slice[..COMM10_SPRITE_HEADER_LEN]);
    let payload = slice[COMM10_SPRITE_HEADER_LEN..total_size].to_vec();

    Ok(Comm10SpritePack {
        header,
        pal_offset,
        tile_offset,
        oam_offset,
        anim_offset,
        total_size,
        payload,
    })
}

/// Scan a GBA ROM for verified `comm-010` `01 00 CC CC 44 00 00 00` sprite archive packs.
///
/// Requires either `>= 2` packs in the ROM or a ROM-pointer reference to prevent isolated false positives.
#[must_use]
pub fn scan_comm10_sprite_packs(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let rlen = rom.len();
    if rlen < COMM10_SPRITE_HEADER_LEN + 4 {
        return Vec::new();
    }

    let mut candidates = Vec::new();
    let mut off = 0usize;
    while off + COMM10_SPRITE_HEADER_LEN <= rlen {
        if rom[off] == 0x01
            && rom[off + 1] == 0x00
            && rom[off + 2] == 0xCC
            && rom[off + 3] == 0xCC
            && rom[off + 4] == 0x44
            && rom[off + 5] == 0x00
            && rom[off + 6] == 0x00
            && rom[off + 7] == 0x00
        {
            if let Ok(pack) = parse(&rom[off..]) {
                candidates.push((off, pack.total_size));
                off += pack.total_size;
                continue;
            }
        }
        off += 4;
    }

    if candidates.len() < 2 {
        // Require at least 2 validated packs across the ROM (or pointer-verified).
        if candidates.is_empty() {
            return Vec::new();
        }
        let target_ptr = 0x0800_0000u32 + candidates[0].0 as u32;
        let mut ptr_found = false;
        let mut p = 0usize;
        while p + 4 <= rlen {
            if u32::from_le_bytes([rom[p], rom[p + 1], rom[p + 2], rom[p + 3]]) == target_ptr {
                ptr_found = true;
                break;
            }
            p += 4;
        }
        if !ptr_found {
            return Vec::new();
        }
    }

    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(candidates.len());
    for (offset, size) in candidates {
        if seen.insert(offset) {
            out.push(DetectedFormatExtent {
                format_id: FORMAT_ID_COMM10_SPRITE_PACK,
                offset,
                size,
                subkind: "comm10_sprite_pack",
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_and_scans_comm10_sprite_pack() {
        let mut pack = vec![0u8; 0x100];
        pack[0..4].copy_from_slice(&COMM10_SPRITE_MAGIC.to_le_bytes());
        pack[4..8].copy_from_slice(&(0x44u32).to_le_bytes());
        pack[8..12].copy_from_slice(&(0x64u32).to_le_bytes());
        pack[12..16].copy_from_slice(&(0xC4u32).to_le_bytes());
        pack[16..20].copy_from_slice(&(0xE0u32).to_le_bytes());
        pack[20..24].copy_from_slice(&(0x100u32).to_le_bytes());

        let parsed = parse(&pack).expect("parse");
        assert_eq!(parsed.to_bytes().expect("to_bytes"), pack);

        let mut rom = vec![0u8; 0x2000];
        rom[0x1000..0x1100].copy_from_slice(&pack);
        rom[0x1100..0x1200].copy_from_slice(&pack);
        let hits = scan_comm10_sprite_packs(&rom);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].offset, 0x1000);
        assert_eq!(hits[0].size, 0x100);
        assert_eq!(hits[1].offset, 0x1100);
        assert_eq!(hits[1].size, 0x100);
    }
}
