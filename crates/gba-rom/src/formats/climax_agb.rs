//! Climax Studios `AGB!` / `AGB*` 8bpp OAM meta-sprite and column-span RLE billboard parser,
//! symmetric writer, and ROM scanner (`studio.climax-agb`).
//!
//! Two container variants share the 4-byte `AGB!` / `AGB*` magic prefix:
//!
//! 1. **OAM Meta-Sprite (`AGB!` raw 8bpp / `AGB*` BIOS RLE `0x30`, 4-byte aligned)**:
//!    - `+0x00`: magic (`b"AGB!"` or `b"AGB*"`).
//!    - `+0x04`: `num_oam: u16 LE` (`1..=64`).
//!    - `+0x06`: `num_tiles: u16 LE` (`1..=512`).
//!    - `+0x08..+0x0C`: `bbox: [i8; 4]`.
//!    - `+0x0C..+0x1C`: `hitboxes: [i8; 16]`.
//!    - `+0x1C`: `num_oam × 8`-byte OAM descriptors (`attr0: u16`, `attr1: u16`,
//!      `tile_idx: u16`, `width: u8`, `height: u8`) where `width, height in {8, 16, 32, 64}`
//!      and `tile_idx + (width / 8) * (height / 8) <= num_tiles`.
//!    - Tile payload:
//!      - `AGB!`: raw `num_tiles * 64` 8bpp tile bytes.
//!      - `AGB*`: GBA BIOS RLE (`0x30`) stream decoding to exact `num_tiles * 64` bytes,
//!        padded to 4-byte alignment.
//!
//! 2. **Column-Span RLE Billboard (`AGB*`, 2-byte aligned)**:
//!    - `+0x00`: magic (`b"AGB*"`).
//!    - `+0x04..+0x1C`: 24-byte header metadata preserved verbatim.
//!    - `+0x1C`: `width: u16 LE` (`1..=256`).
//!    - `+0x1E`: `height: u16 LE` (`1..=256`).
//!    - `+0x20`: `col_offsets: [u16 LE; width]` starting at `0`, monotonically non-decreasing.
//!    - `+0x20 + width * 2`: column-span RLE streams where each command byte `b` is either:
//!      - `b & 0x80 != 0`: skip `(b & 0x7F)` transparent (`0`) pixels (`count > 0`).
//!      - `b & 0x80 == 0`: emit `b` literal opaque 8bpp palette indices (`count > 0`).
//!
//!      Each column sums to exact `height` pixels.

use formatkit_core::{u16_at, Error, Result};
use gba_compress::{decode_rle, encode_rle};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_CLIMAX_AGB};

/// Magic tag for uncompressed 8bpp OAM meta-sprites.
pub const MAGIC_AGB_RAW: &[u8; 4] = b"AGB!";
/// Magic tag for BIOS-RLE OAM meta-sprites and column-span RLE billboards.
pub const MAGIC_AGB_COMP: &[u8; 4] = b"AGB*";

const OAM_HEADER_LEN: usize = 0x1C;
const OAM_ENTRY_LEN: usize = 8;
const MAX_OAM_ENTRIES: usize = 64;
const MAX_OAM_TILES: usize = 512;
const TILE_8BPP_BYTES: usize = 64;
const BILLBOARD_HEADER_LEN: usize = 0x20;
const MAX_BILLBOARD_DIM: usize = 256;

/// One 8-byte OAM descriptor inside a Climax `AGB!` / `AGB*` meta-sprite.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClimaxOamEntry {
    /// Raw GBA OAM attribute 0 word.
    pub attr0: u16,
    /// Raw GBA OAM attribute 1 word.
    pub attr1: u16,
    /// Starting 8bpp tile index inside the meta-sprite's tile bank.
    pub tile_idx: u16,
    /// Sprite width in pixels (`8`, `16`, `32`, or `64`).
    pub width: u8,
    /// Sprite height in pixels (`8`, `16`, `32`, or `64`).
    pub height: u8,
}

impl ClimaxOamEntry {
    /// Number of 8x8 tiles referenced by this OAM descriptor.
    #[must_use]
    pub const fn tile_count(self) -> usize {
        (self.width as usize / 8) * (self.height as usize / 8)
    }
}

/// Parsed Climax `AGB!` / `AGB*` 8bpp OAM meta-sprite.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClimaxOamSprite {
    /// `true` for `AGB*` (BIOS RLE `0x30` tile payload), `false` for `AGB!` (raw 8bpp tiles).
    pub compressed: bool,
    /// Number of 8bpp tiles (`1..=512`).
    pub num_tiles: u16,
    /// Signed 4-byte bounding box (`+0x08..+0x0C`).
    pub bbox: [i8; 4],
    /// Signed 16-byte hitbox array (`+0x0C..+0x1C`).
    pub hitboxes: [i8; 16],
    /// Parsed OAM descriptors.
    pub oam_entries: Vec<ClimaxOamEntry>,
    /// Raw tile payload bytes (raw `num_tiles * 64` bytes for `AGB!`, or exact BIOS RLE stream
    /// bytes excluding trailing alignment pad for `AGB*`).
    pub tile_payload: Vec<u8>,
    /// Trailing alignment padding bytes (`0..=3` bytes) preserved for byte-identical repacking.
    pub trailing_pad: Vec<u8>,
    /// Exact consumed byte length of this container.
    pub consumed_end: usize,
}

impl ClimaxOamSprite {
    /// Decode the 8bpp tile data (`num_tiles * 64` bytes).
    pub fn decode_tiles(&self) -> Result<Vec<u8>> {
        let expected = usize::from(self.num_tiles) * TILE_8BPP_BYTES;
        if !self.compressed {
            if self.tile_payload.len() != expected {
                return Err(Error::InvalidField {
                    what: "Climax AGB! raw tile byte count mismatch",
                    value: self.tile_payload.len() as u64,
                });
            }
            return Ok(self.tile_payload.clone());
        }
        let outcome = decode_rle(&self.tile_payload, expected)?;
        if outcome.bytes.len() != expected {
            return Err(Error::InvalidField {
                what: "Climax AGB* RLE decoded length mismatch",
                value: outcome.bytes.len() as u64,
            });
        }
        Ok(outcome.bytes)
    }

    /// Re-encode raw 8bpp tiles into this sprite's compressed (`AGB*`) or raw (`AGB!`) payload.
    pub fn set_tiles(&mut self, raw_tiles: &[u8], compressed: bool) -> Result<()> {
        let expected = usize::from(self.num_tiles) * TILE_8BPP_BYTES;
        if raw_tiles.len() != expected {
            return Err(Error::InvalidField {
                what: "Climax OAM tile byte length mismatch",
                value: raw_tiles.len() as u64,
            });
        }
        self.compressed = compressed;
        if compressed {
            let encoded = encode_rle(raw_tiles)?;
            let base = OAM_HEADER_LEN + self.oam_entries.len() * OAM_ENTRY_LEN + encoded.len();
            let padded = align_up_4(base);
            self.tile_payload = encoded;
            self.trailing_pad = vec![0u8; padded - base];
            self.consumed_end = padded;
        } else {
            self.tile_payload = raw_tiles.to_vec();
            self.trailing_pad.clear();
            self.consumed_end =
                OAM_HEADER_LEN + self.oam_entries.len() * OAM_ENTRY_LEN + raw_tiles.len();
        }
        Ok(())
    }

    /// Serialize this OAM meta-sprite back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        if self.oam_entries.is_empty() || self.oam_entries.len() > MAX_OAM_ENTRIES {
            return Err(Error::InvalidField {
                what: "Climax OAM entry count",
                value: self.oam_entries.len() as u64,
            });
        }
        let mut out = Vec::with_capacity(self.consumed_end);
        out.extend_from_slice(if self.compressed {
            MAGIC_AGB_COMP
        } else {
            MAGIC_AGB_RAW
        });
        out.extend_from_slice(&(self.oam_entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&self.num_tiles.to_le_bytes());
        for &b in &self.bbox {
            out.push(b as u8);
        }
        for &b in &self.hitboxes {
            out.push(b as u8);
        }
        for entry in &self.oam_entries {
            out.extend_from_slice(&entry.attr0.to_le_bytes());
            out.extend_from_slice(&entry.attr1.to_le_bytes());
            out.extend_from_slice(&entry.tile_idx.to_le_bytes());
            out.push(entry.width);
            out.push(entry.height);
        }
        out.extend_from_slice(&self.tile_payload);
        out.extend_from_slice(&self.trailing_pad);
        Ok(out)
    }
}

/// Parsed Climax `AGB*` column-span RLE billboard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClimaxBillboard {
    /// Raw 24-byte header bytes (`+0x04..+0x1C`) preserved verbatim for byte-identical repacking.
    pub raw_header: [u8; 24],
    /// Billboard width in pixels (`1..=256`).
    pub width: u16,
    /// Billboard height in pixels (`1..=256`).
    pub height: u16,
    /// Per-column byte offsets into `column_data` (length == `width`, starting at `0`).
    pub col_offsets: Vec<u16>,
    /// Raw concatenated column-span RLE stream data.
    pub column_data: Vec<u8>,
    /// Exact consumed byte length of this billboard.
    pub consumed_end: usize,
}

impl ClimaxBillboard {
    /// Decode the column-span RLE billboard into a row-major `width * height` 8bpp pixel buffer.
    pub fn decode_pixels(&self) -> Result<Vec<u8>> {
        let w = usize::from(self.width);
        let h = usize::from(self.height);
        if !(1..=MAX_BILLBOARD_DIM).contains(&w)
            || !(1..=MAX_BILLBOARD_DIM).contains(&h)
            || self.col_offsets.len() != w
        {
            return Err(Error::InvalidField {
                what: "Climax billboard dimensions or column table",
                value: self.col_offsets.len() as u64,
            });
        }
        let mut pixels = vec![0u8; w * h];
        for (x, &col_off) in self.col_offsets.iter().enumerate() {
            let mut cur = usize::from(col_off);
            let mut y = 0usize;
            while y < h {
                let cmd = *self.column_data.get(cur).ok_or(Error::Truncated {
                    offset: cur,
                    needed: 1,
                    available: self.column_data.len().saturating_sub(cur),
                })?;
                cur += 1;
                if (cmd & 0x80) != 0 {
                    let count = usize::from(cmd & 0x7F);
                    if count == 0 || y + count > h {
                        return Err(Error::InvalidField {
                            what: "Climax billboard transparent run overflow",
                            value: count as u64,
                        });
                    }
                    y += count;
                } else {
                    let count = usize::from(cmd);
                    if count == 0 || y + count > h {
                        return Err(Error::InvalidField {
                            what: "Climax billboard literal run overflow",
                            value: count as u64,
                        });
                    }
                    let lit = self.column_data.get(cur..cur + count).ok_or(Error::Truncated {
                        offset: cur,
                        needed: count,
                        available: self.column_data.len().saturating_sub(cur),
                    })?;
                    for (dy, &px) in lit.iter().enumerate() {
                        pixels[(y + dy) * w + x] = px;
                    }
                    cur += count;
                    y += count;
                }
            }
        }
        Ok(pixels)
    }

    /// Encode a row-major `width * height` 8bpp pixel buffer (index `0` = transparent) into a
    /// [`ClimaxBillboard`].
    pub fn encode_from_pixels(
        raw_header: [u8; 24],
        width: u16,
        height: u16,
        pixels: &[u8],
    ) -> Result<Self> {
        let w = usize::from(width);
        let h = usize::from(height);
        if !(1..=MAX_BILLBOARD_DIM).contains(&w) || !(1..=MAX_BILLBOARD_DIM).contains(&h) {
            return Err(Error::InvalidField {
                what: "Climax billboard dimensions",
                value: ((w as u64) << 16) | (h as u64),
            });
        }
        if pixels.len() != w * h {
            return Err(Error::InvalidField {
                what: "Climax billboard pixel buffer length",
                value: pixels.len() as u64,
            });
        }
        let mut col_offsets = Vec::with_capacity(w);
        let mut column_data = Vec::new();
        for x in 0..w {
            let off = u16::try_from(column_data.len()).map_err(|_| Error::InvalidField {
                what: "Climax billboard column offset overflow",
                value: column_data.len() as u64,
            })?;
            col_offsets.push(off);
            let mut y = 0usize;
            while y < h {
                if pixels[y * w + x] == 0 {
                    let mut run = 0usize;
                    while y + run < h && run < 127 && pixels[(y + run) * w + x] == 0 {
                        run += 1;
                    }
                    column_data.push(0x80 | (run as u8));
                    y += run;
                } else {
                    let mut run = 0usize;
                    while y + run < h && run < 127 && pixels[(y + run) * w + x] != 0 {
                        run += 1;
                    }
                    column_data.push(run as u8);
                    for dy in 0..run {
                        column_data.push(pixels[(y + dy) * w + x]);
                    }
                    y += run;
                }
            }
        }
        let consumed_end = BILLBOARD_HEADER_LEN + w * 2 + column_data.len();
        Ok(Self {
            raw_header,
            width,
            height,
            col_offsets,
            column_data,
            consumed_end,
        })
    }

    /// Serialize this billboard back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        if self.col_offsets.len() != usize::from(self.width) {
            return Err(Error::InvalidField {
                what: "Climax billboard col_offsets length mismatch",
                value: self.col_offsets.len() as u64,
            });
        }
        let mut out = Vec::with_capacity(self.consumed_end);
        out.extend_from_slice(MAGIC_AGB_COMP);
        out.extend_from_slice(&self.raw_header);
        out.extend_from_slice(&self.width.to_le_bytes());
        out.extend_from_slice(&self.height.to_le_bytes());
        for &off in &self.col_offsets {
            out.extend_from_slice(&off.to_le_bytes());
        }
        out.extend_from_slice(&self.column_data);
        Ok(out)
    }
}

/// Parsed Climax `AGB!` / `AGB*` graphics asset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClimaxAgbAsset {
    /// 8bpp OAM meta-sprite (`AGB!` raw or `AGB*` BIOS RLE `0x30`).
    OamSprite(ClimaxOamSprite),
    /// Column-span RLE billboard (`AGB*`).
    Billboard(ClimaxBillboard),
}

impl ClimaxAgbAsset {
    /// Exact consumed byte length of this asset.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        match self {
            Self::OamSprite(s) => s.consumed_end,
            Self::Billboard(b) => b.consumed_end,
        }
    }

    /// Serialize this asset back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        match self {
            Self::OamSprite(s) => s.to_bytes(),
            Self::Billboard(b) => b.to_bytes(),
        }
    }
}

#[inline]
const fn is_valid_oam_dim(v: u8) -> bool {
    matches!(v, 8 | 16 | 32 | 64)
}

fn parse_oam_sprite(slice: &[u8]) -> Result<ClimaxOamSprite> {
    if slice.len() < OAM_HEADER_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: OAM_HEADER_LEN,
            available: slice.len(),
        });
    }
    let compressed = match &slice[0..4] {
        m if m == MAGIC_AGB_RAW => false,
        m if m == MAGIC_AGB_COMP => true,
        _ => {
            return Err(Error::InvalidField {
                what: "Climax AGB magic",
                value: 0,
            });
        }
    };

    let num_oam = usize::from(u16_at(slice, 4)?);
    let num_tiles = usize::from(u16_at(slice, 6)?);
    if !(1..=MAX_OAM_ENTRIES).contains(&num_oam) {
        return Err(Error::InvalidField {
            what: "Climax OAM entry count",
            value: num_oam as u64,
        });
    }
    if !(1..=MAX_OAM_TILES).contains(&num_tiles) {
        return Err(Error::InvalidField {
            what: "Climax OAM tile count",
            value: num_tiles as u64,
        });
    }

    let tile_off = OAM_HEADER_LEN + num_oam * OAM_ENTRY_LEN;
    if slice.len() < tile_off {
        return Err(Error::Truncated {
            offset: OAM_HEADER_LEN,
            needed: num_oam * OAM_ENTRY_LEN,
            available: slice.len().saturating_sub(OAM_HEADER_LEN),
        });
    }

    let mut bbox = [0i8; 4];
    for (i, dst) in bbox.iter_mut().enumerate() {
        *dst = slice[8 + i] as i8;
    }
    let mut hitboxes = [0i8; 16];
    for (i, dst) in hitboxes.iter_mut().enumerate() {
        *dst = slice[12 + i] as i8;
    }

    let mut oam_entries = Vec::with_capacity(num_oam);
    for i in 0..num_oam {
        let base = OAM_HEADER_LEN + i * OAM_ENTRY_LEN;
        let attr0 = u16_at(slice, base)?;
        let attr1 = u16_at(slice, base + 2)?;
        let tile_idx = u16_at(slice, base + 4)?;
        let width = slice[base + 6];
        let height = slice[base + 7];
        if !is_valid_oam_dim(width) || !is_valid_oam_dim(height) {
            return Err(Error::InvalidField {
                what: "Climax OAM sprite dimensions",
                value: (u64::from(width) << 8) | u64::from(height),
            });
        }
        let tiles_needed = (usize::from(width) / 8) * (usize::from(height) / 8);
        if usize::from(tile_idx) + tiles_needed > num_tiles {
            return Err(Error::InvalidField {
                what: "Climax OAM tile index out of bounds",
                value: u64::from(tile_idx),
            });
        }
        oam_entries.push(ClimaxOamEntry {
            attr0,
            attr1,
            tile_idx,
            width,
            height,
        });
    }

    let expected_tile_bytes = num_tiles * TILE_8BPP_BYTES;
    if !compressed {
        let end = tile_off + expected_tile_bytes;
        if slice.len() < end {
            return Err(Error::Truncated {
                offset: tile_off,
                needed: expected_tile_bytes,
                available: slice.len().saturating_sub(tile_off),
            });
        }
        return Ok(ClimaxOamSprite {
            compressed: false,
            num_tiles: num_tiles as u16,
            bbox,
            hitboxes,
            oam_entries,
            tile_payload: slice[tile_off..end].to_vec(),
            trailing_pad: Vec::new(),
            consumed_end: end,
        });
    }

    if slice.get(tile_off) != Some(&0x30) {
        return Err(Error::InvalidField {
            what: "Climax AGB* RLE tag",
            value: u64::from(*slice.get(tile_off).unwrap_or(&0)),
        });
    }
    let outcome = decode_rle(&slice[tile_off..], expected_tile_bytes)?;
    if outcome.bytes.len() != expected_tile_bytes {
        return Err(Error::InvalidField {
            what: "Climax AGB* RLE decoded byte count",
            value: outcome.bytes.len() as u64,
        });
    }
    let raw_end = tile_off + outcome.consumed;
    let padded_end = align_up_4(raw_end).min(slice.len());
    Ok(ClimaxOamSprite {
        compressed: true,
        num_tiles: num_tiles as u16,
        bbox,
        hitboxes,
        oam_entries,
        tile_payload: slice[tile_off..raw_end].to_vec(),
        trailing_pad: slice[raw_end..padded_end].to_vec(),
        consumed_end: padded_end,
    })
}

fn parse_billboard(slice: &[u8]) -> Result<ClimaxBillboard> {
    if slice.len() < BILLBOARD_HEADER_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: BILLBOARD_HEADER_LEN,
            available: slice.len(),
        });
    }
    if &slice[0..4] != MAGIC_AGB_COMP {
        return Err(Error::InvalidField {
            what: "Climax billboard magic",
            value: 0,
        });
    }

    let width = u16_at(slice, 0x1C)?;
    let height = u16_at(slice, 0x1E)?;
    let w = usize::from(width);
    let h = usize::from(height);
    if !(1..=MAX_BILLBOARD_DIM).contains(&w) || !(1..=MAX_BILLBOARD_DIM).contains(&h) {
        return Err(Error::InvalidField {
            what: "Climax billboard dimensions",
            value: (u64::from(width) << 16) | u64::from(height),
        });
    }

    let data_base = BILLBOARD_HEADER_LEN + w * 2;
    if slice.len() <= data_base {
        return Err(Error::Truncated {
            offset: BILLBOARD_HEADER_LEN,
            needed: w * 2 + 1,
            available: slice.len().saturating_sub(BILLBOARD_HEADER_LEN),
        });
    }

    let mut col_offsets = Vec::with_capacity(w);
    let mut prev_off = 0u16;
    for i in 0..w {
        let off = u16_at(slice, BILLBOARD_HEADER_LEN + i * 2)?;
        if i == 0 && off != 0 {
            return Err(Error::InvalidField {
                what: "Climax billboard col_offsets[0] must be 0",
                value: u64::from(off),
            });
        }
        if off < prev_off {
            return Err(Error::InvalidField {
                what: "Climax billboard non-monotonic col_offsets",
                value: u64::from(off),
            });
        }
        prev_off = off;
        col_offsets.push(off);
    }

    let mut max_end = data_base;
    for ci in 0..w {
        let mut cur = data_base + usize::from(col_offsets[ci]);
        if cur >= slice.len() {
            return Err(Error::Truncated {
                offset: cur,
                needed: 1,
                available: 0,
            });
        }
        let mut y = 0usize;
        while y < h {
            if cur >= slice.len() {
                return Err(Error::Truncated {
                    offset: cur,
                    needed: 1,
                    available: 0,
                });
            }
            let cmd = slice[cur];
            cur += 1;
            if (cmd & 0x80) != 0 {
                let count = usize::from(cmd & 0x7F);
                if count == 0 || y + count > h {
                    return Err(Error::InvalidField {
                        what: "Climax billboard transparent run",
                        value: count as u64,
                    });
                }
                y += count;
            } else {
                let count = usize::from(cmd);
                if count == 0 || y + count > h || cur + count > slice.len() {
                    return Err(Error::InvalidField {
                        what: "Climax billboard literal run",
                        value: count as u64,
                    });
                }
                cur += count;
                y += count;
            }
        }
        if ci + 1 < w && col_offsets[ci + 1] != col_offsets[ci] {
            let expected_next = data_base + usize::from(col_offsets[ci + 1]);
            if cur != expected_next {
                return Err(Error::InvalidField {
                    what: "Climax billboard column length mismatch",
                    value: (cur - data_base) as u64,
                });
            }
        }
        if cur > max_end {
            max_end = cur;
        }
    }

    let mut raw_header = [0u8; 24];
    raw_header.copy_from_slice(&slice[4..0x1C]);

    Ok(ClimaxBillboard {
        raw_header,
        width,
        height,
        col_offsets,
        column_data: slice[data_base..max_end].to_vec(),
        consumed_end: max_end,
    })
}

/// Parse a Climax `AGB!` / `AGB*` OAM meta-sprite or column-span RLE billboard starting at
/// `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<ClimaxAgbAsset> {
    if slice.len() < 4 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 4,
            available: slice.len(),
        });
    }
    match &slice[0..4] {
        m if m == MAGIC_AGB_RAW => Ok(ClimaxAgbAsset::OamSprite(parse_oam_sprite(slice)?)),
        m if m == MAGIC_AGB_COMP => {
            if let Ok(sprite) = parse_oam_sprite(slice) {
                return Ok(ClimaxAgbAsset::OamSprite(sprite));
            }
            Ok(ClimaxAgbAsset::Billboard(parse_billboard(slice)?))
        }
        _ => Err(Error::InvalidField {
            what: "Climax AGB magic",
            value: 0,
        }),
    }
}

/// Scan a GBA ROM image for verified Climax `AGB!` / `AGB*` OAM meta-sprites and billboards.
#[must_use]
pub fn scan_climax_agb(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut out = Vec::new();
    if rom.len() < OAM_HEADER_LEN {
        return out;
    }

    let mut off = 0usize;
    while off + 4 <= rom.len() {
        let tag = &rom[off..off + 4];
        if tag == MAGIC_AGB_RAW && off.is_multiple_of(4) {
            if let Ok(sprite) = parse_oam_sprite(&rom[off..]) {
                let sz = sprite.consumed_end;
                out.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_CLIMAX_AGB,
                    subkind: "agb-oam-raw",
                    offset: off,
                    size: sz,
                });
                off = (off + sz + 1) & !1;
                continue;
            }
        } else if tag == MAGIC_AGB_COMP {
            if off.is_multiple_of(4) {
                if let Ok(sprite) = parse_oam_sprite(&rom[off..]) {
                    let sz = sprite.consumed_end;
                    out.push(DetectedFormatExtent {
                        format_id: FORMAT_ID_CLIMAX_AGB,
                        subkind: "agb-oam-rle",
                        offset: off,
                        size: sz,
                    });
                    off = (off + sz + 1) & !1;
                    continue;
                }
            }
            if let Ok(bb) = parse_billboard(&rom[off..]) {
                let sz = bb.consumed_end;
                out.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_CLIMAX_AGB,
                    subkind: "agb-billboard",
                    offset: off,
                    size: sz,
                });
                off = (off + sz + 1) & !1;
                continue;
            }
        }
        off += 2;
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_oam_sprite(compressed: bool) -> Vec<u8> {
        let tiles: Vec<u8> = (0..(4 * 64)).map(|i| ((i / 4) as u8) & 0x3F).collect();
        let mut sprite = ClimaxOamSprite {
            compressed: false,
            num_tiles: 4,
            bbox: [-8, -8, 8, 8],
            hitboxes: [0; 16],
            oam_entries: vec![ClimaxOamEntry {
                attr0: 0x0100,
                attr1: 0x4000,
                tile_idx: 0,
                width: 16,
                height: 16,
            }],
            tile_payload: Vec::new(),
            trailing_pad: Vec::new(),
            consumed_end: 0,
        };
        sprite.set_tiles(&tiles, compressed).expect("set_tiles");
        sprite.to_bytes().expect("to_bytes")
    }

    #[test]
    fn roundtrip_oam_raw_and_rle() {
        for compressed in [false, true] {
            let raw = build_oam_sprite(compressed);
            let parsed = parse(&raw).expect("parse OAM");
            assert_eq!(parsed.consumed_end(), raw.len());
            assert_eq!(parsed.to_bytes().expect("repack"), raw);
            if let ClimaxAgbAsset::OamSprite(s) = parsed {
                assert_eq!(s.compressed, compressed);
                assert_eq!(s.decode_tiles().expect("decode").len(), 4 * 64);
            } else {
                panic!("expected OamSprite");
            }
        }
    }

    #[test]
    fn roundtrip_billboard() {
        let w = 4u16;
        let h = 6u16;
        let mut pixels = vec![0u8; usize::from(w) * usize::from(h)];
        for y in 1..5 {
            for x in 0..usize::from(w) {
                pixels[y * usize::from(w) + x] = (x + y) as u8 + 1;
            }
        }
        let bb = ClimaxBillboard::encode_from_pixels([0x11; 24], w, h, &pixels).expect("encode");
        let raw = bb.to_bytes().expect("to_bytes");
        let parsed = parse(&raw).expect("parse billboard");
        assert_eq!(parsed.consumed_end(), raw.len());
        assert_eq!(parsed.to_bytes().expect("repack"), raw);
        if let ClimaxAgbAsset::Billboard(b2) = parsed {
            assert_eq!(b2.decode_pixels().expect("decode"), pixels);
        } else {
            panic!("expected Billboard");
        }
    }

    #[test]
    fn rejects_invalid_and_truncated_inputs() {
        assert!(parse(&[]).is_err());
        assert!(parse(b"AGB!").is_err());
        assert!(parse(b"AGB*").is_err());
        // Invalid OAM dimensions
        let mut bad = build_oam_sprite(false);
        bad[0x1C + 6] = 12; // invalid width
        assert!(parse(&bad).is_err());
        // Truncated billboard
        let mut bb_bad = vec![0u8; 0x24];
        bb_bad[..4].copy_from_slice(MAGIC_AGB_COMP);
        bb_bad[0x1C..0x1E].copy_from_slice(&4u16.to_le_bytes());
        bb_bad[0x1E..0x20].copy_from_slice(&4u16.to_le_bytes());
        assert!(parse(&bb_bad).is_err());
    }
}
