//! Vicarious Visions RLE isometric level bank parser, symmetric writer, and ROM scanner
//! (`studio.vv-iso-level`).
//!
//! Layout (little-endian):
//! - **36-byte Level Descriptor Core in `.rodata`**:
//!   - `+0x00`: `map_w: u16`, `map_h: u16`
//!   - `+0x04`: `n_tiles_total: u16` (`n1`), `n_tiles_4bpp: u16` (`n2`, with `n2 <= n1`)
//!   - `+0x08`: `p_tiles: u32` (GBA ROM pointer `0x08xxxxxx`)
//!   - `+0x0C`: `p_metatiles: u32`
//!   - `+0x10`: `p_layer1: u32`
//!   - `+0x14`: `p_layer2: u32`
//!   - `+0x18`: `p_layer3: u32` (optional 3rd RLE layer pointer, or `0`)
//!   - `+0x1C`: `p_layer4: u32` (optional 4th RLE layer pointer, or `0`)
//!   - `+0x20`: `p_palette: u32` (`== p_tiles - 0x200`, 512-byte 256-color RGB555 palette)
//! - **Contiguous 5-Section Level Bank** (in either `MetatilesFirst` single-level order
//!   `M -> Layers -> Palette -> TileBank`, or `TilesFirst` shared-tileset multi-level order
//!   `Palette -> TileBank -> M -> Layers`):
//!   - **Metatile Table (`M`)**: `M` entries of `4 x u16` (`8` bytes/metatile).
//!   - **RLE Tilemap Layers (`L1`, `L2`, optional `L3`/`L4`)**: `u16 width`, `u16 height`
//!     (`16 <= width, height <= 1024`), `height x u32` row offsets in `u16` word units
//!     relative to `layer_start + 4 + 4 * height`, followed by RLE `u16` tokens:
//!     - `(tok & 0xC000) == 0x8000`: repeat `(tok & 0x3FFF)` times the next `u16`
//!     - `(tok & 0xC000) == 0xC000`: literal run of `(tok & 0x3FFF)` following `u16`s
//!     - otherwise: single literal `u16`
//!
//!     Every single row must decode to exact `width`. Consecutive sections are 4-byte aligned
//!     with zero padding (`0` or `2` zero bytes).
//!   - **Palette (`P`)**: `512` bytes (256 RGB555 entries) immediately preceding `p_tiles`.
//!   - **Hybrid Tile Bank (`T`)**:
//!     - Mode A (`n2 == 0`): `n1 * 64` bytes of 8bpp 8x8 tiles.
//!     - Mode B (`n2 > 0`): `n2 * 32` bytes (4bpp tiles) + `(n1 - n2) * 64` bytes (8bpp tiles)
//!       + `align4(n2 * 2)` bytes of `u16` mini-palette indices (`K = max(idx) + 1 <= n2`,
//!         zero-padded to 4 bytes if `n2` is odd) + `K * 16` bytes of 16-byte sub-palettes.

use std::collections::BTreeMap;

use formatkit_core::{u16_at, u32_at, Error, Result};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_VV_ISO_LEVEL};

/// GBA ROM bus base address.
const ROM_BASE: u32 = 0x0800_0000;
/// Size of the 36-byte level descriptor core.
pub const DESCRIPTOR_SIZE: usize = 36;
/// Size of the 256-color RGB555 palette preceding `p_tiles`.
pub const PALETTE_BYTES: usize = 0x200;
/// Byte size of one metatile entry (`4 x u16`).
pub const METATILE_BYTES: usize = 8;
/// Byte size of one 4bpp 8x8 GBA tile.
pub const TILE_4BPP_BYTES: usize = 32;
/// Byte size of one 8bpp 8x8 GBA tile.
pub const TILE_8BPP_BYTES: usize = 64;
/// Byte size of one Mode-B sub-palette.
pub const SUBPALETTE_BYTES: usize = 16;
/// Minimum valid RLE tilemap layer dimension (`width` and `height`).
pub const MIN_LAYER_DIM: u16 = 16;
/// Maximum valid RLE tilemap layer dimension (`width` and `height`).
pub const MAX_LAYER_DIM: u16 = 1024;
/// Allocation cap on metatile count per bank.
pub const MAX_METATILE_COUNT: usize = 65_536;
/// Allocation cap on total tile count (`n1`) per bank.
pub const MAX_TILE_COUNT: u16 = 32_768;
/// Allocation cap on RLE token words per layer.
pub const MAX_LAYER_TOKENS: usize = 1024 * 1024;

/// 36-byte Vicarious Visions isometric level descriptor core.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VvIsoLevelDescriptor {
    /// Map width in 8x8 tiles (or engine map units).
    pub map_w: u16,
    /// Map height in 8x8 tiles (or engine map units).
    pub map_h: u16,
    /// Total tile count (`n1`).
    pub n_tiles_total: u16,
    /// 4bpp tile count (`n2`; `0` for Mode A pure 8bpp, `1..=n1` for Mode B hybrid).
    pub n_tiles_4bpp: u16,
    /// GBA ROM pointer (`0x08xxxxxx`) to the tile bank.
    pub p_tiles: u32,
    /// GBA ROM pointer (`0x08xxxxxx`) to the metatile table.
    pub p_metatiles: u32,
    /// GBA ROM pointer (`0x08xxxxxx`) to RLE tilemap layer 1.
    pub p_layer1: u32,
    /// GBA ROM pointer (`0x08xxxxxx`) to RLE tilemap layer 2.
    pub p_layer2: u32,
    /// Optional GBA ROM pointer (`0x08xxxxxx`) to RLE tilemap layer 3, or `0`.
    pub p_layer3: u32,
    /// Optional GBA ROM pointer (`0x08xxxxxx`) to RLE tilemap layer 4, or `0`.
    pub p_layer4: u32,
    /// GBA ROM pointer (`0x08xxxxxx`) to the 512-byte RGB555 palette (`== p_tiles - 0x200`).
    pub p_palette: u32,
}

impl VvIsoLevelDescriptor {
    /// Parse a 36-byte descriptor from `slice[..36]`.
    pub fn parse(slice: &[u8]) -> Result<Self> {
        if slice.len() < DESCRIPTOR_SIZE {
            return Err(Error::Truncated {
                offset: 0,
                needed: DESCRIPTOR_SIZE,
                available: slice.len(),
            });
        }
        let map_w = u16_at(slice, 0x00)?;
        let map_h = u16_at(slice, 0x02)?;
        let n_tiles_total = u16_at(slice, 0x04)?;
        let n_tiles_4bpp = u16_at(slice, 0x06)?;
        let p_tiles = u32_at(slice, 0x08)?;
        let p_metatiles = u32_at(slice, 0x0C)?;
        let p_layer1 = u32_at(slice, 0x10)?;
        let p_layer2 = u32_at(slice, 0x14)?;
        let p_layer3 = u32_at(slice, 0x18)?;
        let p_layer4 = u32_at(slice, 0x1C)?;
        let p_palette = u32_at(slice, 0x20)?;

        if n_tiles_total == 0 || n_tiles_total > MAX_TILE_COUNT || n_tiles_4bpp > n_tiles_total {
            return Err(Error::InvalidField {
                what: "VV iso level descriptor tile counts",
                value: u64::from(n_tiles_total),
            });
        }
        if p_tiles < ROM_BASE + PALETTE_BYTES as u32 || p_palette != p_tiles - PALETTE_BYTES as u32
        {
            return Err(Error::InvalidField {
                what: "VV iso level descriptor palette pointer must equal p_tiles - 0x200",
                value: u64::from(p_palette),
            });
        }

        Ok(Self {
            map_w,
            map_h,
            n_tiles_total,
            n_tiles_4bpp,
            p_tiles,
            p_metatiles,
            p_layer1,
            p_layer2,
            p_layer3,
            p_layer4,
            p_palette,
        })
    }

    /// Serialize this descriptor back into its exact 36-byte little-endian representation.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; DESCRIPTOR_SIZE] {
        let mut out = [0u8; DESCRIPTOR_SIZE];
        out[0x00..0x02].copy_from_slice(&self.map_w.to_le_bytes());
        out[0x02..0x04].copy_from_slice(&self.map_h.to_le_bytes());
        out[0x04..0x06].copy_from_slice(&self.n_tiles_total.to_le_bytes());
        out[0x06..0x08].copy_from_slice(&self.n_tiles_4bpp.to_le_bytes());
        out[0x08..0x0C].copy_from_slice(&self.p_tiles.to_le_bytes());
        out[0x0C..0x10].copy_from_slice(&self.p_metatiles.to_le_bytes());
        out[0x10..0x14].copy_from_slice(&self.p_layer1.to_le_bytes());
        out[0x14..0x18].copy_from_slice(&self.p_layer2.to_le_bytes());
        out[0x18..0x1C].copy_from_slice(&self.p_layer3.to_le_bytes());
        out[0x1C..0x20].copy_from_slice(&self.p_layer4.to_le_bytes());
        out[0x20..0x24].copy_from_slice(&self.p_palette.to_le_bytes());
        out
    }
}

/// A parsed RLE-compressed isometric tilemap layer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VvIsoRleLayer {
    /// Decoded row width in metatile indices (`16..=1024`).
    pub width: u16,
    /// Number of rows (`16..=1024`).
    pub height: u16,
    /// Per-row starting offsets in `u16` word units relative to `4 + 4 * height`.
    pub row_offsets: Vec<u32>,
    /// Raw RLE `u16` token stream.
    pub token_words: Vec<u16>,
    /// Whether 2 zero bytes of 4-byte alignment padding follow this layer in a bank.
    pub trailing_pad: bool,
    /// Exact consumed byte length of this layer (excluding `trailing_pad`).
    pub consumed_end: usize,
}

impl VvIsoRleLayer {
    /// Exact consumed byte length of this layer (excluding `trailing_pad`).
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Parse and strictly validate an RLE tilemap layer starting at `slice[0]`.
    ///
    /// Every single row `0..height` is decoded and verified to produce exact `width` entries.
    pub fn parse(slice: &[u8]) -> Result<Self> {
        let (width, height, consumed_end) = probe_rle_layer(slice, 0).ok_or(Error::InvalidField {
            what: "VV iso RLE tilemap layer",
            value: slice.len() as u64,
        })?;
        let h = usize::from(height);
        let hdr_end = 4 + h * 4;
        let mut row_offsets = Vec::with_capacity(h);
        for r in 0..h {
            row_offsets.push(u32_at(slice, 4 + r * 4)?);
        }
        let token_bytes = consumed_end - hdr_end;
        let word_count = token_bytes / 2;
        if word_count > MAX_LAYER_TOKENS {
            return Err(Error::InvalidField {
                what: "VV iso RLE layer token word count exceeds cap",
                value: word_count as u64,
            });
        }
        let mut token_words = Vec::with_capacity(word_count);
        for i in 0..word_count {
            token_words.push(u16_at(slice, hdr_end + i * 2)?);
        }
        Ok(Self {
            width,
            height,
            row_offsets,
            token_words,
            trailing_pad: false,
            consumed_end,
        })
    }

    /// Decode all `height` rows into a `height x width` matrix of `u16` metatile indices.
    pub fn decode_rows(&self) -> Result<Vec<Vec<u16>>> {
        let w = usize::from(self.width);
        let h = usize::from(self.height);
        if self.row_offsets.len() != h {
            return Err(Error::InvalidField {
                what: "VV iso RLE layer row_offsets length mismatch",
                value: self.row_offsets.len() as u64,
            });
        }
        let mut rows = Vec::with_capacity(h);
        for &row_off in &self.row_offsets {
            let mut pos = row_off as usize;
            let mut row = Vec::with_capacity(w);
            while row.len() < w {
                let tok = *self.token_words.get(pos).ok_or(Error::Truncated {
                    offset: pos,
                    needed: pos + 1,
                    available: self.token_words.len(),
                })?;
                pos += 1;
                match tok & 0xC000 {
                    0x8000 => {
                        let cnt = usize::from(tok & 0x3FFF);
                        if cnt == 0 || row.len().saturating_add(cnt) > w {
                            return Err(Error::InvalidField {
                                what: "VV iso RLE repeat count",
                                value: cnt as u64,
                            });
                        }
                        let val = *self.token_words.get(pos).ok_or(Error::Truncated {
                            offset: pos,
                            needed: pos + 1,
                            available: self.token_words.len(),
                        })?;
                        pos += 1;
                        row.resize(row.len() + cnt, val);
                    }
                    0xC000 => {
                        let cnt = usize::from(tok & 0x3FFF);
                        if cnt == 0 || row.len().saturating_add(cnt) > w {
                            return Err(Error::InvalidField {
                                what: "VV iso RLE literal run count",
                                value: cnt as u64,
                            });
                        }
                        let end = pos.checked_add(cnt).ok_or(Error::InvalidField {
                            what: "VV iso RLE literal run overflow",
                            value: cnt as u64,
                        })?;
                        let run = self.token_words.get(pos..end).ok_or(Error::Truncated {
                            offset: pos,
                            needed: end,
                            available: self.token_words.len(),
                        })?;
                        row.extend_from_slice(run);
                        pos = end;
                    }
                    _ => {
                        row.push(tok);
                    }
                }
            }
            if row.len() != w {
                return Err(Error::InvalidField {
                    what: "VV iso RLE decoded row width mismatch",
                    value: row.len() as u64,
                });
            }
            rows.push(row);
        }
        Ok(rows)
    }

    /// Serialize this RLE tilemap layer back into its exact original byte representation
    /// (excluding `trailing_pad`).
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let h = usize::from(self.height);
        if self.row_offsets.len() != h {
            return Err(Error::InvalidField {
                what: "VV iso RLE layer row_offsets length mismatch",
                value: self.row_offsets.len() as u64,
            });
        }
        let total = 4usize
            .checked_add(h.checked_mul(4).ok_or(Error::InvalidField {
                what: "VV iso RLE layer header size overflow",
                value: h as u64,
            })?)
            .and_then(|v| v.checked_add(self.token_words.len().checked_mul(2)?))
            .ok_or(Error::InvalidField {
                what: "VV iso RLE layer size overflow",
                value: self.token_words.len() as u64,
            })?;
        let mut out = Vec::with_capacity(total);
        out.extend_from_slice(&self.width.to_le_bytes());
        out.extend_from_slice(&self.height.to_le_bytes());
        for &off in &self.row_offsets {
            out.extend_from_slice(&off.to_le_bytes());
        }
        for &w in &self.token_words {
            out.extend_from_slice(&w.to_le_bytes());
        }
        Ok(out)
    }
}

/// Hybrid 4bpp + 8bpp + optional mini-palette tile bank.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VvIsoTileBank {
    /// Total tiles (`n1`).
    pub n_tiles_total: u16,
    /// 4bpp tiles (`n2`; `0` = Mode A pure 8bpp, `> 0` = Mode B hybrid).
    pub n_tiles_4bpp: u16,
    /// Raw 4bpp tile data (`n2 * 32` bytes).
    pub tiles_4bpp: Vec<u8>,
    /// Raw 8bpp tile data (`(n1 - n2) * 64` bytes).
    pub tiles_8bpp: Vec<u8>,
    /// Mode-B per-4bpp-tile sub-palette indices (`n2` entries; empty in Mode A).
    pub mini_palette_indices: Vec<u16>,
    /// Mode-B 16-byte sub-palettes (`K * 16` bytes where `K = max(idx) + 1`; empty in Mode A).
    pub sub_palettes: Vec<u8>,
    /// Exact consumed byte length of this tile bank.
    pub consumed_end: usize,
}

impl VvIsoTileBank {
    /// Exact consumed byte length of this tile bank.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Number of Mode-B sub-palettes (`K`), or `0` in Mode A.
    #[must_use]
    pub fn sub_palette_count(&self) -> usize {
        self.sub_palettes.len() / SUBPALETTE_BYTES
    }

    /// Parse a tile bank starting at `slice[0]` given `(n_tiles_total, n_tiles_4bpp)`.
    pub fn parse(slice: &[u8], n_tiles_total: u16, n_tiles_4bpp: u16) -> Result<Self> {
        let (consumed_end, k) =
            probe_tile_bank_end(slice, 0, n_tiles_total, n_tiles_4bpp).ok_or(
                Error::InvalidField {
                    what: "VV iso hybrid tile bank",
                    value: u64::from(n_tiles_total),
                },
            )?;
        let n1 = usize::from(n_tiles_total);
        let n2 = usize::from(n_tiles_4bpp);
        let bytes_4bpp = n2 * TILE_4BPP_BYTES;
        let bytes_8bpp = (n1 - n2) * TILE_8BPP_BYTES;

        let tiles_4bpp = slice[..bytes_4bpp].to_vec();
        let tiles_8bpp = slice[bytes_4bpp..bytes_4bpp + bytes_8bpp].to_vec();

        let (mini_palette_indices, sub_palettes) = if n2 == 0 {
            (Vec::new(), Vec::new())
        } else {
            let idx_off = bytes_4bpp + bytes_8bpp;
            let idx_size = align_up_4(n2 * 2);
            let mut idxs = Vec::with_capacity(n2);
            for i in 0..n2 {
                idxs.push(u16_at(slice, idx_off + i * 2)?);
            }
            let subpal_off = idx_off + idx_size;
            let subpals = slice[subpal_off..subpal_off + k * SUBPALETTE_BYTES].to_vec();
            (idxs, subpals)
        };

        Ok(Self {
            n_tiles_total,
            n_tiles_4bpp,
            tiles_4bpp,
            tiles_8bpp,
            mini_palette_indices,
            sub_palettes,
            consumed_end,
        })
    }

    /// Serialize this tile bank back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let n1 = usize::from(self.n_tiles_total);
        let n2 = usize::from(self.n_tiles_4bpp);
        if n1 == 0 || n2 > n1 {
            return Err(Error::InvalidField {
                what: "VV iso tile bank counts",
                value: n1 as u64,
            });
        }
        if self.tiles_4bpp.len() != n2 * TILE_4BPP_BYTES
            || self.tiles_8bpp.len() != (n1 - n2) * TILE_8BPP_BYTES
        {
            return Err(Error::InvalidField {
                what: "VV iso tile bank payload length mismatch",
                value: (self.tiles_4bpp.len() + self.tiles_8bpp.len()) as u64,
            });
        }
        if n2 == 0 {
            if !self.mini_palette_indices.is_empty() || !self.sub_palettes.is_empty() {
                return Err(Error::InvalidField {
                    what: "VV iso Mode-A tile bank must not carry mini-palettes",
                    value: self.mini_palette_indices.len() as u64,
                });
            }
            return Ok(self.tiles_8bpp.clone());
        }
        if self.mini_palette_indices.len() != n2 {
            return Err(Error::InvalidField {
                what: "VV iso Mode-B mini-palette index count mismatch",
                value: self.mini_palette_indices.len() as u64,
            });
        }
        let max_idx = self
            .mini_palette_indices
            .iter()
            .copied()
            .max()
            .unwrap_or(0);
        let k = usize::from(max_idx) + 1;
        if self.sub_palettes.len() != k * SUBPALETTE_BYTES {
            return Err(Error::InvalidField {
                what: "VV iso Mode-B sub-palette length mismatch",
                value: self.sub_palettes.len() as u64,
            });
        }

        let idx_size = align_up_4(n2 * 2);
        let total = self.tiles_4bpp.len() + self.tiles_8bpp.len() + idx_size + self.sub_palettes.len();
        let mut out = Vec::with_capacity(total);
        out.extend_from_slice(&self.tiles_4bpp);
        out.extend_from_slice(&self.tiles_8bpp);
        for &idx in &self.mini_palette_indices {
            out.extend_from_slice(&idx.to_le_bytes());
        }
        if !n2.is_multiple_of(2) {
            out.extend_from_slice(&[0u8; 2]);
        }
        out.extend_from_slice(&self.sub_palettes);
        Ok(out)
    }
}

/// Section ordering of a contiguous Vicarious Visions isometric level bank.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VvIsoBankLayout {
    /// Single-level bank: `Metatiles -> Layers -> Palette -> TileBank`.
    MetatilesFirst,
    /// Shared-tileset multi-level bank: `Palette -> TileBank -> Metatiles -> Layers`.
    TilesFirst,
}

/// Parsed contiguous 5-section Vicarious Visions isometric level bank.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VvIsoLevelBank {
    /// Section order inside the bank.
    pub layout: VvIsoBankLayout,
    /// Metatile table (`4 x u16` per metatile).
    pub metatiles: Vec<[u16; 4]>,
    /// RLE tilemap layers in ROM offset order (`>= 2` layers).
    pub layers: Vec<VvIsoRleLayer>,
    /// 256-color RGB555 palette (`512` bytes).
    pub palette: [u8; PALETTE_BYTES],
    /// Hybrid 4bpp/8bpp/mini-palette tile bank.
    pub tile_bank: VvIsoTileBank,
    /// Exact consumed byte length of the entire contiguous bank.
    pub consumed_end: usize,
}

impl VvIsoLevelBank {
    /// Exact consumed byte length of this level bank.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Serialize this entire 5-section level bank back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        if self.metatiles.is_empty() || self.layers.len() < 2 {
            return Err(Error::InvalidField {
                what: "VV iso level bank requires non-empty metatiles and >= 2 layers",
                value: self.layers.len() as u64,
            });
        }
        let tile_bytes = self.tile_bank.to_bytes()?;
        let mut out = Vec::with_capacity(self.consumed_end);
        match self.layout {
            VvIsoBankLayout::MetatilesFirst => {
                for mt in &self.metatiles {
                    for &w in mt {
                        out.extend_from_slice(&w.to_le_bytes());
                    }
                }
                for layer in &self.layers {
                    out.extend_from_slice(&layer.to_bytes()?);
                    if layer.trailing_pad {
                        out.extend_from_slice(&[0u8; 2]);
                    }
                }
                out.extend_from_slice(&self.palette);
                out.extend_from_slice(&tile_bytes);
            }
            VvIsoBankLayout::TilesFirst => {
                out.extend_from_slice(&self.palette);
                out.extend_from_slice(&tile_bytes);
                for mt in &self.metatiles {
                    for &w in mt {
                        out.extend_from_slice(&w.to_le_bytes());
                    }
                }
                for layer in &self.layers {
                    out.extend_from_slice(&layer.to_bytes()?);
                    if layer.trailing_pad {
                        out.extend_from_slice(&[0u8; 2]);
                    }
                }
            }
        }
        Ok(out)
    }
}

#[inline]
fn va_to_rom_offset(va: u32, rom_len: usize) -> Option<usize> {
    let off = va.checked_sub(ROM_BASE)? as usize;
    (off < rom_len).then_some(off)
}

/// Zero-allocation RLE tilemap layer probe at `rom[start..]`.
///
/// Validates `16 <= w, h <= 1024`, bounds, and that **every single row** decodes to exact `w`.
/// Returns `Some((width, height, layer_end_offset))`.
fn probe_rle_layer(rom: &[u8], start: usize) -> Option<(u16, u16, usize)> {
    let rlen = rom.len();
    if start.checked_add(4)? > rlen {
        return None;
    }
    let w = u16_at(rom, start).ok()?;
    let h = u16_at(rom, start + 2).ok()?;
    if !(MIN_LAYER_DIM..=MAX_LAYER_DIM).contains(&w)
        || !(MIN_LAYER_DIM..=MAX_LAYER_DIM).contains(&h)
    {
        return None;
    }
    let w_usize = usize::from(w);
    let h_usize = usize::from(h);
    let hdr_end = start.checked_add(4)?.checked_add(h_usize.checked_mul(4)?)?;
    if hdr_end > rlen {
        return None;
    }

    let mut max_end = hdr_end;
    for r in 0..h_usize {
        let row_word_off = u32_at(rom, start + 4 + r * 4).ok()? as usize;
        let mut pos = hdr_end.checked_add(row_word_off.checked_mul(2)?)?;
        if pos > rlen {
            return None;
        }
        let mut col = 0usize;
        while col < w_usize {
            if pos.checked_add(2)? > rlen {
                return None;
            }
            let tok = u16_at(rom, pos).ok()?;
            pos += 2;
            match tok & 0xC000 {
                0x8000 => {
                    let cnt = usize::from(tok & 0x3FFF);
                    if cnt == 0 || pos.checked_add(2)? > rlen {
                        return None;
                    }
                    pos += 2;
                    col = col.checked_add(cnt)?;
                }
                0xC000 => {
                    let cnt = usize::from(tok & 0x3FFF);
                    let run_bytes = cnt.checked_mul(2)?;
                    if cnt == 0 || pos.checked_add(run_bytes)? > rlen {
                        return None;
                    }
                    pos += run_bytes;
                    col = col.checked_add(cnt)?;
                }
                _ => {
                    col += 1;
                }
            }
        }
        if col != w_usize {
            return None;
        }
        if pos > max_end {
            max_end = pos;
        }
    }

    if (max_end - hdr_end) / 2 > MAX_LAYER_TOKENS {
        return None;
    }
    Some((w, h, max_end))
}

/// Zero-allocation hybrid tile bank probe at `rom[t_off..]`.
///
/// Returns `Some((tile_bank_end_offset, sub_palette_count_k))`.
fn probe_tile_bank_end(rom: &[u8], t_off: usize, n1: u16, n2: u16) -> Option<(usize, usize)> {
    if n1 == 0 || n1 > MAX_TILE_COUNT || n2 > n1 {
        return None;
    }
    let n1_u = usize::from(n1);
    let n2_u = usize::from(n2);
    if n2_u == 0 {
        let end = t_off.checked_add(n1_u.checked_mul(TILE_8BPP_BYTES)?)?;
        return (end <= rom.len()).then_some((end, 0));
    }
    let bytes_4bpp = n2_u.checked_mul(TILE_4BPP_BYTES)?;
    let bytes_8bpp = (n1_u - n2_u).checked_mul(TILE_8BPP_BYTES)?;
    let idx_off = t_off.checked_add(bytes_4bpp)?.checked_add(bytes_8bpp)?;
    let idx_size = align_up_4(n2_u.checked_mul(2)?);
    let idx_end = idx_off.checked_add(idx_size)?;
    if idx_end > rom.len() {
        return None;
    }
    // Verify 2-byte zero alignment pad when n2 is odd.
    if !n2_u.is_multiple_of(2) && rom[idx_off + n2_u * 2..idx_end] != [0u8, 0u8] {
        return None;
    }
    let mut max_idx = 0u16;
    for i in 0..n2_u {
        let idx = u16_at(rom, idx_off + i * 2).ok()?;
        if idx > max_idx {
            max_idx = idx;
        }
    }
    let k = usize::from(max_idx) + 1;
    if k > n2_u {
        return None;
    }
    let end = idx_end.checked_add(k.checked_mul(SUBPALETTE_BYTES)?)?;
    (end <= rom.len()).then_some((end, k))
}

/// Grouping key identifying a unique contiguous level bank (shared across descriptors
/// in multi-level tileset banks).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct BankGroupKey {
    pal_off: usize,
    tiles_off: usize,
    meta_off: usize,
    n1: u16,
    n2: u16,
    tiles_end: usize,
}

/// Validated contiguous bank geometry derived from one or more descriptors.
#[derive(Debug, Clone)]
struct VerifiedBankGeometry {
    layout: VvIsoBankLayout,
    bank_start: usize,
    bank_end: usize,
    meta_off: usize,
    meta_count: usize,
    pal_off: usize,
    tiles_off: usize,
    n1: u16,
    n2: u16,
    /// Ordered `(layer_start, layer_end, trailing_pad)` tuples.
    layers: Vec<(usize, usize, bool)>,
}

/// Scan `rom` for all verified level descriptors and group them into validated contiguous banks.
fn discover_verified_banks(rom: &[u8]) -> Vec<VerifiedBankGeometry> {
    let rlen = rom.len();
    if rlen < DESCRIPTOR_SIZE + PALETTE_BYTES {
        return Vec::new();
    }

    // Map bank group key -> BTreeMap<layer_start, layer_end>.
    let mut groups: BTreeMap<BankGroupKey, BTreeMap<usize, usize>> = BTreeMap::new();

    let mut off = 0usize;
    while off + DESCRIPTOR_SIZE <= rlen {
        let p_tiles = u32_at(rom, off + 0x08).unwrap_or(0);
        let p_palette = u32_at(rom, off + 0x20).unwrap_or(0);

        // Fast zero-allocation pre-filter: p_palette == p_tiles - 0x200 in GBA ROM range.
        if p_tiles >= ROM_BASE + PALETTE_BYTES as u32 && p_palette == p_tiles - PALETTE_BYTES as u32
        {
            if let Some(tiles_off) = va_to_rom_offset(p_tiles, rlen) {
                let n1 = u16_at(rom, off + 0x04).unwrap_or(0);
                let n2 = u16_at(rom, off + 0x06).unwrap_or(0);
                let p_meta = u32_at(rom, off + 0x0C).unwrap_or(0);
                let p_l1 = u32_at(rom, off + 0x10).unwrap_or(0);
                let p_l2 = u32_at(rom, off + 0x14).unwrap_or(0);
                let p_l3 = u32_at(rom, off + 0x18).unwrap_or(0);
                let p_l4 = u32_at(rom, off + 0x1C).unwrap_or(0);

                if n1 > 0
                    && n1 <= MAX_TILE_COUNT
                    && n2 <= n1
                    && (p_l3 == 0 || va_to_rom_offset(p_l3, rlen).is_some())
                    && (p_l4 == 0 || va_to_rom_offset(p_l4, rlen).is_some())
                {
                    if let (Some(meta_off), Some(l1_off), Some(l2_off)) = (
                        va_to_rom_offset(p_meta, rlen),
                        va_to_rom_offset(p_l1, rlen),
                        va_to_rom_offset(p_l2, rlen),
                    ) {
                        if let (Some((_, _, l1_end)), Some((_, _, l2_end))) =
                            (probe_rle_layer(rom, l1_off), probe_rle_layer(rom, l2_off))
                        {
                            let l3_opt = if p_l3 == 0 {
                                Some(None)
                            } else {
                                let l3_off = va_to_rom_offset(p_l3, rlen).unwrap();
                                probe_rle_layer(rom, l3_off).map(|(_, _, end)| Some((l3_off, end)))
                            };
                            let l4_opt = if p_l4 == 0 {
                                Some(None)
                            } else {
                                let l4_off = va_to_rom_offset(p_l4, rlen).unwrap();
                                probe_rle_layer(rom, l4_off).map(|(_, _, end)| Some((l4_off, end)))
                            };
                            if let (Some(l3_res), Some(l4_res)) = (l3_opt, l4_opt) {
                                if let Some((tiles_end, _)) =
                                    probe_tile_bank_end(rom, tiles_off, n1, n2)
                                {
                                    let key = BankGroupKey {
                                        pal_off: tiles_off - PALETTE_BYTES,
                                        tiles_off,
                                        meta_off,
                                        n1,
                                        n2,
                                        tiles_end,
                                    };
                                    let layer_map = groups.entry(key).or_default();
                                    layer_map.insert(l1_off, l1_end);
                                    layer_map.insert(l2_off, l2_end);
                                    if let Some((o, e)) = l3_res {
                                        layer_map.insert(o, e);
                                    }
                                    if let Some((o, e)) = l4_res {
                                        layer_map.insert(o, e);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        off += 4;
    }

    let mut verified = Vec::new();
    for (key, layer_map) in groups {
        if layer_map.len() < 2 {
            continue;
        }
        let sorted_layers: Vec<(usize, usize)> = layer_map.into_iter().collect();
        let first_layer_off = sorted_layers[0].0;
        let last_layer_end = sorted_layers[sorted_layers.len() - 1].1;

        // Metatiles must immediately precede the first layer and be a non-empty multiple of 8 bytes.
        if key.meta_off >= first_layer_off {
            continue;
        }
        let meta_len = first_layer_off - key.meta_off;
        if meta_len == 0
            || !meta_len.is_multiple_of(METATILE_BYTES)
            || meta_len / METATILE_BYTES > MAX_METATILE_COUNT
        {
            continue;
        }
        let meta_count = meta_len / METATILE_BYTES;

        // Verify strict 4-byte-aligned zero-padded contiguity between consecutive layers.
        let mut layer_entries = Vec::with_capacity(sorted_layers.len());
        let mut layers_ok = true;
        for i in 0..sorted_layers.len() {
            let (ls, le) = sorted_layers[i];
            let trailing_pad = if i + 1 < sorted_layers.len() {
                let next_s = sorted_layers[i + 1].0;
                if next_s < le {
                    layers_ok = false;
                    break;
                }
                let gap = next_s - le;
                if gap == 0 {
                    false
                } else if gap == 2 && rom[le..next_s] == [0u8, 0u8] {
                    true
                } else {
                    layers_ok = false;
                    break;
                }
            } else {
                false
            };
            layer_entries.push((ls, le, trailing_pad));
        }
        if !layers_ok {
            continue;
        }

        // Determine and validate section layout.
        if key.meta_off < key.pal_off {
            // MetatilesFirst: M -> Layers -> Palette -> TileBank
            if last_layer_end > key.pal_off {
                continue;
            }
            let tail_gap = key.pal_off - last_layer_end;
            if tail_gap == 2 && rom[last_layer_end..key.pal_off] == [0u8, 0u8] {
                if let Some(last) = layer_entries.last_mut() {
                    last.2 = true;
                }
            } else if tail_gap != 0 {
                continue;
            }
            verified.push(VerifiedBankGeometry {
                layout: VvIsoBankLayout::MetatilesFirst,
                bank_start: key.meta_off,
                bank_end: key.tiles_end,
                meta_off: key.meta_off,
                meta_count,
                pal_off: key.pal_off,
                tiles_off: key.tiles_off,
                n1: key.n1,
                n2: key.n2,
                layers: layer_entries,
            });
        } else if key.tiles_end == key.meta_off {
            // TilesFirst (shared-tileset multi-level bank): Palette -> TileBank -> M -> Layers
            verified.push(VerifiedBankGeometry {
                layout: VvIsoBankLayout::TilesFirst,
                bank_start: key.pal_off,
                bank_end: last_layer_end,
                meta_off: key.meta_off,
                meta_count,
                pal_off: key.pal_off,
                tiles_off: key.tiles_off,
                n1: key.n1,
                n2: key.n2,
                layers: layer_entries,
            });
        }
    }

    // Sort by (bank_start, Reverse(size)) and reject any overlapping banks defensively.
    verified.sort_by(|a, b| {
        a.bank_start
            .cmp(&b.bank_start)
            .then_with(|| (b.bank_end - b.bank_start).cmp(&(a.bank_end - a.bank_start)))
    });
    let mut non_overlapping: Vec<VerifiedBankGeometry> = Vec::with_capacity(verified.len());
    for bank in verified {
        if let Some(prev) = non_overlapping.last() {
            if bank.bank_start < prev.bank_end {
                continue;
            }
        }
        non_overlapping.push(bank);
    }
    non_overlapping
}

fn parse_from_geometry(rom: &[u8], geom: &VerifiedBankGeometry) -> Result<VvIsoLevelBank> {
    let mut metatiles = Vec::with_capacity(geom.meta_count);
    for i in 0..geom.meta_count {
        let base = geom.meta_off + i * METATILE_BYTES;
        metatiles.push([
            u16_at(rom, base)?,
            u16_at(rom, base + 2)?,
            u16_at(rom, base + 4)?,
            u16_at(rom, base + 6)?,
        ]);
    }

    let mut layers = Vec::with_capacity(geom.layers.len());
    for &(ls, le, trailing_pad) in &geom.layers {
        let mut layer = VvIsoRleLayer::parse(&rom[ls..le])?;
        layer.trailing_pad = trailing_pad;
        layers.push(layer);
    }

    let mut palette = [0u8; PALETTE_BYTES];
    palette.copy_from_slice(&rom[geom.pal_off..geom.pal_off + PALETTE_BYTES]);

    let tile_bank = VvIsoTileBank::parse(&rom[geom.tiles_off..], geom.n1, geom.n2)?;

    Ok(VvIsoLevelBank {
        layout: geom.layout,
        metatiles,
        layers,
        palette,
        tile_bank,
        consumed_end: geom.bank_end - geom.bank_start,
    })
}

/// Parse a verified Vicarious Visions isometric level bank located at `bank_offset` inside `rom`.
pub fn parse_at(rom: &[u8], bank_offset: usize) -> Result<VvIsoLevelBank> {
    let banks = discover_verified_banks(rom);
    let geom = banks
        .iter()
        .find(|b| b.bank_start == bank_offset)
        .ok_or(Error::InvalidField {
            what: "VV iso level bank not found at ROM offset",
            value: bank_offset as u64,
        })?;
    parse_from_geometry(rom, geom)
}

/// Validate a Vicarious Visions isometric level bank at `bank_offset` in `rom`, verifying
/// structural parsing, exact size match, and byte-identical `parse -> to_bytes` round-trip.
pub fn validate_in_rom(rom: &[u8], bank_offset: usize, expected_size: usize) -> Result<()> {
    let bank = parse_at(rom, bank_offset)?;
    if bank.consumed_end() != expected_size {
        return Err(Error::InvalidField {
            what: "VV iso level bank consumed_end mismatch",
            value: bank.consumed_end() as u64,
        });
    }
    let repacked = bank.to_bytes()?;
    let end = bank_offset
        .checked_add(expected_size)
        .ok_or(Error::InvalidField {
            what: "VV iso level bank end overflow",
            value: bank_offset as u64,
        })?;
    let original = rom.get(bank_offset..end).ok_or(Error::Truncated {
        offset: bank_offset,
        needed: end,
        available: rom.len(),
    })?;
    if repacked != original {
        return Err(Error::InvalidField {
            what: "VV iso level bank round-trip byte mismatch",
            value: bank_offset as u64,
        });
    }
    Ok(())
}

/// Scan a GBA ROM image for verified Vicarious Visions RLE isometric level banks.
#[must_use]
pub fn scan_vv_iso_levels(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    discover_verified_banks(rom)
        .into_iter()
        .map(|bank| DetectedFormatExtent {
            format_id: FORMAT_ID_VV_ISO_LEVEL,
            subkind: match bank.layout {
                VvIsoBankLayout::MetatilesFirst => "vv-iso-level",
                VvIsoBankLayout::TilesFirst => "vv-iso-level-shared",
            },
            offset: bank.bank_start,
            size: bank.bank_end - bank.bank_start,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Encode a rectangular `height x width` tilemap into a valid RLE layer.
    fn encode_rle_layer(rows: &[Vec<u16>]) -> Vec<u8> {
        let h = rows.len() as u16;
        let w = rows[0].len() as u16;
        let mut row_offsets = Vec::with_capacity(rows.len());
        let mut tokens: Vec<u16> = Vec::new();
        for (r_idx, row) in rows.iter().enumerate() {
            row_offsets.push(tokens.len() as u32);
            if r_idx % 3 == 0 {
                // Repeat run (0x8000 | count)
                tokens.push(0x8000 | w);
                tokens.push(row[0]);
            } else if r_idx % 3 == 1 {
                // Literal run (0xC000 | count)
                tokens.push(0xC000 | w);
                tokens.extend_from_slice(row);
            } else {
                // Mix of single literals and short repeat run
                tokens.push(row[0]);
                tokens.push(0x8000 | (w - 1));
                tokens.push(row[1]);
            }
        }
        let mut out = Vec::new();
        out.extend_from_slice(&w.to_le_bytes());
        out.extend_from_slice(&h.to_le_bytes());
        for off in row_offsets {
            out.extend_from_slice(&off.to_le_bytes());
        }
        for tok in tokens {
            out.extend_from_slice(&tok.to_le_bytes());
        }
        out
    }

    fn sample_rows(w: usize, h: usize, seed: u16) -> Vec<Vec<u16>> {
        (0..h)
            .map(|r| {
                let val = seed.wrapping_add((r as u16) & 0x3F);
                vec![val; w]
            })
            .collect()
    }

    #[test]
    fn roundtrip_synthetic_mode_a_single_level_bank() {
        let mut rom = vec![0xFFu8; 0x200];
        let desc_off = 0x100usize;

        let meta_off = rom.len();
        for i in 0..8u16 {
            for j in 0..4u16 {
                rom.extend_from_slice(&(i * 4 + j).to_le_bytes());
            }
        }
        let l1_off = rom.len();
        let l1_rows = sample_rows(16, 16, 0x0010);
        let l1_bytes = encode_rle_layer(&l1_rows);
        rom.extend_from_slice(&l1_bytes);
        while !rom.len().is_multiple_of(4) {
            rom.push(0);
        }

        let l2_off = rom.len();
        let l2_rows = sample_rows(16, 16, 0x0040);
        let l2_bytes = encode_rle_layer(&l2_rows);
        rom.extend_from_slice(&l2_bytes);
        while !rom.len().is_multiple_of(4) {
            rom.push(0);
        }

        let pal_off = rom.len();
        for i in 0..256u16 {
            rom.extend_from_slice(&(i * 7).to_le_bytes());
        }
        let tiles_off = rom.len();
        let n1 = 12u16;
        let n2 = 0u16;
        rom.extend_from_slice(&vec![0x5Au8; usize::from(n1) * TILE_8BPP_BYTES]);
        let bank_end = rom.len();
        rom.extend_from_slice(&[0xFFu8; 0x80]);

        let desc = VvIsoLevelDescriptor {
            map_w: 32,
            map_h: 32,
            n_tiles_total: n1,
            n_tiles_4bpp: n2,
            p_tiles: ROM_BASE + tiles_off as u32,
            p_metatiles: ROM_BASE + meta_off as u32,
            p_layer1: ROM_BASE + l1_off as u32,
            p_layer2: ROM_BASE + l2_off as u32,
            p_layer3: 0,
            p_layer4: 0,
            p_palette: ROM_BASE + pal_off as u32,
        };
        rom[desc_off..desc_off + DESCRIPTOR_SIZE].copy_from_slice(&desc.to_bytes());
        assert_eq!(
            VvIsoLevelDescriptor::parse(&rom[desc_off..desc_off + DESCRIPTOR_SIZE]).unwrap(),
            desc
        );

        let found = scan_vv_iso_levels(&rom);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].format_id, FORMAT_ID_VV_ISO_LEVEL);
        assert_eq!(found[0].subkind, "vv-iso-level");
        assert_eq!(found[0].offset, meta_off);
        assert_eq!(found[0].size, bank_end - meta_off);

        let bank = parse_at(&rom, meta_off).expect("parse Mode-A bank");
        assert_eq!(bank.layout, VvIsoBankLayout::MetatilesFirst);
        assert_eq!(bank.metatiles.len(), 8);
        assert_eq!(bank.layers.len(), 2);
        assert_eq!(bank.layers[0].decode_rows().unwrap(), l1_rows);
        assert_eq!(bank.layers[1].decode_rows().unwrap(), l2_rows);
        assert_eq!(bank.tile_bank.sub_palette_count(), 0);
        assert_eq!(bank.to_bytes().unwrap(), rom[meta_off..bank_end]);
        assert!(validate_in_rom(&rom, meta_off, bank_end - meta_off).is_ok());
    }

    #[test]
    fn roundtrip_synthetic_mode_b_with_odd_n2_and_three_layers() {
        let mut rom = vec![0xFFu8; 0x200];
        let desc_off = 0x100usize;

        let meta_off = rom.len();
        rom.extend_from_slice(&[0x11u8; 10 * METATILE_BYTES]);

        let l1_off = rom.len();
        let l1_bytes = encode_rle_layer(&sample_rows(17, 16, 1));
        rom.extend_from_slice(&l1_bytes);
        while !rom.len().is_multiple_of(4) {
            rom.push(0);
        }

        let l2_off = rom.len();
        let l2_bytes = encode_rle_layer(&sample_rows(17, 16, 2));
        rom.extend_from_slice(&l2_bytes);
        while !rom.len().is_multiple_of(4) {
            rom.push(0);
        }

        let l3_off = rom.len();
        let l3_bytes = encode_rle_layer(&sample_rows(17, 16, 3));
        rom.extend_from_slice(&l3_bytes);
        while !rom.len().is_multiple_of(4) {
            rom.push(0);
        }

        let pal_off = rom.len();
        rom.extend_from_slice(&[0x22u8; PALETTE_BYTES]);

        let tiles_off = rom.len();
        let n1 = 9u16;
        let n2 = 5u16; // odd n2 -> triggers 2-byte zero pad after mini-palette indices
        rom.extend_from_slice(&vec![0x44u8; usize::from(n2) * TILE_4BPP_BYTES]);
        rom.extend_from_slice(&vec![0x88u8; usize::from(n1 - n2) * TILE_8BPP_BYTES]);
        for idx in [0u16, 1, 2, 1, 0] {
            rom.extend_from_slice(&idx.to_le_bytes());
        }
        rom.extend_from_slice(&[0u8, 0u8]); // align4 pad
        rom.extend_from_slice(&[0x33u8; 3 * SUBPALETTE_BYTES]); // K = max(idx) + 1 = 3
        let bank_end = rom.len();

        let desc = VvIsoLevelDescriptor {
            map_w: 34,
            map_h: 32,
            n_tiles_total: n1,
            n_tiles_4bpp: n2,
            p_tiles: ROM_BASE + tiles_off as u32,
            p_metatiles: ROM_BASE + meta_off as u32,
            p_layer1: ROM_BASE + l1_off as u32,
            p_layer2: ROM_BASE + l2_off as u32,
            p_layer3: ROM_BASE + l3_off as u32,
            p_layer4: 0,
            p_palette: ROM_BASE + pal_off as u32,
        };
        rom[desc_off..desc_off + DESCRIPTOR_SIZE].copy_from_slice(&desc.to_bytes());

        let found = scan_vv_iso_levels(&rom);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].offset, meta_off);
        assert_eq!(found[0].size, bank_end - meta_off);

        let bank = parse_at(&rom, meta_off).expect("parse Mode-B bank");
        assert_eq!(bank.layers.len(), 3);
        assert_eq!(bank.tile_bank.sub_palette_count(), 3);
        assert_eq!(bank.to_bytes().unwrap(), rom[meta_off..bank_end]);
        assert!(validate_in_rom(&rom, meta_off, bank_end - meta_off).is_ok());
    }

    #[test]
    fn roundtrip_synthetic_tiles_first_shared_bank() {
        let mut rom = vec![0xFFu8; 0x200];
        let desc1_off = 0x100usize;
        let desc2_off = 0x140usize;

        let pal_off = rom.len();
        rom.extend_from_slice(&[0x77u8; PALETTE_BYTES]);
        let tiles_off = rom.len();
        let n1 = 6u16;
        let n2 = 4u16;
        rom.extend_from_slice(&vec![0x41u8; usize::from(n2) * TILE_4BPP_BYTES]);
        rom.extend_from_slice(&vec![0x82u8; usize::from(n1 - n2) * TILE_8BPP_BYTES]);
        for idx in [0u16, 1, 0, 1] {
            rom.extend_from_slice(&idx.to_le_bytes());
        }
        rom.extend_from_slice(&[0x99u8; 2 * SUBPALETTE_BYTES]);

        let meta_off = rom.len();
        rom.extend_from_slice(&[0x12u8; 6 * METATILE_BYTES]);

        let l1a_off = rom.len();
        rom.extend_from_slice(&encode_rle_layer(&sample_rows(16, 16, 10)));
        while !rom.len().is_multiple_of(4) {
            rom.push(0);
        }
        let l2a_off = rom.len();
        rom.extend_from_slice(&encode_rle_layer(&sample_rows(16, 16, 20)));
        while !rom.len().is_multiple_of(4) {
            rom.push(0);
        }
        let l1b_off = rom.len();
        rom.extend_from_slice(&encode_rle_layer(&sample_rows(18, 16, 30)));
        while !rom.len().is_multiple_of(4) {
            rom.push(0);
        }
        let l2b_off = rom.len();
        rom.extend_from_slice(&encode_rle_layer(&sample_rows(18, 16, 40)));
        let bank_end = rom.len();

        let d1 = VvIsoLevelDescriptor {
            map_w: 32,
            map_h: 32,
            n_tiles_total: n1,
            n_tiles_4bpp: n2,
            p_tiles: ROM_BASE + tiles_off as u32,
            p_metatiles: ROM_BASE + meta_off as u32,
            p_layer1: ROM_BASE + l1a_off as u32,
            p_layer2: ROM_BASE + l2a_off as u32,
            p_layer3: 0,
            p_layer4: 0,
            p_palette: ROM_BASE + pal_off as u32,
        };
        let d2 = VvIsoLevelDescriptor {
            map_w: 36,
            map_h: 32,
            p_layer1: ROM_BASE + l1b_off as u32,
            p_layer2: ROM_BASE + l2b_off as u32,
            ..d1
        };
        rom[desc1_off..desc1_off + DESCRIPTOR_SIZE].copy_from_slice(&d1.to_bytes());
        rom[desc2_off..desc2_off + DESCRIPTOR_SIZE].copy_from_slice(&d2.to_bytes());

        let found = scan_vv_iso_levels(&rom);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].subkind, "vv-iso-level-shared");
        assert_eq!(found[0].offset, pal_off);
        assert_eq!(found[0].size, bank_end - pal_off);

        let bank = parse_at(&rom, pal_off).expect("parse shared TilesFirst bank");
        assert_eq!(bank.layout, VvIsoBankLayout::TilesFirst);
        assert_eq!(bank.layers.len(), 4);
        assert_eq!(bank.to_bytes().unwrap(), rom[pal_off..bank_end]);
        assert!(validate_in_rom(&rom, pal_off, bank_end - pal_off).is_ok());
    }

    #[test]
    fn rejects_untrusted_and_malformed_inputs() {
        // Empty / truncated inputs
        assert!(VvIsoLevelDescriptor::parse(&[]).is_err());
        assert!(VvIsoRleLayer::parse(&[]).is_err());
        assert!(VvIsoRleLayer::parse(&[0u8; 32]).is_err());
        assert!(VvIsoTileBank::parse(&[], 1, 0).is_err());
        assert!(scan_vv_iso_levels(&[]).is_empty());
        assert!(scan_vv_iso_levels(&vec![0u8; 4096]).is_empty());

        // Dimensions below MIN_LAYER_DIM (15x16) or above MAX_LAYER_DIM (1025x16)
        let small = encode_rle_layer(&sample_rows(15, 16, 1));
        assert!(VvIsoRleLayer::parse(&small).is_err());

        // Row width overflow (repeat token expands past width)
        let mut bad_row = Vec::new();
        bad_row.extend_from_slice(&16u16.to_le_bytes());
        bad_row.extend_from_slice(&16u16.to_le_bytes());
        for _ in 0..16 {
            bad_row.extend_from_slice(&0u32.to_le_bytes());
        }
        bad_row.extend_from_slice(&(0x8000u16 | 17).to_le_bytes()); // 17 != 16
        bad_row.extend_from_slice(&0x0001u16.to_le_bytes());
        assert!(VvIsoRleLayer::parse(&bad_row).is_err());

        // Zero-count RLE token (0x8000 or 0xC000)
        let mut zero_cnt = Vec::new();
        zero_cnt.extend_from_slice(&16u16.to_le_bytes());
        zero_cnt.extend_from_slice(&16u16.to_le_bytes());
        for _ in 0..16 {
            zero_cnt.extend_from_slice(&0u32.to_le_bytes());
        }
        zero_cnt.extend_from_slice(&0x8000u16.to_le_bytes());
        zero_cnt.extend_from_slice(&0x0001u16.to_le_bytes());
        assert!(VvIsoRleLayer::parse(&zero_cnt).is_err());

        // Mode B with K > n2 rejected
        let mut bad_tb = vec![0u8; 2 * TILE_4BPP_BYTES];
        bad_tb.extend_from_slice(&5u16.to_le_bytes()); // max_idx=5 -> K=6 > n2=2
        bad_tb.extend_from_slice(&0u16.to_le_bytes());
        bad_tb.extend_from_slice(&[0u8; 6 * SUBPALETTE_BYTES]);
        assert!(VvIsoTileBank::parse(&bad_tb, 2, 2).is_err());
    }
}
