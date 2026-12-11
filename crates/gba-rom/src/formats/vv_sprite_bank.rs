//! Vicarious Visions Self-Referential Sprite Bank parser, decoder, and ROM scanner
//! (`studio.vv-sprite-bank`).
//!
//! Layout (little-endian, GBA ROM bus base `0x0800_0000`):
//! - **Metadata Block** (`[base .. meta_end)`):
//!   - `+0x00`: `BankHeader` (20 bytes, 4-byte aligned at `base`):
//!     - `self_ptr: u32` (`== 0x0800_0000 + base`)
//!     - `frames_ptr: u32` (`== self_ptr + 0x14 + n_anims * 24`)
//!     - `n_anims: u32` (`1..=4096`)
//!     - `n_frames: u32` (`1..=16384`)
//!     - `n_palettes: u32` (`1..=1024`)
//!   - `+0x14`: `AnimEntry[n_anims]` (24 bytes each):
//!     - `owner_ptr == self_ptr`, `frame_seq_ptr -> u16[frame_count]`, `palette_ptr`
//!       (4-byte aligned, on a 32-byte boundary relative to `min_pal`), bounding box,
//!       `speed`, `frame_count`, `flags`.
//!   - `frames_ptr`: `FrameEntry[n_frames]` (44 bytes = `0x2C` each):
//!     - `oam_ptr -> OamPiece[n_oam]` (or `0` when `n_oam == 0`), `tiles_ptr`
//!       (`< min_pal` when `n_oam > 0`), bounding box, `n_oam` (`0..=128`),
//!       `hitbox_hdr_ptr`, `opt_ptrs[5]`.
//!   - Frame index sequences (`u16` arrays), hitbox/anchor pool, and 8-byte `OamPiece`
//!     descriptors (`x: i16`, `y: i16`, `shape_size: u16 < 12`, `flags: u16`).
//! - **Pixel + Palette Block** (`[min_tile .. pal_end)`):
//!   - `[min_tile .. min_pal)`: raw uncompressed 4bpp 8x8 GBA sprite tiles (32 bytes/tile).
//!   - `[min_pal .. min_pal + n_palettes * 32)`: 16-color RGB555 palettes (32 bytes each).
//!
//! Banks appear in two packing modes (sometimes both in the same ROM):
//! 1. **Self-Contained**: `meta_end == min_tile`, forming a single contiguous `[base .. pal_end)`.
//! 2. **Pooled Pack**: `K` consecutive metadata blocks followed immediately by `K` consecutive
//!    pixel+palette blocks (`meta_end_{K-1} == min_tile_0`), merging into a single contiguous
//!    ROM extent with zero gaps.

use formatkit_core::{u16_at, u32_at, Error, Result};

use super::{DetectedFormatExtent, FORMAT_ID_VV_SPRITE_BANK};

/// GBA Wait State 0 ROM bus base address.
pub const ROM_BASE: u32 = 0x0800_0000;
/// Size of `BankHeader` in bytes (`0x14`).
pub const HEADER_SIZE: usize = 0x14;
/// Size of one `AnimEntry` in bytes.
pub const ANIM_SIZE: usize = 24;
/// Size of one `FrameEntry` in bytes (`0x2C`).
pub const FRAME_SIZE: usize = 44;
/// Size of one `OamPiece` in bytes.
pub const OAM_SIZE: usize = 8;
/// Size of one 16-color RGB555 palette in bytes.
pub const PALETTE_BYTES: usize = 32;
/// Size of one 4bpp 8x8 GBA tile in bytes.
pub const TILE_4BPP_BYTES: usize = 32;

/// Maximum animations allowed in a single bank.
pub const MAX_ANIMS: usize = 4096;
/// Maximum frames allowed in a single bank.
pub const MAX_FRAMES: usize = 16384;
/// Maximum palettes allowed in a single bank.
pub const MAX_PALETTES: usize = 1024;
/// Maximum OAM pieces allowed in a single frame.
pub const MAX_OAM_PER_FRAME: usize = 128;
/// Safety cap on decoded frame canvas width or height in pixels.
const MAX_CANVAS_DIM: usize = 2048;

/// GBA OAM dimensions `(width, height)` in pixels indexed by `shape_size = (shape << 2) | size`.
pub const OAM_DIMS: [(u8, u8); 12] = [
    (8, 8),
    (16, 16),
    (32, 32),
    (64, 64), // shape 0: Square
    (16, 8),
    (32, 8),
    (32, 16),
    (64, 32), // shape 1: Horizontal
    (8, 16),
    (8, 32),
    (16, 32),
    (32, 64), // shape 2: Vertical
];

/// Number of 8x8 tiles per GBA OAM `shape_size` (`0..12`).
pub const OAM_TILES: [usize; 12] = [1, 4, 16, 64, 2, 4, 8, 32, 2, 4, 8, 32];

/// 20-byte self-referential VV Sprite Bank header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VvBankHeader {
    /// Self-referential bus pointer (`0x0800_0000 + base`).
    pub self_ptr: u32,
    /// Bus pointer to the `FrameEntry` table (`self_ptr + 0x14 + n_anims * 24`).
    pub frames_ptr: u32,
    /// Number of animation entries (`1..=4096`).
    pub n_anims: u32,
    /// Number of frame entries (`1..=16384`).
    pub n_frames: u32,
    /// Number of 16-color RGB555 palettes (`1..=1024`).
    pub n_palettes: u32,
}

/// 24-byte animation descriptor entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VvAnimEntry {
    /// Back-pointer to parent bank (`== self_ptr`).
    pub owner_ptr: u32,
    /// Bus pointer to `u16[frame_count]` frame index sequence.
    pub frame_seq_ptr: u32,
    /// Bus pointer to 32-byte 16-color RGB555 palette.
    pub palette_ptr: u32,
    /// Bounding box X offset.
    pub bbox_x: i16,
    /// Bounding box Y offset.
    pub bbox_y: i16,
    /// Bounding box width.
    pub bbox_w: u8,
    /// Bounding box height.
    pub bbox_h: u8,
    /// Reserved / padding halfword.
    pub bbox_pad: u16,
    /// Frame duration / animation speed.
    pub speed: u8,
    /// Number of `u16` frame indices at `frame_seq_ptr`.
    pub frame_count: u8,
    /// Loop / playback flags.
    pub flags: u16,
    /// Parsed `u16` frame index sequence (all `< n_frames`).
    pub frame_indices: Vec<u16>,
}

/// 8-byte GBA OAM sprite piece descriptor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VvOamPiece {
    /// Signed X offset from sprite anchor.
    pub x: i16,
    /// Signed Y offset from sprite anchor.
    pub y: i16,
    /// `(gba_shape << 2) | gba_size` (`0..12`).
    pub shape_size: u16,
    /// Flip / attribute flags (`0x1000` H-flip, `0x2000` V-flip).
    pub flags: u16,
}

impl VvOamPiece {
    /// Piece width in pixels.
    #[must_use]
    pub fn width(&self) -> usize {
        OAM_DIMS
            .get(usize::from(self.shape_size))
            .map_or(0, |&(w, _)| usize::from(w))
    }

    /// Piece height in pixels.
    #[must_use]
    pub fn height(&self) -> usize {
        OAM_DIMS
            .get(usize::from(self.shape_size))
            .map_or(0, |&(_, h)| usize::from(h))
    }

    /// Number of 4bpp 8x8 tiles consumed by this piece.
    #[must_use]
    pub fn tile_count(&self) -> usize {
        OAM_TILES
            .get(usize::from(self.shape_size))
            .copied()
            .unwrap_or(0)
    }
}

/// 44-byte (`0x2C`) frame descriptor entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VvFrameEntry {
    /// Bus pointer to `OamPiece[n_oam]` (or `0` when `n_oam == 0`).
    pub oam_ptr: u32,
    /// Bus pointer to raw 4bpp GBA tile data (or `0` when `n_oam == 0`).
    pub tiles_ptr: u32,
    /// Bounding box X offset.
    pub bbox_x: i16,
    /// Bounding box Y offset.
    pub bbox_y: i16,
    /// Bounding box width.
    pub bbox_w: u8,
    /// Bounding box height.
    pub bbox_h: u8,
    /// Reserved / padding halfword.
    pub bbox_pad: u16,
    /// Number of OAM pieces (`0..=128`).
    pub n_oam: u32,
    /// Pointer to collision/anchor counts header.
    pub hitbox_hdr_ptr: u32,
    /// Optional hurtbox / attack / anchor / attach pointers (or `0`).
    pub opt_ptrs: [u32; 5],
    /// Parsed OAM pieces.
    pub oam_pieces: Vec<VvOamPiece>,
}

impl VvFrameEntry {
    /// Total raw 4bpp tile bytes consumed by all OAM pieces in this frame.
    #[must_use]
    pub fn tile_bytes(&self) -> usize {
        self.oam_pieces
            .iter()
            .map(|p| p.tile_count().saturating_mul(TILE_4BPP_BYTES))
            .fold(0usize, usize::saturating_add)
    }
}

/// Parsed Vicarious Visions Self-Referential Sprite Bank.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VvSpriteBank {
    /// Parsed 20-byte header.
    pub header: VvBankHeader,
    /// Starting offset of this bank inside the source buffer (ROM offset for `parse_at`, `0` for `parse`).
    pub base: usize,
    /// Offset of the `FrameEntry` table in the source buffer.
    pub frames_off: usize,
    /// 4-byte-aligned end of the metadata block in the source buffer.
    pub meta_end: usize,
    /// Minimum tile pool offset across all frames in the source buffer.
    pub min_tile: usize,
    /// Minimum palette pool offset across all animations in the source buffer.
    pub min_pal: usize,
    /// Exclusive end offset of the palette pool (`min_pal + n_palettes * 32`).
    pub pal_end: usize,
    /// Parsed animation entries (populated by `parse` / `parse_at`).
    pub anims: Vec<VvAnimEntry>,
    /// Parsed frame entries (populated by `parse` / `parse_at`).
    pub frames: Vec<VvFrameEntry>,
}

impl VvSpriteBank {
    /// Returns `true` if metadata is immediately followed by its own tile+palette pool
    /// (`meta_end == min_tile`).
    #[must_use]
    pub const fn is_self_contained(&self) -> bool {
        self.meta_end == self.min_tile
    }

    /// Total span from `base` to `pal_end` (`pal_end - base`).
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.pal_end.saturating_sub(self.base)
    }

    /// Read the raw 16-color RGB555 palette at `pal_idx` from the source buffer (`rom` or `slice`).
    pub fn palette_rgb555(&self, buf: &[u8], pal_idx: usize) -> Result<[u16; 16]> {
        if pal_idx >= self.header.n_palettes as usize {
            return Err(Error::InvalidField {
                what: "VV sprite bank palette index out of range",
                value: pal_idx as u64,
            });
        }
        let pal_off = self
            .min_pal
            .checked_add(pal_idx.checked_mul(PALETTE_BYTES).ok_or(Error::InvalidField {
                what: "VV sprite bank palette offset overflow",
                value: pal_idx as u64,
            })?)
            .ok_or(Error::InvalidField {
                what: "VV sprite bank palette offset overflow",
                value: pal_idx as u64,
            })?;
        let pal_end = pal_off.checked_add(PALETTE_BYTES).ok_or(Error::InvalidField {
            what: "VV sprite bank palette end overflow",
            value: pal_off as u64,
        })?;
        if pal_end > buf.len() {
            return Err(Error::Truncated {
                offset: pal_off,
                needed: pal_end,
                available: buf.len(),
            });
        }
        let mut out = [0u16; 16];
        for (i, slot) in out.iter_mut().enumerate() {
            *slot = u16_at(buf, pal_off + i * 2)?;
        }
        Ok(out)
    }

    /// Decode the 16-color RGB555 palette at `pal_idx` into RGBA8888 (index `0` transparent).
    pub fn palette_rgba(&self, buf: &[u8], pal_idx: usize) -> Result<[[u8; 4]; 16]> {
        let raw = self.palette_rgb555(buf, pal_idx)?;
        let mut out = [[0u8; 4]; 16];
        for (i, &c) in raw.iter().enumerate() {
            let r = ((u32::from(c & 0x1F) * 255) / 31) as u8;
            let g = ((u32::from((c >> 5) & 0x1F) * 255) / 31) as u8;
            let b = ((u32::from((c >> 10) & 0x1F) * 255) / 31) as u8;
            let a = if i == 0 { 0 } else { 255 };
            out[i] = [r, g, b, a];
        }
        Ok(out)
    }

    /// Decode a single frame into a tightly-bounded RGBA8888 canvas `(width, height, rgba_bytes)`.
    ///
    /// Pass the same buffer (`rom` for `parse_at`, or the bank `slice` for `parse`).
    pub fn decode_frame_rgba(
        &self,
        buf: &[u8],
        frame_idx: usize,
        pal_idx: usize,
    ) -> Result<(u32, u32, Vec<u8>)> {
        let frame = self.frames.get(frame_idx).ok_or(Error::InvalidField {
            what: "VV sprite bank frame index out of range",
            value: frame_idx as u64,
        })?;
        if frame.oam_pieces.is_empty() {
            return Ok((0, 0, Vec::new()));
        }

        let palette = self.palette_rgba(buf, pal_idx)?;

        let mut min_x = i32::MAX;
        let mut min_y = i32::MAX;
        let mut max_x = i32::MIN;
        let mut max_y = i32::MIN;
        for p in &frame.oam_pieces {
            let px = i32::from(p.x);
            let py = i32::from(p.y);
            let pw = p.width() as i32;
            let ph = p.height() as i32;
            min_x = min_x.min(px);
            min_y = min_y.min(py);
            max_x = max_x.max(px.saturating_add(pw));
            max_y = max_y.max(py.saturating_add(ph));
        }
        let w = max_x.saturating_sub(min_x);
        let h = max_y.saturating_sub(min_y);
        if w <= 0 || h <= 0 || (w as usize) > MAX_CANVAS_DIM || (h as usize) > MAX_CANVAS_DIM {
            return Err(Error::InvalidField {
                what: "VV sprite bank decoded frame dimensions",
                value: w.max(h).max(0) as u64,
            });
        }
        let w_usize = w as usize;
        let h_usize = h as usize;
        let byte_len = w_usize
            .checked_mul(h_usize)
            .and_then(|px| px.checked_mul(4))
            .ok_or(Error::InvalidField {
                what: "VV sprite bank canvas size overflow",
                value: w_usize as u64,
            })?;
        let mut canvas = vec![0u8; byte_len];

        let bus_base = self
            .header
            .self_ptr
            .checked_sub(u32::try_from(self.base).map_err(|_| Error::InvalidField {
                what: "VV sprite bank base exceeds u32",
                value: self.base as u64,
            })?)
            .ok_or(Error::InvalidField {
                what: "VV sprite bank bus base underflow",
                value: u64::from(self.header.self_ptr),
            })?;
        let mut tile_cursor = frame
            .tiles_ptr
            .checked_sub(bus_base)
            .map(|d| d as usize)
            .ok_or(Error::InvalidField {
                what: "VV sprite bank tiles_ptr underflow",
                value: u64::from(frame.tiles_ptr),
            })?;

        for piece in &frame.oam_pieces {
            let pw = piece.width();
            let ph = piece.height();
            let tw = pw / 8;
            let th = ph / 8;
            let hflip = (piece.flags & 0x1000) != 0;
            let vflip = (piece.flags & 0x2000) != 0;

            for ty in 0..th {
                for tx in 0..tw {
                    let tile_end = tile_cursor
                        .checked_add(TILE_4BPP_BYTES)
                        .ok_or(Error::InvalidField {
                            what: "VV sprite bank tile cursor overflow",
                            value: tile_cursor as u64,
                        })?;
                    let tile = buf.get(tile_cursor..tile_end).ok_or(Error::Truncated {
                        offset: tile_cursor,
                        needed: tile_end,
                        available: buf.len(),
                    })?;
                    tile_cursor = tile_end;

                    for py in 0..8usize {
                        for px in 0..8usize {
                            let b = tile[py * 4 + (px / 2)];
                            let ci = usize::from(if (px & 1) == 0 { b & 0x0F } else { b >> 4 });
                            if ci == 0 {
                                continue;
                            }
                            let mut lx = tx * 8 + px;
                            let mut ly = ty * 8 + py;
                            if hflip {
                                lx = pw - 1 - lx;
                            }
                            if vflip {
                                ly = ph - 1 - ly;
                            }
                            let gx = (i32::from(piece.x) - min_x) as usize + lx;
                            let gy = (i32::from(piece.y) - min_y) as usize + ly;
                            if gx < w_usize && gy < h_usize {
                                let dst = (gy * w_usize + gx) * 4;
                                canvas[dst..dst + 4].copy_from_slice(&palette[ci]);
                            }
                        }
                    }
                }
            }
        }

        Ok((w as u32, h as u32, canvas))
    }
}

#[inline]
fn align_up_4_checked(offset: usize) -> Option<usize> {
    let rem = offset & 3;
    if rem == 0 {
        Some(offset)
    } else {
        offset.checked_add(4 - rem)
    }
}

#[inline]
fn bus_ptr_to_offset(ptr: u32, bus_base: u32) -> Option<usize> {
    ptr.checked_sub(bus_base).map(|d| d as usize)
}

/// Core parser and strict validator shared by `parse_at`, `parse`, and `scan_vv_sprite_banks`.
fn parse_bank_inner(
    buf: &[u8],
    base: usize,
    bus_base: u32,
    parse_details: bool,
) -> Result<VvSpriteBank> {
    let buf_len = buf.len();
    if (base & 3) != 0 {
        return Err(Error::InvalidField {
            what: "VV sprite bank base alignment",
            value: base as u64,
        });
    }
    let header_end = base.checked_add(HEADER_SIZE).ok_or(Error::InvalidField {
        what: "VV sprite bank header offset overflow",
        value: base as u64,
    })?;
    if header_end > buf_len {
        return Err(Error::Truncated {
            offset: base,
            needed: header_end,
            available: buf_len,
        });
    }

    let base_u32 = u32::try_from(base).map_err(|_| Error::InvalidField {
        what: "VV sprite bank base exceeds u32",
        value: base as u64,
    })?;
    let expected_self_ptr = bus_base.checked_add(base_u32).ok_or(Error::InvalidField {
        what: "VV sprite bank self_ptr overflow",
        value: base as u64,
    })?;

    let self_ptr = u32_at(buf, base)?;
    let frames_ptr = u32_at(buf, base + 0x04)?;
    let n_anims_u32 = u32_at(buf, base + 0x08)?;
    let n_frames_u32 = u32_at(buf, base + 0x0C)?;
    let n_palettes_u32 = u32_at(buf, base + 0x10)?;

    if self_ptr != expected_self_ptr {
        return Err(Error::InvalidField {
            what: "VV sprite bank self_ptr mismatch",
            value: u64::from(self_ptr),
        });
    }

    let n_anims = n_anims_u32 as usize;
    let n_frames = n_frames_u32 as usize;
    let n_palettes = n_palettes_u32 as usize;

    if n_anims == 0 || n_anims > MAX_ANIMS {
        return Err(Error::InvalidField {
            what: "VV sprite bank n_anims out of range",
            value: u64::from(n_anims_u32),
        });
    }
    if n_frames == 0 || n_frames > MAX_FRAMES {
        return Err(Error::InvalidField {
            what: "VV sprite bank n_frames out of range",
            value: u64::from(n_frames_u32),
        });
    }
    if n_palettes == 0 || n_palettes > MAX_PALETTES {
        return Err(Error::InvalidField {
            what: "VV sprite bank n_palettes out of range",
            value: u64::from(n_palettes_u32),
        });
    }

    let anims_bytes = n_anims.checked_mul(ANIM_SIZE).ok_or(Error::InvalidField {
        what: "VV sprite bank anim table size overflow",
        value: n_anims as u64,
    })?;
    let frames_off = header_end.checked_add(anims_bytes).ok_or(Error::InvalidField {
        what: "VV sprite bank frames offset overflow",
        value: header_end as u64,
    })?;
    let frames_off_u32 = u32::try_from(frames_off).map_err(|_| Error::InvalidField {
        what: "VV sprite bank frames offset exceeds u32",
        value: frames_off as u64,
    })?;
    let expected_frames_ptr = bus_base.checked_add(frames_off_u32).ok_or(Error::InvalidField {
        what: "VV sprite bank frames_ptr overflow",
        value: frames_off as u64,
    })?;
    if frames_ptr != expected_frames_ptr {
        return Err(Error::InvalidField {
            what: "VV sprite bank frames_ptr mismatch",
            value: u64::from(frames_ptr),
        });
    }

    let frames_bytes = n_frames.checked_mul(FRAME_SIZE).ok_or(Error::InvalidField {
        what: "VV sprite bank frame table size overflow",
        value: n_frames as u64,
    })?;
    let frames_end = frames_off.checked_add(frames_bytes).ok_or(Error::InvalidField {
        what: "VV sprite bank frames_end overflow",
        value: frames_off as u64,
    })?;
    if frames_end > buf_len {
        return Err(Error::Truncated {
            offset: frames_off,
            needed: frames_end,
            available: buf_len,
        });
    }

    // Validate animations
    let mut anims = if parse_details {
        Vec::with_capacity(n_anims)
    } else {
        Vec::new()
    };
    let mut pal_offs = Vec::with_capacity(n_anims);
    let mut min_pal = usize::MAX;
    let mut max_pal = 0usize;
    let mut max_meta_end = frames_end;

    for a in 0..n_anims {
        let ao = header_end + a * ANIM_SIZE;
        let owner_ptr = u32_at(buf, ao)?;
        if owner_ptr != self_ptr {
            return Err(Error::InvalidField {
                what: "VV sprite bank anim owner_ptr mismatch",
                value: u64::from(owner_ptr),
            });
        }
        let frame_seq_ptr = u32_at(buf, ao + 0x04)?;
        let palette_ptr = u32_at(buf, ao + 0x08)?;

        let seq_off = bus_ptr_to_offset(frame_seq_ptr, bus_base).ok_or(Error::InvalidField {
            what: "VV sprite bank frame_seq_ptr below bus base",
            value: u64::from(frame_seq_ptr),
        })?;
        if seq_off < frames_end || seq_off >= buf_len {
            return Err(Error::InvalidField {
                what: "VV sprite bank frame_seq_ptr out of bounds",
                value: u64::from(frame_seq_ptr),
            });
        }

        if (palette_ptr & 3) != 0 {
            return Err(Error::InvalidField {
                what: "VV sprite bank palette_ptr not 4-byte aligned",
                value: u64::from(palette_ptr),
            });
        }
        let pal_off = bus_ptr_to_offset(palette_ptr, bus_base).ok_or(Error::InvalidField {
            what: "VV sprite bank palette_ptr below bus base",
            value: u64::from(palette_ptr),
        })?;
        if pal_off >= buf_len {
            return Err(Error::InvalidField {
                what: "VV sprite bank palette_ptr out of bounds",
                value: u64::from(palette_ptr),
            });
        }

        let frame_count = buf[ao + 0x15];
        let seq_bytes = usize::from(frame_count) * 2;
        let seq_end = seq_off.checked_add(seq_bytes).ok_or(Error::InvalidField {
            what: "VV sprite bank frame_seq end overflow",
            value: seq_off as u64,
        })?;
        if seq_end > buf_len {
            return Err(Error::Truncated {
                offset: seq_off,
                needed: seq_end,
                available: buf_len,
            });
        }
        let seq_end_aligned = align_up_4_checked(seq_end).ok_or(Error::InvalidField {
            what: "VV sprite bank seq_end align overflow",
            value: seq_end as u64,
        })?;
        max_meta_end = max_meta_end.max(seq_end_aligned);

        let mut frame_indices = if parse_details {
            Vec::with_capacity(usize::from(frame_count))
        } else {
            Vec::new()
        };
        for i in 0..usize::from(frame_count) {
            let fi = u16_at(buf, seq_off + i * 2)?;
            if usize::from(fi) >= n_frames {
                return Err(Error::InvalidField {
                    what: "VV sprite bank frame index out of range",
                    value: u64::from(fi),
                });
            }
            if parse_details {
                frame_indices.push(fi);
            }
        }

        min_pal = min_pal.min(pal_off);
        max_pal = max_pal.max(pal_off);
        pal_offs.push(pal_off);

        if parse_details {
            anims.push(VvAnimEntry {
                owner_ptr,
                frame_seq_ptr,
                palette_ptr,
                bbox_x: u16_at(buf, ao + 0x0C)? as i16,
                bbox_y: u16_at(buf, ao + 0x0E)? as i16,
                bbox_w: buf[ao + 0x10],
                bbox_h: buf[ao + 0x11],
                bbox_pad: u16_at(buf, ao + 0x12)?,
                speed: buf[ao + 0x14],
                frame_count,
                flags: u16_at(buf, ao + 0x16)?,
                frame_indices,
            });
        }
    }

    // Validate palette pool alignment and bounds
    let pal_pool_bytes = n_palettes
        .checked_mul(PALETTE_BYTES)
        .ok_or(Error::InvalidField {
            what: "VV sprite bank palette pool size overflow",
            value: n_palettes as u64,
        })?;
    let pal_end = min_pal
        .checked_add(pal_pool_bytes)
        .ok_or(Error::InvalidField {
            what: "VV sprite bank pal_end overflow",
            value: min_pal as u64,
        })?;
    let max_pal_end = max_pal
        .checked_add(PALETTE_BYTES)
        .ok_or(Error::InvalidField {
            what: "VV sprite bank max_pal end overflow",
            value: max_pal as u64,
        })?;
    if pal_end > buf_len || max_pal_end > pal_end {
        return Err(Error::InvalidField {
            what: "VV sprite bank palette pool out of bounds",
            value: pal_end as u64,
        });
    }
    for po in pal_offs {
        if !(po - min_pal).is_multiple_of(PALETTE_BYTES) {
            return Err(Error::InvalidField {
                what: "VV sprite bank palette offset not on 32-byte grid",
                value: po as u64,
            });
        }
    }

    // Validate frames and OAM pieces
    let mut frames = if parse_details {
        Vec::with_capacity(n_frames)
    } else {
        Vec::new()
    };
    let mut min_tile = buf_len;
    let mut has_tiles = false;

    for f in 0..n_frames {
        let fo = frames_off + f * FRAME_SIZE;
        let oam_ptr = u32_at(buf, fo)?;
        let tiles_ptr = u32_at(buf, fo + 0x04)?;
        let n_oam_u32 = u32_at(buf, fo + 0x10)?;
        let n_oam = n_oam_u32 as usize;

        if n_oam > MAX_OAM_PER_FRAME {
            return Err(Error::InvalidField {
                what: "VV sprite bank n_oam exceeds cap",
                value: u64::from(n_oam_u32),
            });
        }

        let mut oam_pieces = if parse_details && n_oam > 0 {
            Vec::with_capacity(n_oam)
        } else {
            Vec::new()
        };

        if n_oam > 0 {
            let oam_off = bus_ptr_to_offset(oam_ptr, bus_base).ok_or(Error::InvalidField {
                what: "VV sprite bank oam_ptr below bus base",
                value: u64::from(oam_ptr),
            })?;
            if oam_off < frames_end || oam_off >= buf_len {
                return Err(Error::InvalidField {
                    what: "VV sprite bank oam_ptr out of bounds",
                    value: u64::from(oam_ptr),
                });
            }
            let tile_off = bus_ptr_to_offset(tiles_ptr, bus_base).ok_or(Error::InvalidField {
                what: "VV sprite bank tiles_ptr below bus base",
                value: u64::from(tiles_ptr),
            })?;
            if tile_off >= min_pal {
                return Err(Error::InvalidField {
                    what: "VV sprite bank tiles_ptr not before min_pal",
                    value: u64::from(tiles_ptr),
                });
            }

            let oam_bytes = n_oam * OAM_SIZE;
            let oam_end = oam_off.checked_add(oam_bytes).ok_or(Error::InvalidField {
                what: "VV sprite bank oam_end overflow",
                value: oam_off as u64,
            })?;
            if oam_end > buf_len {
                return Err(Error::Truncated {
                    offset: oam_off,
                    needed: oam_end,
                    available: buf_len,
                });
            }
            let oam_end_aligned = align_up_4_checked(oam_end).ok_or(Error::InvalidField {
                what: "VV sprite bank oam_end align overflow",
                value: oam_end as u64,
            })?;
            max_meta_end = max_meta_end.max(oam_end_aligned);

            for k in 0..n_oam {
                let po = oam_off + k * OAM_SIZE;
                let shape_size = u16_at(buf, po + 4)?;
                if shape_size >= 12 {
                    return Err(Error::InvalidField {
                        what: "VV sprite bank OAM shape_size >= 12",
                        value: u64::from(shape_size),
                    });
                }
                if parse_details {
                    oam_pieces.push(VvOamPiece {
                        x: u16_at(buf, po)? as i16,
                        y: u16_at(buf, po + 2)? as i16,
                        shape_size,
                        flags: u16_at(buf, po + 6)?,
                    });
                }
            }

            min_tile = min_tile.min(tile_off);
            has_tiles = true;
        } else {
            if oam_ptr != 0 {
                let oam_off = bus_ptr_to_offset(oam_ptr, bus_base).ok_or(Error::InvalidField {
                    what: "VV sprite bank empty-frame oam_ptr below bus base",
                    value: u64::from(oam_ptr),
                })?;
                if oam_off < frames_end || oam_off >= buf_len {
                    return Err(Error::InvalidField {
                        what: "VV sprite bank empty-frame oam_ptr out of bounds",
                        value: u64::from(oam_ptr),
                    });
                }
            }
            if tiles_ptr != 0 {
                let tile_off =
                    bus_ptr_to_offset(tiles_ptr, bus_base).ok_or(Error::InvalidField {
                        what: "VV sprite bank empty-frame tiles_ptr below bus base",
                        value: u64::from(tiles_ptr),
                    })?;
                if tile_off > min_pal {
                    return Err(Error::InvalidField {
                        what: "VV sprite bank empty-frame tiles_ptr past min_pal",
                        value: u64::from(tiles_ptr),
                    });
                }
            }
        }

        if parse_details {
            frames.push(VvFrameEntry {
                oam_ptr,
                tiles_ptr,
                bbox_x: u16_at(buf, fo + 0x08)? as i16,
                bbox_y: u16_at(buf, fo + 0x0A)? as i16,
                bbox_w: buf[fo + 0x0C],
                bbox_h: buf[fo + 0x0D],
                bbox_pad: u16_at(buf, fo + 0x0E)?,
                n_oam: n_oam_u32,
                hitbox_hdr_ptr: u32_at(buf, fo + 0x14)?,
                opt_ptrs: [
                    u32_at(buf, fo + 0x18)?,
                    u32_at(buf, fo + 0x1C)?,
                    u32_at(buf, fo + 0x20)?,
                    u32_at(buf, fo + 0x24)?,
                    u32_at(buf, fo + 0x28)?,
                ],
                oam_pieces,
            });
        }
    }

    if !has_tiles || min_tile >= min_pal {
        return Err(Error::InvalidField {
            what: "VV sprite bank has no valid tile pool before min_pal",
            value: min_tile as u64,
        });
    }
    if max_meta_end > min_tile {
        return Err(Error::InvalidField {
            what: "VV sprite bank metadata overlaps tile pool",
            value: max_meta_end as u64,
        });
    }

    Ok(VvSpriteBank {
        header: VvBankHeader {
            self_ptr,
            frames_ptr,
            n_anims: n_anims_u32,
            n_frames: n_frames_u32,
            n_palettes: n_palettes_u32,
        },
        base,
        frames_off,
        meta_end: max_meta_end,
        min_tile,
        min_pal,
        pal_end,
        anims,
        frames,
    })
}

/// Parse and strictly validate a single VV Sprite Bank at ROM offset `base`
/// (supports both self-contained and pooled layouts).
pub fn parse_at(rom: &[u8], base: usize) -> Result<VvSpriteBank> {
    parse_bank_inner(rom, base, ROM_BASE, true)
}

/// Parse and strictly validate a standalone self-contained VV Sprite Bank starting at `slice[0]`.
///
/// Internal GBA ROM bus pointers are relocated relative to `self_ptr = u32_at(slice, 0)` so
/// extracted bank slices validate regardless of their original ROM offset.
pub fn parse(slice: &[u8]) -> Result<VvSpriteBank> {
    if slice.len() < HEADER_SIZE {
        return Err(Error::Truncated {
            offset: 0,
            needed: HEADER_SIZE,
            available: slice.len(),
        });
    }
    let self_ptr = u32_at(slice, 0)?;
    if self_ptr < ROM_BASE || (self_ptr & 3) != 0 {
        return Err(Error::InvalidField {
            what: "VV sprite bank self_ptr",
            value: u64::from(self_ptr),
        });
    }
    parse_bank_inner(slice, 0, self_ptr, true)
}

/// Validate a standalone self-contained VV Sprite Bank slice starting at `slice[0]`.
pub fn validate(slice: &[u8]) -> Result<()> {
    let _ = parse(slice)?;
    Ok(())
}

/// Discover all verified VV Sprite Banks in `rom` and merge their `(base, meta_end)` and
/// `(min_tile, pal_end)` intervals into sorted, non-overlapping `(start, end)` extents.
#[must_use]
pub fn scan_vv_sprite_banks_detailed(
    rom: &[u8],
    parse_details: bool,
) -> (Vec<VvSpriteBank>, Vec<(usize, usize)>) {
    if rom.len() < HEADER_SIZE + ANIM_SIZE {
        return (Vec::new(), Vec::new());
    }

    let mut banks = Vec::new();
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let limit = rom.len().saturating_sub(HEADER_SIZE + 4);

    let mut base = 0usize;
    while base <= limit {
        let Ok(base_u32) = u32::try_from(base) else {
            break;
        };
        let Some(expected_self) = ROM_BASE.checked_add(base_u32) else {
            break;
        };

        // Fast prefilter: self_ptr == 0x0800_0000 + base, anim[0].owner_ptr == self_ptr,
        // 1 <= n_anims <= MAX_ANIMS, frames_ptr == self_ptr + 0x14 + n_anims * 24.
        let w0 = u32::from_le_bytes([rom[base], rom[base + 1], rom[base + 2], rom[base + 3]]);
        if w0 == expected_self {
            let w5 = u32::from_le_bytes([
                rom[base + 20],
                rom[base + 21],
                rom[base + 22],
                rom[base + 23],
            ]);
            if w5 == w0 {
                let w1 = u32::from_le_bytes([
                    rom[base + 4],
                    rom[base + 5],
                    rom[base + 6],
                    rom[base + 7],
                ]);
                let w2 = u32::from_le_bytes([
                    rom[base + 8],
                    rom[base + 9],
                    rom[base + 10],
                    rom[base + 11],
                ]);
                let valid_frames_ptr = w2 >= 1
                    && (w2 as usize) <= MAX_ANIMS
                    && w0
                        .checked_add(HEADER_SIZE as u32)
                        .and_then(|v| v.checked_add(w2.checked_mul(ANIM_SIZE as u32)?))
                        == Some(w1);

                if valid_frames_ptr {
                    if let Ok(bank) = parse_bank_inner(rom, base, ROM_BASE, parse_details) {
                        spans.push((bank.base, bank.meta_end));
                        spans.push((bank.min_tile, bank.pal_end));
                        banks.push(bank);
                    }
                }
            }
        }
        base += 4;
    }

    spans.sort_unstable();
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for (s, e) in spans {
        if let Some(last) = merged.last_mut() {
            if s <= last.1 {
                if e > last.1 {
                    last.1 = e;
                }
                continue;
            }
        }
        merged.push((s, e));
    }

    (banks, merged)
}

/// Scan a GBA ROM image for verified Vicarious Visions Self-Referential Sprite Banks,
/// merging touching/overlapping metadata and pixel+palette spans into contiguous extents.
#[must_use]
pub fn scan_vv_sprite_banks(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let (banks, merged) = scan_vv_sprite_banks_detailed(rom, false);
    merged
        .into_iter()
        .map(|(start, end)| {
            let mut count = 0usize;
            let mut single_self_contained = false;
            for b in &banks {
                if (b.base >= start && b.meta_end <= end)
                    || (b.min_tile >= start && b.pal_end <= end)
                {
                    count += 1;
                    single_self_contained = b.is_self_contained();
                }
            }
            let subkind = if count == 1 && single_self_contained {
                "vv-sprite-bank"
            } else {
                "vv-sprite-bank-pack"
            };
            DetectedFormatExtent {
                format_id: FORMAT_ID_VV_SPRITE_BANK,
                subkind,
                offset: start,
                size: end - start,
            }
        })
        .collect()
}

/// Validate a `studio.vv-sprite-bank` extent `(offset, offset + expected_size)` inside `rom`.
///
/// Supports both single self-contained banks and merged multi-bank pooled packs, re-parsing
/// every bank contributing to the extent with full animation, frame, OAM, and palette checks.
pub fn validate_in_rom(rom: &[u8], offset: usize, expected_size: usize) -> Result<()> {
    let end = offset
        .checked_add(expected_size)
        .ok_or(Error::InvalidField {
            what: "VV sprite bank extent end overflow",
            value: offset as u64,
        })?;
    if expected_size == 0 || end > rom.len() {
        return Err(Error::Truncated {
            offset,
            needed: end,
            available: rom.len(),
        });
    }

    let (banks, merged) = scan_vv_sprite_banks_detailed(rom, false);
    if !merged.contains(&(offset, end)) {
        return Err(Error::InvalidField {
            what: "VV sprite bank extent not found at ROM offset",
            value: offset as u64,
        });
    }

    let mut validated_banks = 0usize;
    for b in &banks {
        if (b.base >= offset && b.meta_end <= end) || (b.min_tile >= offset && b.pal_end <= end) {
            let full = parse_at(rom, b.base)?;
            let _ = full.palette_rgb555(rom, 0)?;
            validated_banks += 1;
        }
    }
    if validated_banks == 0 {
        return Err(Error::InvalidField {
            what: "VV sprite bank extent contains no banks",
            value: offset as u64,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_u16(buf: &mut [u8], off: usize, v: u16) {
        buf[off..off + 2].copy_from_slice(&v.to_le_bytes());
    }

    fn write_i16(buf: &mut [u8], off: usize, v: i16) {
        buf[off..off + 2].copy_from_slice(&v.to_le_bytes());
    }

    fn write_u32(buf: &mut [u8], off: usize, v: u32) {
        buf[off..off + 4].copy_from_slice(&v.to_le_bytes());
    }

    /// Build a synthetic self-contained VV Sprite Bank at `base` inside a ROM buffer.
    /// Returns `(rom, bank_end)`.
    fn build_self_contained_rom(base: usize) -> (Vec<u8>, usize) {
        // Layout:
        //   [base .. +20]           BankHeader (n_anims=2, n_frames=3, n_palettes=2)
        //   [+20 .. +68]            2 AnimEntries (48 B)
        //   [+68 .. +200]           3 FrameEntries (132 B)
        //   [+200 .. +208]          Frame seqs: anim0=[0, 1] (4 B), anim1=[2] (2 B) + 2 B pad
        //   [+208 .. +224]          OAM pool: frame0 has 1 piece (8x8), frame1 has 1 piece (16x8), frame2 has 0 pieces
        //   [+224 .. +320]          Tile pool: frame0 (1 tile = 32 B) + frame1 (2 tiles = 64 B) = 96 B
        //   [+320 .. +384]          Palette pool: 2 palettes * 32 B = 64 B
        let total = base + 384;
        let mut rom = vec![0u8; total + 64];

        let self_ptr = ROM_BASE + base as u32;
        let frames_off = base + HEADER_SIZE + 2 * ANIM_SIZE; // base + 68
        let seq0_off = frames_off + 3 * FRAME_SIZE; // base + 200
        let seq1_off = seq0_off + 4; // base + 204
        let oam0_off = seq0_off + 8; // base + 208
        let oam1_off = oam0_off + OAM_SIZE; // base + 216
        let tile0_off = oam1_off + OAM_SIZE; // base + 224
        let tile1_off = tile0_off + TILE_4BPP_BYTES; // base + 256
        let pal0_off = tile1_off + 2 * TILE_4BPP_BYTES; // base + 320
        let pal1_off = pal0_off + PALETTE_BYTES; // base + 352

        // BankHeader
        write_u32(&mut rom, base, self_ptr);
        write_u32(&mut rom, base + 4, ROM_BASE + frames_off as u32);
        write_u32(&mut rom, base + 8, 2); // n_anims
        write_u32(&mut rom, base + 12, 3); // n_frames
        write_u32(&mut rom, base + 16, 2); // n_palettes

        // Anim 0: 2 frames [0, 1], pal 0
        let a0 = base + HEADER_SIZE;
        write_u32(&mut rom, a0, self_ptr);
        write_u32(&mut rom, a0 + 4, ROM_BASE + seq0_off as u32);
        write_u32(&mut rom, a0 + 8, ROM_BASE + pal0_off as u32);
        write_i16(&mut rom, a0 + 12, -8);
        write_i16(&mut rom, a0 + 14, -8);
        rom[a0 + 16] = 16;
        rom[a0 + 17] = 16;
        rom[a0 + 20] = 4; // speed
        rom[a0 + 21] = 2; // frame_count
        write_u16(&mut rom, a0 + 22, 1); // flags

        // Anim 1: 1 frame [2], pal 1
        let a1 = a0 + ANIM_SIZE;
        write_u32(&mut rom, a1, self_ptr);
        write_u32(&mut rom, a1 + 4, ROM_BASE + seq1_off as u32);
        write_u32(&mut rom, a1 + 8, ROM_BASE + pal1_off as u32);
        rom[a1 + 20] = 2;
        rom[a1 + 21] = 1;

        // Frame 0: 1 OAM piece (8x8), tile0
        let f0 = frames_off;
        write_u32(&mut rom, f0, ROM_BASE + oam0_off as u32);
        write_u32(&mut rom, f0 + 4, ROM_BASE + tile0_off as u32);
        write_u32(&mut rom, f0 + 16, 1);

        // Frame 1: 1 OAM piece (16x8, H-flip), tile1
        let f1 = frames_off + FRAME_SIZE;
        write_u32(&mut rom, f1, ROM_BASE + oam1_off as u32);
        write_u32(&mut rom, f1 + 4, ROM_BASE + tile1_off as u32);
        write_u32(&mut rom, f1 + 16, 1);

        // Frame 2: empty frame (n_oam == 0)
        let f2 = frames_off + 2 * FRAME_SIZE;
        write_u32(&mut rom, f2, 0);
        write_u32(&mut rom, f2 + 4, 0);
        write_u32(&mut rom, f2 + 16, 0);

        // Frame sequences
        write_u16(&mut rom, seq0_off, 0);
        write_u16(&mut rom, seq0_off + 2, 1);
        write_u16(&mut rom, seq1_off, 2);

        // OAM pieces
        write_i16(&mut rom, oam0_off, -4);
        write_i16(&mut rom, oam0_off + 2, -4);
        write_u16(&mut rom, oam0_off + 4, 0); // 8x8 square
        write_u16(&mut rom, oam0_off + 6, 0);

        write_i16(&mut rom, oam1_off, 0);
        write_i16(&mut rom, oam1_off + 2, 0);
        write_u16(&mut rom, oam1_off + 4, 4); // 16x8 horizontal
        write_u16(&mut rom, oam1_off + 6, 0x1000); // H-flip

        // Tile 0: pixel (0,0) = color 1, pixel (1,0) = color 2
        rom[tile0_off] = 0x21;
        // Tile 1: pixel (0,0) = color 3
        rom[tile1_off] = 0x03;

        // Palette 0: color 1 = pure red (0x001F), color 2 = pure green (0x03E0), color 3 = pure blue (0x7C00)
        write_u16(&mut rom, pal0_off + 2, 0x001F);
        write_u16(&mut rom, pal0_off + 4, 0x03E0);
        write_u16(&mut rom, pal0_off + 6, 0x7C00);
        // Palette 1: color 1 = white (0x7FFF)
        write_u16(&mut rom, pal1_off + 2, 0x7FFF);

        (rom, total)
    }

    /// Build a synthetic 2-bank pooled pack at `base`:
    ///   [meta_0][meta_1][pix_pal_0][pix_pal_1]
    /// with 0-byte gaps so all 4 spans merge into 1 contiguous extent.
    fn build_pooled_pack_rom(base: usize) -> (Vec<u8>, usize, usize) {
        // Each bank metadata: 20 (hdr) + 24 (1 anim) + 44 (1 frame) + 4 (seq+pad) + 8 (1 oam) = 100 B
        let meta_size = 100usize;
        let bank0_base = base;
        let bank1_base = base + meta_size;
        let pix0_off = bank1_base + meta_size;
        let pal0_off = pix0_off + TILE_4BPP_BYTES;
        let pix1_off = pal0_off + PALETTE_BYTES;
        let pal1_off = pix1_off + TILE_4BPP_BYTES;
        let pack_end = pal1_off + PALETTE_BYTES;

        let mut rom = vec![0u8; pack_end + 32];

        for (b_base, pix_off, pal_off) in [
            (bank0_base, pix0_off, pal0_off),
            (bank1_base, pix1_off, pal1_off),
        ] {
            let self_ptr = ROM_BASE + b_base as u32;
            let frames_off = b_base + HEADER_SIZE + ANIM_SIZE;
            let seq_off = frames_off + FRAME_SIZE;
            let oam_off = seq_off + 4;

            write_u32(&mut rom, b_base, self_ptr);
            write_u32(&mut rom, b_base + 4, ROM_BASE + frames_off as u32);
            write_u32(&mut rom, b_base + 8, 1);
            write_u32(&mut rom, b_base + 12, 1);
            write_u32(&mut rom, b_base + 16, 1);

            let a0 = b_base + HEADER_SIZE;
            write_u32(&mut rom, a0, self_ptr);
            write_u32(&mut rom, a0 + 4, ROM_BASE + seq_off as u32);
            write_u32(&mut rom, a0 + 8, ROM_BASE + pal_off as u32);
            rom[a0 + 21] = 1; // frame_count

            write_u32(&mut rom, frames_off, ROM_BASE + oam_off as u32);
            write_u32(&mut rom, frames_off + 4, ROM_BASE + pix_off as u32);
            write_u32(&mut rom, frames_off + 16, 1); // n_oam

            write_u16(&mut rom, seq_off, 0);
            write_u16(&mut rom, oam_off + 4, 0); // 8x8

            rom[pix_off] = 0x11;
            write_u16(&mut rom, pal_off + 2, 0x001F);
        }

        (rom, bank1_base, pack_end)
    }

    #[test]
    fn self_contained_bank_parse_decode_and_scan() {
        let base = 0x200;
        let (rom, bank_end) = build_self_contained_rom(base);

        let bank = parse_at(&rom, base).expect("parse_at self-contained bank");
        assert!(bank.is_self_contained());
        assert_eq!(bank.base, base);
        assert_eq!(bank.pal_end, bank_end);
        assert_eq!(bank.consumed_end(), bank_end - base);
        assert_eq!(bank.anims.len(), 2);
        assert_eq!(bank.anims[0].frame_indices, vec![0, 1]);
        assert_eq!(bank.anims[1].frame_indices, vec![2]);
        assert_eq!(bank.frames.len(), 3);
        assert_eq!(bank.frames[0].tile_bytes(), 32);
        assert_eq!(bank.frames[1].tile_bytes(), 64);
        assert_eq!(bank.frames[2].tile_bytes(), 0);

        // Standalone slice parse & validate
        let slice = &rom[base..bank_end];
        let standalone = parse(slice).expect("parse standalone slice");
        assert!(standalone.is_self_contained());
        assert_eq!(standalone.consumed_end(), slice.len());
        validate(slice).expect("validate standalone slice");

        // Decode frame 0 RGBA (8x8): pixel (0,0)=red, pixel (1,0)=green
        let (w0, h0, rgba0) = bank
            .decode_frame_rgba(&rom, 0, 0)
            .expect("decode frame 0");
        assert_eq!((w0, h0), (8, 8));
        assert_eq!(&rgba0[0..4], &[255, 0, 0, 255]);
        assert_eq!(&rgba0[4..8], &[0, 255, 0, 255]);
        assert_eq!(&rgba0[8..12], &[0, 0, 0, 0]);

        // Decode frame 1 RGBA (16x8, H-flipped): pixel (0,0) maps to (15,0)=blue
        let (w1, h1, rgba1) = bank
            .decode_frame_rgba(&rom, 1, 0)
            .expect("decode frame 1");
        assert_eq!((w1, h1), (16, 8));
        assert_eq!(&rgba1[15 * 4..16 * 4], &[0, 0, 255, 255]);

        // Empty frame 2 decodes to 0x0
        let (w2, h2, rgba2) = bank
            .decode_frame_rgba(&rom, 2, 0)
            .expect("decode frame 2");
        assert_eq!((w2, h2), (0, 0));
        assert!(rgba2.is_empty());

        // Scanner & validate_in_rom
        let extents = scan_vv_sprite_banks(&rom);
        assert_eq!(extents.len(), 1);
        assert_eq!(extents[0].format_id, FORMAT_ID_VV_SPRITE_BANK);
        assert_eq!(extents[0].subkind, "vv-sprite-bank");
        assert_eq!(extents[0].offset, base);
        assert_eq!(extents[0].size, bank_end - base);
        validate_in_rom(&rom, base, bank_end - base).expect("validate_in_rom");
    }

    #[test]
    fn pooled_pack_merges_into_single_contiguous_extent() {
        let base = 0x100;
        let (rom, bank1_base, pack_end) = build_pooled_pack_rom(base);

        let b0 = parse_at(&rom, base).expect("parse pooled bank 0");
        let b1 = parse_at(&rom, bank1_base).expect("parse pooled bank 1");
        assert!(!b0.is_self_contained());
        assert!(!b1.is_self_contained());
        assert_eq!(b0.meta_end, b1.base);
        assert_eq!(b1.meta_end, b0.min_tile);
        assert_eq!(b0.pal_end, b1.min_tile);

        let extents = scan_vv_sprite_banks(&rom);
        assert_eq!(extents.len(), 1);
        assert_eq!(extents[0].format_id, FORMAT_ID_VV_SPRITE_BANK);
        assert_eq!(extents[0].subkind, "vv-sprite-bank-pack");
        assert_eq!(extents[0].offset, base);
        assert_eq!(extents[0].size, pack_end - base);

        validate_in_rom(&rom, base, pack_end - base).expect("validate_in_rom pooled pack");
    }

    #[test]
    fn rejects_malformed_truncated_and_oob_inputs() {
        assert!(scan_vv_sprite_banks(&[]).is_empty());
        assert!(scan_vv_sprite_banks(&[0u8; 4096]).is_empty());
        assert!(scan_vv_sprite_banks(&[0xFFu8; 4096]).is_empty());
        assert!(parse(&[]).is_err());
        assert!(parse(&[0u8; 16]).is_err());

        let base = 0x100;
        let (good_rom, bank_end) = build_self_contained_rom(base);

        // 1. Corrupt self_ptr
        let mut bad = good_rom.clone();
        write_u32(&mut bad, base, ROM_BASE + base as u32 + 4);
        assert!(parse_at(&bad, base).is_err());
        assert!(scan_vv_sprite_banks(&bad).is_empty());

        // 2. Corrupt frames_ptr
        let mut bad = good_rom.clone();
        write_u32(&mut bad, base + 4, ROM_BASE + base as u32);
        assert!(parse_at(&bad, base).is_err());

        // 3. Corrupt anim owner_ptr
        let mut bad = good_rom.clone();
        write_u32(&mut bad, base + HEADER_SIZE, 0x0800_0000);
        assert!(parse_at(&bad, base).is_err());

        // 4. Out-of-range frame index in sequence
        let mut bad = good_rom.clone();
        let seq0_off = base + HEADER_SIZE + 2 * ANIM_SIZE + 3 * FRAME_SIZE;
        write_u16(&mut bad, seq0_off, 99);
        assert!(parse_at(&bad, base).is_err());

        // 5. Invalid OAM shape_size >= 12
        let mut bad = good_rom.clone();
        let oam0_off = seq0_off + 8;
        write_u16(&mut bad, oam0_off + 4, 12);
        assert!(parse_at(&bad, base).is_err());

        // 6. Unaligned palette_ptr (not on 32-byte grid)
        let mut bad = good_rom.clone();
        let a1 = base + HEADER_SIZE + ANIM_SIZE;
        let pal1_ptr = u32_at(&bad, a1 + 8).unwrap();
        write_u32(&mut bad, a1 + 8, pal1_ptr - 4);
        assert!(parse_at(&bad, base).is_err());

        // 7. n_oam exceeds MAX_OAM_PER_FRAME
        let mut bad = good_rom.clone();
        let f0 = base + HEADER_SIZE + 2 * ANIM_SIZE;
        write_u32(&mut bad, f0 + 16, (MAX_OAM_PER_FRAME + 1) as u32);
        assert!(parse_at(&bad, base).is_err());

        // 8. Truncated before pal_end
        let trunc = &good_rom[..bank_end - 4];
        assert!(parse_at(trunc, base).is_err());
        assert!(scan_vv_sprite_banks(trunc).is_empty());

        // 9. validate_in_rom rejects wrong size or offset
        assert!(validate_in_rom(&good_rom, base, bank_end - base - 4).is_err());
        assert!(validate_in_rom(&good_rom, base + 4, bank_end - base - 4).is_err());
    }
}
