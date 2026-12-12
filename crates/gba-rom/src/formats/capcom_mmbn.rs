//! Capcom *Mega Man Battle Network* 1–6 / 4.5 self-contained uncompressed sprite
//! animation archive (`studio.capcom-mmbn-sprite`) — parser, RGBA frame decoder,
//! byte-identical writer, and 0%-FP ROM scanner.
//!
//! ## Binary Layout
//! All internal offsets are `u32` little-endian relative to `base = hdr + 4`:
//! - `+0x00 u16 max_vram_tiles`: Maximum 4bpp tiles uploaded to OBJ VRAM for any frame.
//! - `+0x02 u8  flags`: Format/BPP flag (`0` or `1`).
//! - `+0x03 u8  num_anims`: Number of animations (`1..=255`).
//! - `+0x04 u32 anim_offsets[num_anims]`: Strictly ascending, `anim_offsets[0] == num_anims * 4`,
//!   each delta divisible by 20 (`<= 20000`).
//! - `base + anim_offsets[0] .. base + min_tiles_off`: Contiguous 20-byte frame descriptors
//!   `(tiles_off, pal_off, sub_off, oam_off, delay, flags)`.
//! - `base + min_tiles_off .. align4(oam_end)`: Contiguous tile chunks (`u32 size + 4bpp tiles`),
//!   palette chunks (`u32 size + RGB555 colors`), sub-frame/hitbox lists, and OAM piece list
//!   tables (5-byte piece records terminated by `FF FF FF FF FF`).

use std::collections::HashSet;
use std::ops::Range;

use formatkit_core::{u16_at, u32_at, Error, Result};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_CAPCOM_MMBN_SPRITE};

/// Size of the archive header in bytes (`max_vram_tiles: u16, flags: u8, num_anims: u8`).
pub const HEADER_SIZE: usize = 4;
/// Size of one animation frame descriptor record in bytes.
pub const FRAME_DESC_SIZE: usize = 20;
/// Size of one OAM piece entry in bytes.
pub const OAM_PIECE_SIZE: usize = 5;
/// Maximum byte span of a single animation's frame descriptor list (`1000` frames).
pub const MAX_ANIM_SPAN: u32 = 20_000;
/// Maximum relative OAM offset inside an archive (`2 MiB`).
pub const MAX_OAM_OFFSET: u32 = 0x0020_0000;
/// Maximum single tile chunk size (`1 MiB`).
pub const MAX_TILE_CHUNK_SIZE: u32 = 0x0010_0000;
/// Maximum single palette chunk size (`16 KiB`).
pub const MAX_PAL_CHUNK_SIZE: u32 = 0x4000;
/// Maximum byte size of an OAM sub-list offset table (`256` sub-lists).
pub const MAX_OAM_SUBTABLE_BYTES: u32 = 1024;
/// Maximum OAM pieces scanned in the final sub-list before terminator.
pub const MAX_OAM_PIECES: usize = 128;

/// GBA OAM `(shape, size)` -> `(width_px, height_px)`.
#[inline]
fn oam_dims(shape: u8, size: u8) -> (usize, usize) {
    match (shape, size) {
        (0, 0) => (8, 8),
        (0, 1) => (16, 16),
        (0, 2) => (32, 32),
        (0, 3) => (64, 64),
        (1, 0) => (16, 8),
        (1, 1) => (32, 8),
        (1, 2) => (32, 16),
        (1, 3) => (64, 32),
        (2, 0) => (8, 16),
        (2, 1) => (8, 32),
        (2, 2) => (16, 32),
        (2, 3) => (32, 64),
        _ => (8, 8),
    }
}

/// Convert GBA RGB555 color to `[R, G, B, A]`.
#[inline]
fn rgb555_to_rgba(c: u16, transparent: bool) -> [u8; 4] {
    if transparent {
        return [0, 0, 0, 0];
    }
    let r = (((c & 0x1F) as u32 * 255) / 31) as u8;
    let g = ((((c >> 5) & 0x1F) as u32 * 255) / 31) as u8;
    let b = ((((c >> 10) & 0x1F) as u32 * 255) / 31) as u8;
    [r, g, b, 255]
}

/// One 20-byte animation frame descriptor inside a `studio.capcom-mmbn-sprite` archive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MmbnFrameDesc {
    /// Offset relative to `base = 4` of the tile chunk (`u32 size + 4bpp tiles`).
    pub tiles_off: u32,
    /// Offset relative to `base = 4` of the palette chunk (`u32 size + RGB555 colors`).
    pub pal_off: u32,
    /// Offset relative to `base = 4` of the sub-frame / hitbox list.
    pub sub_off: u32,
    /// Offset relative to `base = 4` of the OAM piece list table.
    pub oam_off: u32,
    /// Frame display duration in ticks.
    pub delay: u16,
    /// Frame flags (bit 6 = loop, bit 7 = end-of-animation).
    pub flags: u16,
}

impl MmbnFrameDesc {
    /// Parse a 20-byte frame descriptor at `slice[off..off + 20]`.
    pub fn parse_at(slice: &[u8], off: usize) -> Result<Self> {
        if off.checked_add(FRAME_DESC_SIZE).is_none_or(|e| e > slice.len()) {
            return Err(Error::Truncated {
                offset: off,
                needed: FRAME_DESC_SIZE,
                available: slice.len().saturating_sub(off),
            });
        }
        Ok(Self {
            tiles_off: u32_at(slice, off)?,
            pal_off: u32_at(slice, off + 4)?,
            sub_off: u32_at(slice, off + 8)?,
            oam_off: u32_at(slice, off + 12)?,
            delay: u16_at(slice, off + 16)?,
            flags: u16_at(slice, off + 18)?,
        })
    }

    /// Serialize this 20-byte frame descriptor to little-endian bytes.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; FRAME_DESC_SIZE] {
        let mut out = [0u8; FRAME_DESC_SIZE];
        out[0..4].copy_from_slice(&self.tiles_off.to_le_bytes());
        out[4..8].copy_from_slice(&self.pal_off.to_le_bytes());
        out[8..12].copy_from_slice(&self.sub_off.to_le_bytes());
        out[12..16].copy_from_slice(&self.oam_off.to_le_bytes());
        out[16..18].copy_from_slice(&self.delay.to_le_bytes());
        out[18..20].copy_from_slice(&self.flags.to_le_bytes());
        out
    }
}

/// One 5-byte OAM piece entry inside an MMBN OAM sub-list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MmbnOamPiece {
    /// Starting 4bpp tile index into the frame's tile chunk.
    pub tile_idx: u8,
    /// Signed X offset in pixels.
    pub x_off: i8,
    /// Signed Y offset in pixels.
    pub y_off: i8,
    /// Piece width in pixels (`8..=64`).
    pub width: usize,
    /// Piece height in pixels (`8..=64`).
    pub height: usize,
    /// Horizontal flip flag (`flags_size & 0x40`).
    pub hflip: bool,
    /// Vertical flip flag (`flags_size & 0x80`).
    pub vflip: bool,
}

/// Parsed `studio.capcom-mmbn-sprite` self-contained sprite archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapcomMmbnSprite {
    /// Maximum 4bpp tiles uploaded to OBJ VRAM for any frame.
    pub max_vram_tiles: u16,
    /// Format/BPP flag (`0` or `1`).
    pub flags: u8,
    /// Animation offset table (relative to `base = 4`).
    pub anim_offsets: Vec<u32>,
    /// All contiguous 20-byte frame descriptors across all animations.
    pub frames: Vec<MmbnFrameDesc>,
    /// Minimum `tiles_off` across all frames (start of data section relative to `base = 4`).
    pub min_tiles_off: u32,
    /// Contiguous data section (`[4 + min_tiles_off .. consumed_end]`) holding tile chunks,
    /// palette chunks, sub-frame lists, and OAM tables.
    pub data_section: Vec<u8>,
    /// Exact consumed byte length of the archive (`align4(oam_end)`).
    pub consumed_end: usize,
}

impl CapcomMmbnSprite {
    /// Exact consumed byte length of this sprite archive.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Number of animations in this archive.
    #[must_use]
    pub fn num_anims(&self) -> usize {
        self.anim_offsets.len()
    }

    /// Total number of frames across all animations.
    #[must_use]
    pub fn num_frames(&self) -> usize {
        self.frames.len()
    }

    /// Return the frame index range within `self.frames` for animation `anim_idx`.
    #[must_use]
    pub fn anim_frame_range(&self, anim_idx: usize) -> Option<Range<usize>> {
        let o0 = *self.anim_offsets.first()? as usize;
        let start_off = *self.anim_offsets.get(anim_idx)? as usize;
        let end_off = self
            .anim_offsets
            .get(anim_idx + 1)
            .map_or(self.min_tiles_off as usize, |&v| v as usize);
        if start_off < o0 || end_off < start_off {
            return None;
        }
        let start_idx = (start_off - o0) / FRAME_DESC_SIZE;
        let end_idx = (end_off - o0) / FRAME_DESC_SIZE;
        if end_idx <= self.frames.len() {
            Some(start_idx..end_idx)
        } else {
            None
        }
    }

    /// Return the frame descriptors belonging to animation `anim_idx`.
    #[must_use]
    pub fn anim_frames(&self, anim_idx: usize) -> Option<&[MmbnFrameDesc]> {
        let range = self.anim_frame_range(anim_idx)?;
        self.frames.get(range)
    }

    /// Resolve a `base`-relative offset into `self.data_section`.
    #[inline]
    fn data_rel(&self, base_rel: u32) -> Option<usize> {
        base_rel
            .checked_sub(self.min_tiles_off)
            .map(|v| v as usize)
            .filter(|&off| off <= self.data_section.len())
    }

    /// Extract the raw 4bpp tile bytes for a frame descriptor.
    pub fn frame_tiles(&self, frame: &MmbnFrameDesc) -> Result<&[u8]> {
        let rel = self.data_rel(frame.tiles_off).ok_or(Error::InvalidField {
            what: "mmbn tiles_off out of data_section",
            value: frame.tiles_off as u64,
        })?;
        let tsz = u32_at(&self.data_section, rel)? as usize;
        let start = rel.checked_add(4).ok_or(Error::InvalidField {
            what: "mmbn tiles start overflow",
            value: rel as u64,
        })?;
        let end = start.checked_add(tsz).ok_or(Error::InvalidField {
            what: "mmbn tiles end overflow",
            value: tsz as u64,
        })?;
        self.data_section.get(start..end).ok_or(Error::Truncated {
            offset: start,
            needed: tsz,
            available: self.data_section.len().saturating_sub(start),
        })
    }

    /// Extract the raw RGB555 palette bytes for a frame descriptor.
    pub fn frame_palette(&self, frame: &MmbnFrameDesc) -> Result<&[u8]> {
        let rel = self.data_rel(frame.pal_off).ok_or(Error::InvalidField {
            what: "mmbn pal_off out of data_section",
            value: frame.pal_off as u64,
        })?;
        let psz = u32_at(&self.data_section, rel)? as usize;
        let start = rel.checked_add(4).ok_or(Error::InvalidField {
            what: "mmbn pal start overflow",
            value: rel as u64,
        })?;
        let end = start.checked_add(psz).ok_or(Error::InvalidField {
            what: "mmbn pal end overflow",
            value: psz as u64,
        })?;
        self.data_section.get(start..end).ok_or(Error::Truncated {
            offset: start,
            needed: psz,
            available: self.data_section.len().saturating_sub(start),
        })
    }

    /// Parse the 5-byte OAM piece records from sub-list 0 of a frame descriptor.
    pub fn frame_oam_pieces(&self, frame: &MmbnFrameDesc) -> Result<Vec<MmbnOamPiece>> {
        let oam_rel = self.data_rel(frame.oam_off).ok_or(Error::InvalidField {
            what: "mmbn oam_off out of data_section",
            value: frame.oam_off as u64,
        })?;
        let sub0 = u32_at(&self.data_section, oam_rel)? as usize;
        let mut p = oam_rel.checked_add(sub0).ok_or(Error::InvalidField {
            what: "mmbn oam sub0 overflow",
            value: sub0 as u64,
        })?;
        let mut pieces = Vec::new();
        while p
            .checked_add(OAM_PIECE_SIZE)
            .is_some_and(|e| e <= self.data_section.len())
        {
            let rec = &self.data_section[p..p + OAM_PIECE_SIZE];
            if rec == [0xFF; 5] {
                break;
            }
            let tile_idx = rec[0];
            let x_off = rec[1] as i8;
            let y_off = rec[2] as i8;
            let f_byte = rec[3];
            let attr = rec[4];
            let raw_shape = (attr >> 6) & 3;
            let shape = if raw_shape < 3 { raw_shape } else { 0 };
            let size = f_byte & 3;
            let (width, height) = oam_dims(shape, size);
            pieces.push(MmbnOamPiece {
                tile_idx,
                x_off,
                y_off,
                width,
                height,
                hflip: (f_byte & 0x40) != 0,
                vflip: (f_byte & 0x80) != 0,
            });
            p += OAM_PIECE_SIZE;
            if pieces.len() >= MAX_OAM_PIECES {
                break;
            }
        }
        Ok(pieces)
    }

    /// Composite one animation frame into an RGBA8888 canvas `(rgba_bytes, width, height)`.
    pub fn decode_frame_rgba(
        &self,
        anim_idx: usize,
        frame_idx: usize,
    ) -> Result<(Vec<u8>, usize, usize)> {
        let frames = self.anim_frames(anim_idx).ok_or(Error::InvalidField {
            what: "mmbn anim_idx out of range",
            value: anim_idx as u64,
        })?;
        let frame = frames.get(frame_idx).ok_or(Error::InvalidField {
            what: "mmbn frame_idx out of range",
            value: frame_idx as u64,
        })?;
        let tiles = self.frame_tiles(frame)?;
        let pal_raw = self.frame_palette(frame)?;
        let pal_len = pal_raw.len() / 2;
        let mut pal = Vec::with_capacity(pal_len);
        for k in 0..pal_len {
            let c = u16_at(pal_raw, k * 2)?;
            pal.push(rgb555_to_rgba(c, k % 16 == 0));
        }

        let pieces = self.frame_oam_pieces(frame)?;
        if pieces.is_empty() {
            return Ok((Vec::new(), 0, 0));
        }

        let min_x = pieces.iter().map(|pc| pc.x_off as isize).min().unwrap_or(0);
        let min_y = pieces.iter().map(|pc| pc.y_off as isize).min().unwrap_or(0);
        let max_x = pieces
            .iter()
            .map(|pc| pc.x_off as isize + pc.width as isize)
            .max()
            .unwrap_or(0);
        let max_y = pieces
            .iter()
            .map(|pc| pc.y_off as isize + pc.height as isize)
            .max()
            .unwrap_or(0);

        let w = (max_x - min_x).max(1) as usize;
        let h = (max_y - min_y).max(1) as usize;
        let mut rgba = vec![0u8; w * h * 4];

        for pc in pieces.iter().rev() {
            let tw = pc.width / 8;
            let th = pc.height / 8;
            for ty in 0..th {
                for tx in 0..tw {
                    let t_off = (pc.tile_idx as usize + ty * tw + tx) * 32;
                    if t_off + 32 > tiles.len() {
                        continue;
                    }
                    for py in 0..8 {
                        for px in 0..8 {
                            let b = tiles[t_off + py * 4 + (px / 2)];
                            let ci = if (px & 1) == 0 {
                                (b & 0x0F) as usize
                            } else {
                                (b >> 4) as usize
                            };
                            if ci == 0 || ci >= pal.len() {
                                continue;
                            }
                            let dx = if pc.hflip {
                                pc.width - 1 - (tx * 8 + px)
                            } else {
                                tx * 8 + px
                            };
                            let dy = if pc.vflip {
                                pc.height - 1 - (ty * 8 + py)
                            } else {
                                ty * 8 + py
                            };
                            let cx = pc.x_off as isize - min_x + dx as isize;
                            let cy = pc.y_off as isize - min_y + dy as isize;
                            if cx >= 0 && cy >= 0 && (cx as usize) < w && (cy as usize) < h {
                                let off4 = ((cy as usize) * w + (cx as usize)) * 4;
                                rgba[off4..off4 + 4].copy_from_slice(&pal[ci]);
                            }
                        }
                    }
                }
            }
        }

        Ok((rgba, w, h))
    }

    /// Serialize this sprite archive back to its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(self.consumed_end);
        out.extend_from_slice(&self.max_vram_tiles.to_le_bytes());
        out.push(self.flags);
        out.push(u8::try_from(self.anim_offsets.len()).map_err(|_| Error::InvalidField {
            what: "mmbn num_anims overflow",
            value: self.anim_offsets.len() as u64,
        })?);
        for &off in &self.anim_offsets {
            out.extend_from_slice(&off.to_le_bytes());
        }
        for frame in &self.frames {
            out.extend_from_slice(&frame.to_bytes());
        }
        out.extend_from_slice(&self.data_section);
        Ok(out)
    }
}

/// Fast internal validator that returns `(consumed_end, min_tiles_off)` without allocating
/// the full [`CapcomMmbnSprite`] payload.
fn validate_mmbn_at(data: &[u8], hdr: usize) -> Option<(usize, u32)> {
    let n = data.len();
    if hdr.checked_add(32).is_none_or(|e| e > n) {
        return None;
    }
    let flags_byte = data[hdr + 2];
    let n_anim = data[hdr + 3] as usize;
    if n_anim == 0 || flags_byte > 1 {
        return None;
    }
    let base = hdr + HEADER_SIZE;
    let o0_expected = (n_anim * 4) as u32;
    if base
        .checked_add(n_anim * 4 + FRAME_DESC_SIZE)
        .is_none_or(|e| e > n)
    {
        return None;
    }
    let o0 = u32_at(data, base).ok()?;
    if o0 != o0_expected {
        return None;
    }

    let mut anim_offs = Vec::with_capacity(n_anim);
    for i in 0..n_anim {
        anim_offs.push(u32_at(data, base + i * 4).ok()?);
    }
    for i in 0..n_anim - 1 {
        let diff = anim_offs[i + 1].checked_sub(anim_offs[i])?;
        if diff == 0 || diff > MAX_ANIM_SPAN || !diff.is_multiple_of(FRAME_DESC_SIZE as u32) {
            return None;
        }
    }

    // Validate frame 0 of anim 0
    let f0 = base.checked_add(o0 as usize)?;
    if f0.checked_add(FRAME_DESC_SIZE).is_none_or(|e| e > n) {
        return None;
    }
    let t0 = u32_at(data, f0).ok()?;
    let p0 = u32_at(data, f0 + 4).ok()?;
    let s0 = u32_at(data, f0 + 8).ok()?;
    let oam0 = u32_at(data, f0 + 12).ok()?;
    let last_anim_off = *anim_offs.last()?;
    if !(last_anim_off < t0 && t0 < p0 && p0 <= s0 && s0 < oam0 && oam0 < MAX_OAM_OFFSET) {
        return None;
    }
    if base
        .checked_add(oam0 as usize)
        .and_then(|v| v.checked_add(16))
        .is_none_or(|e| e > n)
    {
        return None;
    }

    // Find minimum tiles_off across all animations 0..n_anim-1 to locate exact end of last anim
    let mut min_t = t0;
    for i in 0..n_anim - 1 {
        let mut pos = anim_offs[i] as usize;
        let end_pos = anim_offs[i + 1] as usize;
        while pos < end_pos {
            let abs = base.checked_add(pos)?;
            if abs.checked_add(FRAME_DESC_SIZE).is_none_or(|e| e > n) {
                return None;
            }
            let ft = u32_at(data, abs).ok()?;
            if ft < min_t {
                min_t = ft;
            }
            pos += FRAME_DESC_SIZE;
        }
    }
    let last_span = min_t.checked_sub(last_anim_off)?;
    if last_span == 0
        || last_span > MAX_ANIM_SPAN
        || !last_span.is_multiple_of(FRAME_DESC_SIZE as u32)
    {
        return None;
    }

    // Validate every 20-byte frame descriptor across all animations
    let mut unique_tiles = HashSet::new();
    let mut unique_pals = HashSet::new();
    let mut max_oam = oam0;
    let mut pos = o0 as usize;
    let min_t_usize = min_t as usize;
    while pos < min_t_usize {
        let abs = base.checked_add(pos)?;
        if abs.checked_add(FRAME_DESC_SIZE).is_none_or(|e| e > n) {
            return None;
        }
        let ft = u32_at(data, abs).ok()?;
        let fp = u32_at(data, abs + 4).ok()?;
        let fs = u32_at(data, abs + 8).ok()?;
        let fo = u32_at(data, abs + 12).ok()?;
        if !(min_t <= ft && ft < fp && fp <= fs && fs < fo && fo < MAX_OAM_OFFSET) {
            return None;
        }
        if base
            .checked_add(fo as usize)
            .and_then(|v| v.checked_add(8))
            .is_none_or(|e| e > n)
        {
            return None;
        }
        unique_tiles.insert(ft);
        unique_pals.insert(fp);
        if fo > max_oam {
            max_oam = fo;
        }
        pos += FRAME_DESC_SIZE;
    }

    // Verify every unique tile chunk has a valid 32-byte-aligned size within bounds
    for ft in unique_tiles {
        let abs = base.checked_add(ft as usize)?;
        if abs.checked_add(4).is_none_or(|e| e > n) {
            return None;
        }
        let tsz = u32_at(data, abs).ok()?;
        if tsz == 0 || (tsz & 0x1F) != 0 || tsz > MAX_TILE_CHUNK_SIZE {
            return None;
        }
        if abs
            .checked_add(4)
            .and_then(|v| v.checked_add(tsz as usize))
            .is_none_or(|e| e > n)
        {
            return None;
        }
    }

    // Verify every unique palette chunk has a valid 32-byte-aligned size within bounds
    for fp in unique_pals {
        let abs = base.checked_add(fp as usize)?;
        if abs.checked_add(4).is_none_or(|e| e > n) {
            return None;
        }
        let psz = u32_at(data, abs).ok()?;
        if psz == 0 || (psz & 0x1F) != 0 || psz > MAX_PAL_CHUNK_SIZE {
            return None;
        }
        if abs
            .checked_add(4)
            .and_then(|v| v.checked_add(psz as usize))
            .is_none_or(|e| e > n)
        {
            return None;
        }
    }

    // Verify the last OAM block at max_oam to determine the exact archive end offset
    let oam_abs = base.checked_add(max_oam as usize)?;
    if oam_abs.checked_add(4).is_none_or(|e| e > n) {
        return None;
    }
    let first_sub = u32_at(data, oam_abs).ok()?;
    if first_sub == 0
        || (first_sub & 3) != 0
        || first_sub > MAX_OAM_SUBTABLE_BYTES
        || oam_abs
            .checked_add(first_sub as usize)
            .is_none_or(|e| e >= n)
    {
        return None;
    }
    let n_sub = (first_sub / 4) as usize;
    let mut last_sub = first_sub;
    for k in 0..n_sub {
        let so = u32_at(data, oam_abs + k * 4).ok()?;
        if k == 0 && so != first_sub {
            return None;
        }
        if so > last_sub {
            last_sub = so;
        }
    }
    let mut p = oam_abs.checked_add(last_sub as usize)?;
    let mut found_end = false;
    for _ in 0..MAX_OAM_PIECES {
        if p.checked_add(OAM_PIECE_SIZE).is_none_or(|e| e > n) {
            return None;
        }
        if &data[p..p + OAM_PIECE_SIZE] == b"\xFF\xFF\xFF\xFF\xFF" {
            p += OAM_PIECE_SIZE;
            found_end = true;
            break;
        }
        p += OAM_PIECE_SIZE;
    }
    if !found_end {
        return None;
    }

    let end_off = align_up_4(p).min(n);
    Some((end_off - hdr, min_t))
}

/// Parse a `studio.capcom-mmbn-sprite` archive starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<CapcomMmbnSprite> {
    let (consumed_end, min_tiles_off) = validate_mmbn_at(slice, 0).ok_or(Error::InvalidField {
        what: "capcom-mmbn-sprite archive",
        value: slice.len() as u64,
    })?;
    let max_vram_tiles = u16_at(slice, 0)?;
    let flags = slice[2];
    let n_anim = slice[3] as usize;
    let mut anim_offsets = Vec::with_capacity(n_anim);
    for i in 0..n_anim {
        anim_offsets.push(u32_at(slice, HEADER_SIZE + i * 4)?);
    }
    let o0 = anim_offsets[0] as usize;
    let min_t = min_tiles_off as usize;
    let n_frames = (min_t - o0) / FRAME_DESC_SIZE;
    let mut frames = Vec::with_capacity(n_frames);
    for k in 0..n_frames {
        frames.push(MmbnFrameDesc::parse_at(
            slice,
            HEADER_SIZE + o0 + k * FRAME_DESC_SIZE,
        )?);
    }
    let data_start = HEADER_SIZE + min_t;
    let data_section = slice[data_start..consumed_end].to_vec();

    Ok(CapcomMmbnSprite {
        max_vram_tiles,
        flags,
        anim_offsets,
        frames,
        min_tiles_off,
        data_section,
        consumed_end,
    })
}

/// Scan a GBA ROM image for verified 0%-FP `studio.capcom-mmbn-sprite` archives.
pub fn scan_capcom_mmbn_sprites(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let n = rom.len();
    if n < 0x100 + 32 {
        return Vec::new();
    }
    let mut found = Vec::new();
    let mut off = 0x100usize;
    let limit = n.saturating_sub(32);
    while off <= limit {
        let flags_byte = rom[off + 2];
        let n_anim = rom[off + 3];
        if n_anim >= 1 && flags_byte <= 1 {
            let expected_o0 = (n_anim as u32) * 4;
            if u32_at(rom, off + 4).ok() == Some(expected_o0) {
                if let Some((size, _)) = validate_mmbn_at(rom, off) {
                    found.push(DetectedFormatExtent {
                        format_id: FORMAT_ID_CAPCOM_MMBN_SPRITE,
                        subkind: "sprite_archive",
                        offset: off,
                        size,
                    });
                    let next = align_up_4(off + size);
                    off = next.max(off + 4);
                    continue;
                }
            }
        }
        off += 4;
    }
    found
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Build a minimal valid synthetic `studio.capcom-mmbn-sprite` archive with 2 animations,
    /// 3 frames, 4bpp tiles, 16-color RGB555 palette, sub-frame list, and OAM piece list.
    pub(crate) fn make_valid_mmbn_sprite() -> Vec<u8> {
        let n_anim: u8 = 2;
        let o0: u32 = (n_anim as u32) * 4; // 8
        let o1: u32 = o0 + 2 * 20; // 48 (2 frames in anim 0)
        let min_t: u32 = o1 + 20; // 68 (1 frame in anim 1)

        // Tile chunk at min_t (68): 4-byte size (32) + 32 bytes 4bpp tile (pixel 0 = color 1)
        let tiles_off: u32 = min_t;
        let mut tiles_chunk = Vec::new();
        tiles_chunk.extend_from_slice(&32u32.to_le_bytes());
        let mut tile0 = [0u8; 32];
        tile0[0] = 0x21; // px0 = 1, px1 = 2
        tiles_chunk.extend_from_slice(&tile0);

        // Palette chunk right after tiles: 4-byte size (32) + 16 RGB555 colors
        let pal_off: u32 = tiles_off + tiles_chunk.len() as u32;
        let mut pal_chunk = Vec::new();
        pal_chunk.extend_from_slice(&32u32.to_le_bytes());
        pal_chunk.extend_from_slice(&0x0000u16.to_le_bytes()); // color 0 (transparent)
        pal_chunk.extend_from_slice(&0x001Fu16.to_le_bytes()); // color 1 (red)
        pal_chunk.extend_from_slice(&0x03E0u16.to_le_bytes()); // color 2 (green)
        for _ in 3..16 {
            pal_chunk.extend_from_slice(&0x7FFFu16.to_le_bytes());
        }

        // Sub-frame list right after palette: 1 entry (offset 4) + 4 bytes dummy data
        let sub_off: u32 = pal_off + pal_chunk.len() as u32;
        let mut sub_chunk = Vec::new();
        sub_chunk.extend_from_slice(&4u32.to_le_bytes());
        sub_chunk.extend_from_slice(&[0u8; 4]);

        // OAM table right after sub-frame list: 1 sub-list at offset 4
        // 1 piece (tile 0, x=-4, y=-4, 8x8 square) + FF FF FF FF FF terminator + 2 bytes align4 pad
        let oam_off: u32 = sub_off + sub_chunk.len() as u32;
        let mut oam_chunk = Vec::new();
        oam_chunk.extend_from_slice(&4u32.to_le_bytes());
        oam_chunk.extend_from_slice(&[0, (-4i8) as u8, (-4i8) as u8, 0x00, 0x00]);
        oam_chunk.extend_from_slice(&[0xFF; 5]);
        while (oam_chunk.len() & 3) != 0 {
            oam_chunk.push(0x00);
        }

        let mut out = Vec::new();
        out.extend_from_slice(&1u16.to_le_bytes()); // max_vram_tiles
        out.push(0); // flags
        out.push(n_anim);
        out.extend_from_slice(&o0.to_le_bytes());
        out.extend_from_slice(&o1.to_le_bytes());

        for (delay, flags) in [(4u16, 0x0000u16), (4, 0x0080), (6, 0x0040)] {
            let f = MmbnFrameDesc {
                tiles_off,
                pal_off,
                sub_off,
                oam_off,
                delay,
                flags,
            };
            out.extend_from_slice(&f.to_bytes());
        }

        out.extend_from_slice(&tiles_chunk);
        out.extend_from_slice(&pal_chunk);
        out.extend_from_slice(&sub_chunk);
        out.extend_from_slice(&oam_chunk);
        out
    }

    #[test]
    fn parses_roundtrips_and_decodes_rgba_frame() {
        let raw = make_valid_mmbn_sprite();
        let spr = parse(&raw).expect("should parse valid MMBN sprite");
        assert_eq!(spr.consumed_end(), raw.len());
        assert_eq!(spr.num_anims(), 2);
        assert_eq!(spr.num_frames(), 3);
        assert_eq!(spr.anim_frames(0).unwrap().len(), 2);
        assert_eq!(spr.anim_frames(1).unwrap().len(), 1);
        assert_eq!(spr.to_bytes().unwrap(), raw);

        let (rgba, w, h) = spr.decode_frame_rgba(0, 0).expect("should decode RGBA");
        assert_eq!((w, h), (8, 8));
        assert_eq!(rgba.len(), 8 * 8 * 4);
        // Pixel (0, 0) = color 1 (red: 255, 0, 0, 255)
        assert_eq!(&rgba[0..4], &[255, 0, 0, 255]);
        // Pixel (1, 0) = color 2 (green: 0, 255, 0, 255)
        assert_eq!(&rgba[4..8], &[0, 255, 0, 255]);
        // Pixel (2, 0) = color 0 (transparent)
        assert_eq!(&rgba[8..12], &[0, 0, 0, 0]);
    }

    #[test]
    fn scanner_finds_sprite_and_rejects_corrupted_variants() {
        let spr = make_valid_mmbn_sprite();
        let mut rom = vec![0xFFu8; 0x1000];
        rom[0x200..0x200 + spr.len()].copy_from_slice(&spr);

        let hits = scan_capcom_mmbn_sprites(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].format_id, FORMAT_ID_CAPCOM_MMBN_SPRITE);
        assert_eq!(hits[0].offset, 0x200);
        assert_eq!(hits[0].size, spr.len());

        // Corrupt flags byte (> 1) -> rejected
        let mut bad_flags = spr.clone();
        bad_flags[2] = 2;
        assert!(parse(&bad_flags).is_err());

        // Corrupt tiles_size (not multiple of 32) -> rejected
        let mut bad_tsz = spr.clone();
        bad_tsz[4 + 68..4 + 72].copy_from_slice(&30u32.to_le_bytes());
        assert!(parse(&bad_tsz).is_err());

        // Remove OAM FF terminator -> rejected
        let mut bad_oam = spr.clone();
        let len = bad_oam.len();
        for b in &mut bad_oam[len - 10..len] {
            *b = 0x00;
        }
        assert!(parse(&bad_oam).is_err());
    }
}
