//! Vanguard / Bandai self-contained sprite & animation pack parser, extractor,
//! symmetric writer, and 0%-FP ROM scanner (`studio.vanguard-sprite-pack`).
//!
//! Binary layout at 4-byte aligned ROM offset:
//! - `+0x00`: `u32 flags == 0x0000_0000`
//! - `+0x04`: `u32 format_id == 0x0000_0006`
//! - `+0x08`: `u32 tile_off` (byte offset from pack start to 4bpp GBA tile data)
//! - `+0x0C`: `u32 pal_off` (byte offset from pack start to BGR555 palette)
//! - `+0x10`: `u32 anim_count` (`1..=2000`)
//! - `+0x14`: `u32 anim_offs[anim_count]` (offsets relative to `+0x14`;
//!   `anim_offs[0] == anim_count * 4`, strictly monotonically increasing,
//!   `0x14 + anim_offs[anim_count - 1] < tile_off`)
//! - `+0x14 + anim_offs[0] .. tile_off`: OAM and animation frame tables
//! - `tile_off .. pal_off`: 4bpp GBA tiles (`(pal_off - tile_off) % 32 == 0`)
//! - `pal_off .. pal_off + 32`: 16-color BGR555 palette (all 16 entries have bit 15 clear)

use formatkit_core::{u16_at, u32_at, Endian, Error, Result};
use formatkit_layout::{CountedOffsetArraySpec, IntWidth, OffsetBase, OffsetOrderPolicy};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_VANGUARD_SPRITE_PACK};

/// 8-byte header magic (`flags = 0`, `format_id = 6`).
pub const VANGUARD_MAGIC: [u8; 8] = [0x00, 0x00, 0x00, 0x00, 0x06, 0x00, 0x00, 0x00];
/// Minimum animation entry count.
pub const MIN_ANIM_COUNT: u32 = 1;
/// Maximum animation entry count.
pub const MAX_ANIM_COUNT: u32 = 2_000;
/// Maximum `pal_off` offset within a single pack (`4 MiB`).
pub const MAX_PAL_OFFSET: usize = 0x0040_0000;
/// Size of one 16-color GBA BGR555 palette in bytes.
pub const PALETTE_BYTES: usize = 32;
/// Fixed header size before `anim_offs[]` (`flags`, `format_id`, `tile_off`, `pal_off`, `anim_count`).
pub const HEADER_BYTES: usize = 0x14;

/// Parsed `studio.vanguard-sprite-pack` asset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VanguardSpritePack {
    /// Header flags (`0`).
    pub flags: u32,
    /// Header format identifier (`6`).
    pub format_id: u32,
    /// Byte offset from pack start to 4bpp GBA tiles.
    pub tile_off: u32,
    /// Byte offset from pack start to BGR555 palette.
    pub pal_off: u32,
    /// Animation table offsets relative to `+0x14`.
    pub anim_offs: Vec<u32>,
    /// OAM and animation frame data (`[0x14 + anim_count * 4 .. tile_off]`).
    pub anim_data: Vec<u8>,
    /// 4bpp GBA tile data (`[tile_off .. pal_off]`, multiple of 32 bytes).
    pub tiles_4bpp: Vec<u8>,
    /// 16-color BGR555 palette (`[pal_off .. pal_off + 32]`).
    pub palette_bgr555: Vec<u8>,
    /// Exact consumed byte length (`pal_off + 32`).
    pub consumed_end: usize,
}

impl VanguardSpritePack {
    /// Exact consumed byte length of this sprite pack.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Number of 8x8 4bpp GBA tiles in `tiles_4bpp`.
    #[must_use]
    pub fn tile_count(&self) -> usize {
        self.tiles_4bpp.len() / 32
    }

    /// Extract each animation entry's byte slice from `anim_data`.
    #[must_use]
    pub fn anim_slices(&self) -> Vec<&[u8]> {
        let base = self.anim_offs.len() * 4;
        let total = self.anim_data.len();
        let mut out = Vec::with_capacity(self.anim_offs.len());
        for (i, &rel) in self.anim_offs.iter().enumerate() {
            let start = (rel as usize).saturating_sub(base).min(total);
            let end = if i + 1 < self.anim_offs.len() {
                (self.anim_offs[i + 1] as usize)
                    .saturating_sub(base)
                    .min(total)
            } else {
                total
            };
            out.push(&self.anim_data[start..end.max(start)]);
        }
        out
    }

    /// Decode the 16-color BGR555 palette into RGB888 triples.
    #[must_use]
    pub fn palette_rgb888(&self) -> Vec<(u8, u8, u8)> {
        let mut colors = Vec::with_capacity(self.palette_bgr555.len() / 2);
        for &[lo, hi] in self.palette_bgr555.as_chunks::<2>().0 {
            let raw = u16::from_le_bytes([lo, hi]);
            let r5 = (raw & 0x1F) as u8;
            let g5 = ((raw >> 5) & 0x1F) as u8;
            let b5 = ((raw >> 10) & 0x1F) as u8;
            colors.push(((r5 << 3) | (r5 >> 2), (g5 << 3) | (g5 >> 2), (b5 << 3) | (b5 >> 2)));
        }
        colors
    }

    /// Serialize this sprite pack back to its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        if self.flags != 0 || self.format_id != 6 {
            return Err(Error::InvalidField {
                what: "vanguard sprite pack magic",
                value: u64::from(self.format_id),
            });
        }
        let anim_count = self.anim_offs.len();
        if anim_count < MIN_ANIM_COUNT as usize || anim_count > MAX_ANIM_COUNT as usize {
            return Err(Error::InvalidField {
                what: "vanguard sprite pack anim_count",
                value: anim_count as u64,
            });
        }
        if !self.tiles_4bpp.len().is_multiple_of(32) || self.palette_bgr555.len() != PALETTE_BYTES {
            return Err(Error::InvalidField {
                what: "vanguard sprite pack tile/palette size",
                value: self.tiles_4bpp.len() as u64,
            });
        }

        let mut out = Vec::with_capacity(self.consumed_end);
        out.extend_from_slice(&self.flags.to_le_bytes());
        out.extend_from_slice(&self.format_id.to_le_bytes());
        out.extend_from_slice(&self.tile_off.to_le_bytes());
        out.extend_from_slice(&self.pal_off.to_le_bytes());
        out.extend_from_slice(&(anim_count as u32).to_le_bytes());
        for &off in &self.anim_offs {
            out.extend_from_slice(&off.to_le_bytes());
        }
        out.extend_from_slice(&self.anim_data);
        out.extend_from_slice(&self.tiles_4bpp);
        out.extend_from_slice(&self.palette_bgr555);
        Ok(out)
    }
}

/// Check that a 32-byte BGR555 palette has bit 15 clear on all 16 colors.
#[inline]
fn is_valid_bgr555_palette(data: &[u8], off: usize) -> bool {
    if off.checked_add(PALETTE_BYTES).is_none_or(|e| e > data.len()) {
        return false;
    }
    for k in 0..16 {
        let Ok(c) = u16_at(data, off + k * 2) else {
            return false;
        };
        if (c & 0x8000) != 0 {
            return false;
        }
    }
    true
}

/// Parse and strictly validate a `studio.vanguard-sprite-pack` starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<VanguardSpritePack> {
    if slice.len() < HEADER_BYTES + 4 {
        return Err(Error::Truncated {
            offset: 0,
            needed: HEADER_BYTES + 4,
            available: slice.len(),
        });
    }
    if slice[..8] != VANGUARD_MAGIC {
        return Err(Error::InvalidField {
            what: "vanguard sprite pack magic",
            value: u64::from(u32_at(slice, 4).unwrap_or(0)),
        });
    }

    let tile_off = u32_at(slice, 0x08)? as usize;
    let pal_off = u32_at(slice, 0x0C)? as usize;
    let anim_count = u32_at(slice, 0x10)?;

    if !(MIN_ANIM_COUNT..=MAX_ANIM_COUNT).contains(&anim_count) {
        return Err(Error::InvalidField {
            what: "vanguard sprite pack anim_count",
            value: u64::from(anim_count),
        });
    }

    let anim_table_bytes = (anim_count as usize) * 4;
    let anim_data_start = HEADER_BYTES + anim_table_bytes;
    if !(anim_data_start < tile_off && tile_off < pal_off && pal_off <= MAX_PAL_OFFSET) {
        return Err(Error::InvalidField {
            what: "vanguard sprite pack section offsets",
            value: pal_off as u64,
        });
    }
    if !(pal_off - tile_off).is_multiple_of(32) {
        return Err(Error::InvalidField {
            what: "vanguard sprite pack tile section alignment",
            value: (pal_off - tile_off) as u64,
        });
    }

    let pack_end = pal_off.checked_add(PALETTE_BYTES).ok_or(Error::InvalidField {
        what: "vanguard sprite pack end overflow",
        value: pal_off as u64,
    })?;
    if pack_end > slice.len() {
        return Err(Error::Truncated {
            offset: 0,
            needed: pack_end,
            available: slice.len(),
        });
    }

    let anim_spec = CountedOffsetArraySpec::new(
        HEADER_BYTES,
        anim_count as usize,
        IntWidth::U32,
        Endian::Little,
        MAX_ANIM_COUNT as usize,
    )
    .with_offset_base(OffsetBase::TableStart)
    .with_order_policy(OffsetOrderPolicy::RequireMonotonic);
    let anim_spans = anim_spec
        .parse(&slice[..tile_off])
        .map_err(|_| Error::InvalidField {
            what: "vanguard sprite pack non-monotonic anim_offs",
            value: u64::from(anim_count),
        })?;

    if anim_spans.first().map(|s| s.offset as usize) != Some(anim_data_start) {
        return Err(Error::InvalidField {
            what: "vanguard sprite pack anim_offs[0]",
            value: anim_spans.first().map_or(0, |s| s.offset),
        });
    }
    let mut anim_offs = Vec::with_capacity(anim_spans.len());
    for span in &anim_spans {
        if span.size == 0 {
            return Err(Error::InvalidField {
                what: "vanguard sprite pack non-monotonic anim_offs",
                value: span.offset,
            });
        }
        anim_offs.push((span.offset as usize - HEADER_BYTES) as u32);
    }

    if !is_valid_bgr555_palette(slice, pal_off) {
        return Err(Error::InvalidField {
            what: "vanguard sprite pack BGR555 palette",
            value: pal_off as u64,
        });
    }

    Ok(VanguardSpritePack {
        flags: 0,
        format_id: 6,
        tile_off: tile_off as u32,
        pal_off: pal_off as u32,
        anim_offs,
        anim_data: slice[anim_data_start..tile_off].to_vec(),
        tiles_4bpp: slice[tile_off..pal_off].to_vec(),
        palette_bgr555: slice[pal_off..pack_end].to_vec(),
        consumed_end: pack_end,
    })
}

/// Scan a GBA ROM image for verified 0%-FP `studio.vanguard-sprite-pack` assets.
pub fn scan_vanguard_sprite_pack(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let n = rom.len();
    if n < HEADER_BYTES + 4 + PALETTE_BYTES {
        return Vec::new();
    }

    let mut found = Vec::new();
    let mut pos = 0usize;
    let mut last_end = 0usize;

    while pos + HEADER_BYTES + 4 <= n {
        let Some(rel) = rom[pos..].windows(8).position(|w| w == VANGUARD_MAGIC) else {
            break;
        };
        let idx = pos + rel;
        if idx + HEADER_BYTES + 4 >= n {
            break;
        }
        if (idx & 3) != 0 || idx < last_end {
            pos = idx + 1;
            continue;
        }

        if let Ok(pack) = parse(&rom[idx..]) {
            let pack_end = idx + pack.consumed_end();
            found.push(DetectedFormatExtent {
                format_id: FORMAT_ID_VANGUARD_SPRITE_PACK,
                subkind: "sprite-pack",
                offset: idx,
                size: pack.consumed_end(),
            });
            last_end = pack_end;
            pos = align_up_4(pack_end);
            continue;
        }

        pos = idx + 4;
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn make_valid_pack() -> Vec<u8> {
        let anim_offs = vec![12u32, 20, 28]; // 0x14 + 12 = 0x20, + 28 = 0x30
        let anim_data = vec![0xAAu8; 24]; // 0x20..0x38 -> tile_off = 0x38
        let tile_off = (HEADER_BYTES + anim_offs.len() * 4 + anim_data.len()) as u32;
        let tiles_4bpp = vec![0x5Au8; 64]; // 2 tiles
        let pal_off = tile_off + tiles_4bpp.len() as u32;
        let mut palette_bgr555 = Vec::with_capacity(32);
        for i in 0..16u16 {
            palette_bgr555.extend_from_slice(&(i * 0x0421).to_le_bytes());
        }

        let pack = VanguardSpritePack {
            flags: 0,
            format_id: 6,
            tile_off,
            pal_off,
            anim_offs,
            anim_data,
            tiles_4bpp,
            palette_bgr555,
            consumed_end: pal_off as usize + 32,
        };
        pack.to_bytes().unwrap()
    }

    #[test]
    fn parses_extracts_and_roundtrips_pack() {
        let raw = make_valid_pack();
        let parsed = parse(&raw).expect("parse valid vanguard pack");
        assert_eq!(parsed.anim_offs.len(), 3);
        assert_eq!(parsed.tile_count(), 2);
        assert_eq!(parsed.consumed_end(), raw.len());
        assert_eq!(parsed.to_bytes().unwrap(), raw);
        let slices = parsed.anim_slices();
        assert_eq!(slices.len(), 3);
        assert_eq!(slices[0].len(), 8);
        assert_eq!(slices[1].len(), 8);
        assert_eq!(slices[2].len(), 8);
        assert_eq!(parsed.palette_rgb888().len(), 16);
    }

    #[test]
    fn rejects_invalid_magic_palette_and_monotonicity() {
        let mut bad_pal = make_valid_pack();
        let pal_off = u32_at(&bad_pal, 0x0C).unwrap() as usize;
        bad_pal[pal_off + 1] |= 0x80; // set bit 15
        assert!(parse(&bad_pal).is_err());

        let mut bad_mono = make_valid_pack();
        // Make anim_offs[2] == anim_offs[1]
        bad_mono[0x1C..0x20].copy_from_slice(&20u32.to_le_bytes());
        assert!(parse(&bad_mono).is_err());

        let mut bad_magic = make_valid_pack();
        bad_magic[4] = 7;
        assert!(parse(&bad_magic).is_err());
    }

    #[test]
    fn scans_rom_and_advances_past_pack() {
        let pack = make_valid_pack();
        let mut rom = vec![0xFFu8; 0x400];
        rom[0x100..0x100 + pack.len()].copy_from_slice(&pack);
        rom[0x240..0x240 + pack.len()].copy_from_slice(&pack);

        let hits = scan_vanguard_sprite_pack(&rom);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].format_id, FORMAT_ID_VANGUARD_SPRITE_PACK);
        assert_eq!(hits[0].offset, 0x100);
        assert_eq!(hits[0].size, pack.len());
        assert_eq!(hits[1].offset, 0x240);
        assert_eq!(hits[1].size, pack.len());
    }
}
