//! Digital Eclipse GBA sprite-bank (`studio.digitaleclipse-sprite-bank`) and
//! multi-layer BG level-table (`studio.digitaleclipse-level-table`) parsers,
//! decoders, symmetric serializers, and ROM scanners.
//!
//! Both formats support single-game ROMs (`bank_base = 0`) and 32 MiB
//! bank-switched multicarts (`bank_base = 0x0100_0000`, where internal ROM
//! pointers remain relative to `0x0800_0000` within each 16 MiB bank).

use std::collections::{BTreeMap, HashSet};

use formatkit_core::{u16_at, u32_at, Error, Result};

use super::{
    DetectedFormatExtent, FORMAT_ID_DE_LEVEL_TABLE, FORMAT_ID_DE_SPRITE_BANK,
};

/// GBA Wait State 0 ROM bus base address.
pub const ROM_BASE: u32 = 0x0800_0000;
/// 16 MiB bank window size for bank-switched 32 MiB multicarts.
pub const BANK_WINDOW: usize = 0x0100_0000;

/// Byte size of `SpriteBankHeader` (`num_anims: u32` + `anim_table_ptr: u32`).
pub const SPRITE_HEADER_SIZE: usize = 8;
/// Byte size of one `AnimEntry`.
pub const ANIM_ENTRY_SIZE: usize = 8;
/// Byte size of one `FrameEntry`.
pub const FRAME_ENTRY_SIZE: usize = 16;
/// Byte size of one `FrameDesc`.
pub const FRAME_DESC_SIZE: usize = 24;
/// Byte size of one `ImageStruct`.
pub const IMAGE_STRUCT_SIZE: usize = 24;
/// Byte size of one `OamPart`.
pub const OAM_PART_SIZE: usize = 20;

/// Byte stride of one `DeLevelEntry` descriptor (`0x68`).
pub const LEVEL_ENTRY_STRIDE: usize = 0x68;
/// Byte size of a 256-color GBA RGB555 palette.
pub const LEVEL_PALETTE_SIZE: usize = 512;
/// Maximum contiguous span size for a single BG object (`1 MiB`).
const MAX_LEVEL_OBJ_SPAN: usize = 0x0010_0000;

/// Decode GBA OAM `(shape, size_code)` into `(width_px, height_px)`.
#[must_use]
pub const fn oam_dims(shape: u16, size_code: u16) -> Option<(usize, usize)> {
    match (shape, size_code) {
        (0, 0) => Some((8, 8)),
        (0, 1) => Some((16, 16)),
        (0, 2) => Some((32, 32)),
        (0, 3) => Some((64, 64)),
        (1, 0) => Some((16, 8)),
        (1, 1) => Some((32, 8)),
        (1, 2) => Some((32, 16)),
        (1, 3) => Some((64, 32)),
        (2, 0) => Some((8, 16)),
        (2, 1) => Some((8, 32)),
        (2, 2) => Some((16, 32)),
        (2, 3) => Some((32, 64)),
        _ => None,
    }
}

#[inline]
fn i16_at(data: &[u8], off: usize) -> Result<i16> {
    Ok(u16_at(data, off)? as i16)
}

#[inline]
fn ptr_to_bank_offset(ptr: u32, bank_base: usize, limit_rel: usize) -> Option<usize> {
    if ptr < ROM_BASE {
        return None;
    }
    let rel = (ptr - ROM_BASE) as usize;
    if rel < limit_rel {
        bank_base.checked_add(rel)
    } else {
        None
    }
}

fn bank_bases_for_rom(rom_len: usize) -> &'static [usize] {
    if rom_len > BANK_WINDOW {
        &[0, BANK_WINDOW]
    } else {
        &[0]
    }
}

fn merge_intervals(mut spans: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    if spans.is_empty() {
        return spans;
    }
    spans.sort_unstable();
    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(spans.len());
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
    merged
}

// ===========================================================================
// Format A: studio.digitaleclipse-sprite-bank
// ===========================================================================

/// 8-byte `SpriteBankHeader` terminating a Digital Eclipse sprite bank.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeSpriteBankHeader {
    /// Number of animation entries (`1..=1000`).
    pub num_anims: u32,
    /// Bus pointer to the contiguous `AnimEntry` table.
    pub anim_table_ptr: u32,
}

/// 8-byte animation table entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeAnimEntry {
    /// Number of `FrameEntry` records in this animation (`1..=500`).
    pub num_frames: u32,
    /// ROM file offset of the animation's `FrameEntry` table.
    pub frame_table_offset: usize,
}

/// 20-byte OAM piece descriptor inside an `ImageStruct`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeOamPart {
    pub attr0: u16,
    pub attr1: u16,
    pub attr2: u16,
    pub pad: i16,
    pub x0: i16,
    pub y0: i16,
    pub x1: i16,
    pub y1: i16,
    /// Byte offset into the image's 4bpp tile pool.
    pub tile_byte_offset: u32,
    /// Decoded OAM width in pixels.
    pub width: usize,
    /// Decoded OAM height in pixels.
    pub height: usize,
}

/// Verified `ImageStruct` with its OAM parts and ROM offsets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeSpriteImage {
    /// ROM file offset of this `ImageStruct`.
    pub offset: usize,
    /// ROM file offset of the 32-byte 16-color RGB555 palette.
    pub palette_offset: usize,
    /// ROM file offset of the 4bpp 8x8 tile pool.
    pub tile_data_offset: usize,
    /// ROM file offset of the `OamPart` array.
    pub oam_parts_offset: usize,
    /// Logical sprite width in pixels.
    pub width: u16,
    /// Logical sprite height in pixels.
    pub height: u16,
    /// Metadata width field.
    pub meta_w: u16,
    /// Metadata height field.
    pub meta_h: u16,
    /// Verified OAM pieces (`1..=64`).
    pub oam_parts: Vec<DeOamPart>,
}

/// Parsed Digital Eclipse 4-level contiguous sprite bank.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeSpriteBank {
    /// Bank base offset (`0` or `0x0100_0000`).
    pub bank_base: usize,
    /// Start ROM file offset of the bank (`min` of all referenced sub-structures).
    pub start: usize,
    /// Exclusive end ROM file offset (`hdr_offset + 8`).
    pub end: usize,
    /// ROM file offset of `SpriteBankHeader`.
    pub hdr_offset: usize,
    /// Parsed 8-byte header.
    pub header: DeSpriteBankHeader,
    /// Verified animation entries.
    pub anims: Vec<DeAnimEntry>,
    /// Total frame count across all animations.
    pub total_frames: usize,
    /// Verified unique sprite images referenced by frames in this bank.
    pub images: Vec<DeSpriteImage>,
    /// Exact raw bytes of `[start..end)` for byte-identical round-trip serialization.
    pub raw: Vec<u8>,
}

impl DeSpriteBank {
    /// Exact consumed byte length of this sprite bank (`end - start`).
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.end - self.start
    }

    /// Serialize this sprite bank back into its exact byte-identical ROM slice.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }

    /// Composite a verified sprite image into an RGBA8888 pixel buffer `(rgba, width, height)`.
    pub fn decode_image_rgba(&self, image_index: usize) -> Result<(Vec<u8>, usize, usize)> {
        let img = self.images.get(image_index).ok_or(Error::InvalidField {
            what: "DE sprite image index",
            value: image_index as u64,
        })?;
        let pal_rel = img
            .palette_offset
            .checked_sub(self.start)
            .ok_or(Error::InvalidField {
                what: "DE sprite palette offset",
                value: img.palette_offset as u64,
            })?;
        if pal_rel + 32 > self.raw.len() {
            return Err(Error::Truncated {
                offset: pal_rel,
                needed: 32,
                available: self.raw.len().saturating_sub(pal_rel),
            });
        }

        let mut pal = [[0u8; 4]; 16];
        for (c, slot) in pal.iter_mut().enumerate() {
            let v = u16_at(&self.raw, pal_rel + c * 2)?;
            let r = (((v & 31) as u32) * 255 / 31) as u8;
            let g = ((((v >> 5) & 31) as u32) * 255 / 31) as u8;
            let b = ((((v >> 10) & 31) as u32) * 255 / 31) as u8;
            let a = if c == 0 { 0 } else { 255 };
            *slot = [r, g, b, a];
        }

        let mut max_x = usize::from(img.width).max(1);
        let mut max_y = usize::from(img.height).max(1);
        for part in &img.oam_parts {
            if part.x0 >= 0 {
                let rx = (part.x0 as usize).saturating_add(part.width);
                if rx > max_x {
                    max_x = rx;
                }
            }
            if part.y0 >= 0 {
                let ry = (part.y0 as usize).saturating_add(part.height);
                if ry > max_y {
                    max_y = ry;
                }
            }
        }
        // Cap canvas dimensions against adversarial negative/huge offsets
        if max_x > 2048 || max_y > 2048 {
            return Err(Error::InvalidField {
                what: "DE sprite decoded canvas dimensions",
                value: ((max_x as u64) << 16) | (max_y as u64),
            });
        }

        let tile_rel = img
            .tile_data_offset
            .checked_sub(self.start)
            .ok_or(Error::InvalidField {
                what: "DE sprite tile offset",
                value: img.tile_data_offset as u64,
            })?;

        let mut rgba = vec![0u8; max_x * max_y * 4];
        for part in &img.oam_parts {
            let tx_cnt = part.width / 8;
            let ty_cnt = part.height / 8;
            let mut t_idx = 0usize;
            for ty in 0..ty_cnt {
                for tx in 0..tx_cnt {
                    let tile_base = tile_rel + part.tile_byte_offset as usize + t_idx * 32;
                    if tile_base + 32 > self.raw.len() {
                        return Err(Error::Truncated {
                            offset: tile_base,
                            needed: 32,
                            available: self.raw.len().saturating_sub(tile_base),
                        });
                    }
                    for py in 0..8usize {
                        for px in (0..8usize).step_by(2) {
                            let byte = self.raw[tile_base + py * 4 + (px / 2)];
                            for (sub, nib) in [(0usize, byte & 0x0F), (1usize, (byte >> 4) & 0x0F)]
                            {
                                if nib == 0 {
                                    continue;
                                }
                                let dx = i32::from(part.x0) + (tx * 8 + px + sub) as i32;
                                let dy = i32::from(part.y0) + (ty * 8 + py) as i32;
                                if dx >= 0
                                    && dy >= 0
                                    && (dx as usize) < max_x
                                    && (dy as usize) < max_y
                                {
                                    let idx = ((dy as usize) * max_x + (dx as usize)) * 4;
                                    rgba[idx..idx + 4].copy_from_slice(&pal[nib as usize]);
                                }
                            }
                        }
                    }
                    t_idx += 1;
                }
            }
        }

        Ok((rgba, max_x, max_y))
    }
}

/// Fast non-allocating probe returning `Some((start, end))` for a sprite bank header at `hdr_off`.
fn probe_sprite_bank_at_header(
    rom: &[u8],
    bank_base: usize,
    sub_end: usize,
    hdr_off: usize,
    min_table_offset: usize,
) -> Option<(usize, usize)> {
    if hdr_off + SPRITE_HEADER_SIZE > sub_end {
        return None;
    }
    // Fast MSB pre-filter on anim_table_ptr (must be 0x08xxxxxx)
    if rom[hdr_off + 7] != 0x08 {
        return None;
    }
    let na = u32::from_le_bytes([
        rom[hdr_off],
        rom[hdr_off + 1],
        rom[hdr_off + 2],
        rom[hdr_off + 3],
    ]) as usize;
    let aptr = u32::from_le_bytes([
        rom[hdr_off + 4],
        rom[hdr_off + 5],
        rom[hdr_off + 6],
        rom[hdr_off + 7],
    ]);
    if !(1..=1000).contains(&na) {
        return None;
    }
    let rel_hdr = hdr_off.checked_sub(bank_base)?;
    let anim_bytes = na.checked_mul(ANIM_ENTRY_SIZE)?;
    let expected_rel_toff = rel_hdr.checked_sub(anim_bytes)?;
    if aptr != ROM_BASE.checked_add(expected_rel_toff as u32)? {
        return None;
    }
    let toff = bank_base + expected_rel_toff;
    if toff < min_table_offset {
        return None;
    }

    let nf0 = u32::from_le_bytes([rom[toff], rom[toff + 1], rom[toff + 2], rom[toff + 3]]) as usize;
    let fptr0 = u32::from_le_bytes([
        rom[toff + 4],
        rom[toff + 5],
        rom[toff + 6],
        rom[toff + 7],
    ]);
    if !(1..=500).contains(&nf0) {
        return None;
    }
    let first_foff = ptr_to_bank_offset(fptr0, bank_base, toff - bank_base)?;

    // Verify contiguous AnimEntry chain terminating exactly at toff
    let mut cur_f = first_foff;
    let mut tot_frames = 0usize;
    for i in 0..na {
        let ao = toff + i * ANIM_ENTRY_SIZE;
        let nf = u32::from_le_bytes([rom[ao], rom[ao + 1], rom[ao + 2], rom[ao + 3]]) as usize;
        let fptr = u32::from_le_bytes([rom[ao + 4], rom[ao + 5], rom[ao + 6], rom[ao + 7]]);
        if !(1..=500).contains(&nf) {
            return None;
        }
        if ptr_to_bank_offset(fptr, bank_base, sub_end - bank_base) != Some(cur_f) {
            return None;
        }
        cur_f = cur_f.checked_add(nf.checked_mul(FRAME_ENTRY_SIZE)?)?;
        tot_frames = tot_frames.checked_add(nf)?;
    }
    if cur_f != toff {
        return None;
    }

    let sub_len = sub_end - bank_base;
    let mut min_off = first_foff;
    let mut valid_images: HashSet<usize> = HashSet::new();
    let mut oam_verified = 0usize;

    for fi in 0..tot_frames {
        let dptr = u32::from_le_bytes([
            rom[first_foff + fi * FRAME_ENTRY_SIZE + 4],
            rom[first_foff + fi * FRAME_ENTRY_SIZE + 5],
            rom[first_foff + fi * FRAME_ENTRY_SIZE + 6],
            rom[first_foff + fi * FRAME_ENTRY_SIZE + 7],
        ]);
        let Some(doff) = ptr_to_bank_offset(dptr, bank_base, first_foff - bank_base) else {
            continue;
        };
        if doff < min_off {
            min_off = doff;
        }
        if doff + FRAME_DESC_SIZE > sub_end {
            continue;
        }
        let iptr = u32::from_le_bytes([
            rom[doff + 20],
            rom[doff + 21],
            rom[doff + 22],
            rom[doff + 23],
        ]);
        let Some(ioff) = ptr_to_bank_offset(iptr, bank_base, doff - bank_base) else {
            continue;
        };
        if ioff < min_off {
            min_off = ioff;
        }
        if valid_images.contains(&ioff) || ioff + IMAGE_STRUCT_SIZE > sub_end {
            continue;
        }
        let pal_p = u32::from_le_bytes([rom[ioff], rom[ioff + 1], rom[ioff + 2], rom[ioff + 3]]);
        let tile_p =
            u32::from_le_bytes([rom[ioff + 4], rom[ioff + 5], rom[ioff + 6], rom[ioff + 7]]);
        let noam = u32::from_le_bytes([
            rom[ioff + 8],
            rom[ioff + 9],
            rom[ioff + 10],
            rom[ioff + 11],
        ]) as usize;
        let oam_p = u32::from_le_bytes([
            rom[ioff + 12],
            rom[ioff + 13],
            rom[ioff + 14],
            rom[ioff + 15],
        ]);
        if !(1..=64).contains(&noam) {
            continue;
        }
        let oam_bytes = noam * OAM_PART_SIZE;
        let Some(rel_oam) = (ioff - bank_base).checked_sub(oam_bytes) else {
            continue;
        };
        if oam_p != ROM_BASE + rel_oam as u32 {
            continue;
        }
        let oam_off = bank_base + rel_oam;
        let Some(pal_off) = ptr_to_bank_offset(pal_p, bank_base, sub_len) else {
            continue;
        };
        let Some(tile_off) = ptr_to_bank_offset(tile_p, bank_base, oam_off - bank_base) else {
            continue;
        };
        let tile_bytes_avail = oam_off - tile_off;

        let mut img_ok = true;
        for k in 0..noam {
            let po = oam_off + k * OAM_PART_SIZE;
            let attr0 = u16::from_le_bytes([rom[po], rom[po + 1]]);
            let attr1 = u16::from_le_bytes([rom[po + 2], rom[po + 3]]);
            let tboff =
                u32::from_le_bytes([rom[po + 16], rom[po + 17], rom[po + 18], rom[po + 19]])
                    as usize;
            let shape = (attr0 >> 14) & 3;
            let size_code = (attr1 >> 14) & 3;
            let Some((ow, oh)) = oam_dims(shape, size_code) else {
                img_ok = false;
                break;
            };
            let need = (ow * oh) / 2;
            if tboff.checked_add(need).is_none_or(|e| e > tile_bytes_avail) {
                img_ok = false;
                break;
            }
        }
        if img_ok {
            oam_verified += 1;
            valid_images.insert(ioff);
            if pal_off < min_off {
                min_off = pal_off;
            }
            if tile_off < min_off {
                min_off = tile_off;
            }
        }
    }

    if oam_verified == 0 {
        return None;
    }
    Some((min_off, hdr_off + SPRITE_HEADER_SIZE))
}

/// Parse a Digital Eclipse sprite bank whose `SpriteBankHeader` sits at `hdr_off` within `rom`.
pub fn parse_sprite_bank_at_header(
    rom: &[u8],
    bank_base: usize,
    hdr_off: usize,
) -> Result<DeSpriteBank> {
    let sub_end = rom.len().min(bank_base.saturating_add(BANK_WINDOW));
    if hdr_off < bank_base || hdr_off + SPRITE_HEADER_SIZE > sub_end {
        return Err(Error::Truncated {
            offset: hdr_off,
            needed: SPRITE_HEADER_SIZE,
            available: sub_end.saturating_sub(hdr_off),
        });
    }
    let (start, end) = probe_sprite_bank_at_header(rom, bank_base, sub_end, hdr_off, bank_base)
        .ok_or(Error::InvalidField {
            what: "DE sprite bank header",
            value: hdr_off as u64,
        })?;

    let num_anims = u32_at(rom, hdr_off)?;
    let anim_table_ptr = u32_at(rom, hdr_off + 4)?;

    let na = num_anims as usize;
    let toff = hdr_off - na * ANIM_ENTRY_SIZE;
    let mut anims = Vec::with_capacity(na);
    let mut tot_frames = 0usize;
    for i in 0..na {
        let ao = toff + i * ANIM_ENTRY_SIZE;
        let nf = u32_at(rom, ao)?;
        let fptr = u32_at(rom, ao + 4)?;
        let foff = bank_base + (fptr - ROM_BASE) as usize;
        anims.push(DeAnimEntry {
            num_frames: nf,
            frame_table_offset: foff,
        });
        tot_frames += nf as usize;
    }

    let first_foff = anims[0].frame_table_offset;
    let sub_len = sub_end - bank_base;
    let mut seen_images: HashSet<usize> = HashSet::new();
    let mut images = Vec::new();

    for fi in 0..tot_frames {
        let dptr = u32_at(rom, first_foff + fi * FRAME_ENTRY_SIZE + 4)?;
        let Some(doff) = ptr_to_bank_offset(dptr, bank_base, first_foff - bank_base) else {
            continue;
        };
        if doff + FRAME_DESC_SIZE > sub_end {
            continue;
        }
        let iptr = u32_at(rom, doff + 20)?;
        let Some(ioff) = ptr_to_bank_offset(iptr, bank_base, doff - bank_base) else {
            continue;
        };
        if seen_images.contains(&ioff) || ioff + IMAGE_STRUCT_SIZE > sub_end {
            continue;
        }
        let pal_p = u32_at(rom, ioff)?;
        let tile_p = u32_at(rom, ioff + 4)?;
        let noam = u32_at(rom, ioff + 8)? as usize;
        let oam_p = u32_at(rom, ioff + 12)?;
        let width = u16_at(rom, ioff + 16)?;
        let height = u16_at(rom, ioff + 18)?;
        let meta_w = u16_at(rom, ioff + 20)?;
        let meta_h = u16_at(rom, ioff + 22)?;
        if !(1..=64).contains(&noam) {
            continue;
        }
        let Some(rel_oam) = (ioff - bank_base).checked_sub(noam * OAM_PART_SIZE) else {
            continue;
        };
        if oam_p != ROM_BASE + rel_oam as u32 {
            continue;
        }
        let oam_off = bank_base + rel_oam;
        let Some(pal_off) = ptr_to_bank_offset(pal_p, bank_base, sub_len) else {
            continue;
        };
        let Some(tile_off) = ptr_to_bank_offset(tile_p, bank_base, oam_off - bank_base) else {
            continue;
        };
        let tile_bytes_avail = oam_off - tile_off;

        let mut parts = Vec::with_capacity(noam);
        let mut img_ok = true;
        for k in 0..noam {
            let po = oam_off + k * OAM_PART_SIZE;
            let attr0 = u16_at(rom, po)?;
            let attr1 = u16_at(rom, po + 2)?;
            let attr2 = u16_at(rom, po + 4)?;
            let pad = i16_at(rom, po + 6)?;
            let x0 = i16_at(rom, po + 8)?;
            let y0 = i16_at(rom, po + 10)?;
            let x1 = i16_at(rom, po + 12)?;
            let y1 = i16_at(rom, po + 14)?;
            let tile_byte_offset = u32_at(rom, po + 16)?;
            let Some((ow, oh)) = oam_dims((attr0 >> 14) & 3, (attr1 >> 14) & 3) else {
                img_ok = false;
                break;
            };
            let need = (ow * oh) / 2;
            if (tile_byte_offset as usize)
                .checked_add(need)
                .is_none_or(|e| e > tile_bytes_avail)
            {
                img_ok = false;
                break;
            }
            parts.push(DeOamPart {
                attr0,
                attr1,
                attr2,
                pad,
                x0,
                y0,
                x1,
                y1,
                tile_byte_offset,
                width: ow,
                height: oh,
            });
        }
        if img_ok {
            seen_images.insert(ioff);
            images.push(DeSpriteImage {
                offset: ioff,
                palette_offset: pal_off,
                tile_data_offset: tile_off,
                oam_parts_offset: oam_off,
                width,
                height,
                meta_w,
                meta_h,
                oam_parts: parts,
            });
        }
    }

    Ok(DeSpriteBank {
        bank_base,
        start,
        end,
        hdr_offset: hdr_off,
        header: DeSpriteBankHeader {
            num_anims,
            anim_table_ptr,
        },
        anims,
        total_frames: tot_frames,
        images,
        raw: rom[start..end].to_vec(),
    })
}

/// Validate a Digital Eclipse sprite bank at `[offset .. offset + expected_size)` in `rom`.
pub fn validate_sprite_bank_in_rom(rom: &[u8], offset: usize, expected_size: usize) -> Result<()> {
    if expected_size < SPRITE_HEADER_SIZE {
        return Err(Error::InvalidField {
            what: "DE sprite bank size",
            value: expected_size as u64,
        });
    }
    let end = offset.checked_add(expected_size).ok_or(Error::InvalidField {
        what: "DE sprite bank end overflow",
        value: offset as u64,
    })?;
    if end > rom.len() {
        return Err(Error::Truncated {
            offset,
            needed: end,
            available: rom.len(),
        });
    }
    let bank_base = if offset >= BANK_WINDOW {
        BANK_WINDOW
    } else {
        0
    };
    let hdr_off = end - SPRITE_HEADER_SIZE;
    let bank = parse_sprite_bank_at_header(rom, bank_base, hdr_off)?;
    if bank.start != offset || bank.end != end {
        return Err(Error::InvalidField {
            what: "DE sprite bank span mismatch",
            value: bank.start as u64,
        });
    }
    let repacked = bank.to_bytes()?;
    if repacked != rom[offset..end] {
        return Err(Error::InvalidField {
            what: "DE sprite bank round-trip mismatch",
            value: offset as u64,
        });
    }
    Ok(())
}

/// Scan a GBA ROM image for Digital Eclipse 4-level sprite banks (`studio.digitaleclipse-sprite-bank`).
#[must_use]
pub fn scan_de_sprite_banks(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    let n = rom.len();
    for &bank_base in bank_bases_for_rom(n) {
        let sub_end = n.min(bank_base + BANK_WINDOW);
        let scan_start = bank_base + 0x1000;
        if scan_start + SPRITE_HEADER_SIZE > sub_end {
            continue;
        }
        let mut off = scan_start;
        while off + SPRITE_HEADER_SIZE <= sub_end {
            if let Some((start, end)) =
                probe_sprite_bank_at_header(rom, bank_base, sub_end, off, scan_start)
            {
                found.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_DE_SPRITE_BANK,
                    subkind: "de_sprite_bank",
                    offset: start,
                    size: end - start,
                });
            }
            off += 4;
        }
    }
    found
}

// ===========================================================================
// Format B: studio.digitaleclipse-level-table
// ===========================================================================

/// One 16-byte BG layer descriptor inside a Digital Eclipse `DeLevelEntry`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeBgLayer {
    /// Raw 32-bit ROM bus pointer to 16-bit tilemap (or 0).
    pub map_ptr: u32,
    /// Raw 32-bit ROM bus pointer to 512-byte 256-color RGB555 palette (or 0).
    pub pal_ptr: u32,
    /// Raw 32-bit ROM bus pointer to 4bpp 8x8 tileset (or 0).
    pub tiles_ptr: u32,
    /// Raw 32-bit ROM bus pointer to metatile/collision table (or 0).
    pub col_ptr: u32,
}

/// One `0x68`-byte (104-byte) level descriptor entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeLevelEntry {
    pub level_id: u32,
    pub width_px: u32,
    pub height_px: u32,
    pub bg: [DeBgLayer; 3],
    pub metadata: [u32; 11],
}

impl DeLevelEntry {
    /// Serialize this 104-byte descriptor entry in little-endian wire format.
    pub fn write_to(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.level_id.to_le_bytes());
        out.extend_from_slice(&self.width_px.to_le_bytes());
        out.extend_from_slice(&self.height_px.to_le_bytes());
        for layer in &self.bg {
            out.extend_from_slice(&layer.map_ptr.to_le_bytes());
            out.extend_from_slice(&layer.pal_ptr.to_le_bytes());
            out.extend_from_slice(&layer.tiles_ptr.to_le_bytes());
            out.extend_from_slice(&layer.col_ptr.to_le_bytes());
        }
        for word in &self.metadata {
            out.extend_from_slice(&word.to_le_bytes());
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LevelObjKind {
    Map,
    Tiles,
    Col,
    Pal,
}

/// Parsed Digital Eclipse `0x68`-byte multi-layer BG level table and its referenced extents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeLevelTable {
    pub bank_base: usize,
    pub table_offset: usize,
    pub entries: Vec<DeLevelEntry>,
    pub exact_bg0_matches: usize,
    pub unique_objects: usize,
    /// Merged non-overlapping ROM extents covered by this table and all referenced BG assets.
    pub spans: Vec<(usize, usize)>,
}

impl DeLevelTable {
    /// Byte length of the contiguous descriptor table itself (`entries.len() * 0x68`).
    #[must_use]
    pub fn table_byte_len(&self) -> usize {
        self.entries.len() * LEVEL_ENTRY_STRIDE
    }

    /// Serialize the contiguous `0x68`-byte descriptor table back into exact wire bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(self.table_byte_len());
        for entry in &self.entries {
            entry.write_to(&mut out);
        }
        Ok(out)
    }
}

/// Attempt to parse a Digital Eclipse level table starting at `table_offset` within `bank_base`.
pub fn parse_level_table_at(
    rom: &[u8],
    bank_base: usize,
    table_offset: usize,
) -> Result<DeLevelTable> {
    let sub_end = rom.len().min(bank_base.saturating_add(BANK_WINDOW));
    let sub_len = sub_end.saturating_sub(bank_base);
    if table_offset < bank_base || table_offset + LEVEL_ENTRY_STRIDE * 3 > sub_end {
        return Err(Error::Truncated {
            offset: table_offset,
            needed: LEVEL_ENTRY_STRIDE * 3,
            available: sub_end.saturating_sub(table_offset),
        });
    }

    let lid0 = u32_at(rom, table_offset)?;
    let w0 = u32_at(rom, table_offset + 4)?;
    let h0 = u32_at(rom, table_offset + 8)?;
    let mp0 = u32_at(rom, table_offset + 12)?;
    let pp0 = u32_at(rom, table_offset + 16)?;
    let tp0 = u32_at(rom, table_offset + 20)?;

    if lid0 > 1
        || !(128..=16384).contains(&w0)
        || !(128..=16384).contains(&h0)
        || (w0 & 15) != 0
        || (h0 & 15) != 0
    {
        return Err(Error::InvalidField {
            what: "DE level table first entry",
            value: u64::from(lid0),
        });
    }
    let Some(m0) = ptr_to_bank_offset(mp0, bank_base, sub_len) else {
        return Err(Error::InvalidField {
            what: "DE level table BG0 map_ptr",
            value: u64::from(mp0),
        });
    };
    if ptr_to_bank_offset(pp0, bank_base, sub_len).is_none() {
        return Err(Error::InvalidField {
            what: "DE level table BG0 pal_ptr",
            value: u64::from(pp0),
        });
    }
    let Some(t0) = ptr_to_bank_offset(tp0, bank_base, sub_len) else {
        return Err(Error::InvalidField {
            what: "DE level table BG0 tiles_ptr",
            value: u64::from(tp0),
        });
    };
    let exp_map0 = ((w0 / 16) as usize) * ((h0 / 16) as usize) * 2;
    if t0.checked_sub(m0) != Some(exp_map0) {
        return Err(Error::InvalidField {
            what: "DE level table BG0 map/tiles delta",
            value: u64::from(tp0),
        });
    }

    let mut entries = Vec::new();
    let mut exact_matches = 0usize;
    let mut cur = table_offset;
    let mut idx = 0u32;
    while cur + LEVEL_ENTRY_STRIDE <= sub_end {
        let lid = u32_at(rom, cur)?;
        let w = u32_at(rom, cur + 4)?;
        let h = u32_at(rom, cur + 8)?;
        if lid != lid0 + idx {
            break;
        }
        if !(64..=16384).contains(&w)
            || !(64..=16384).contains(&h)
            || (w & 15) != 0
            || (h & 15) != 0
        {
            break;
        }
        let mut bg = [DeBgLayer {
            map_ptr: 0,
            pal_ptr: 0,
            tiles_ptr: 0,
            col_ptr: 0,
        }; 3];
        for (li, slot) in bg.iter_mut().enumerate() {
            let lo = cur + 0x0C + li * 16;
            let mp = u32_at(rom, lo)?;
            let pp = u32_at(rom, lo + 4)?;
            let tp = u32_at(rom, lo + 8)?;
            let cp = u32_at(rom, lo + 12)?;
            *slot = DeBgLayer {
                map_ptr: mp,
                pal_ptr: pp,
                tiles_ptr: tp,
                col_ptr: cp,
            };
            if li == 0 {
                if let (Some(m_o), Some(t_o)) = (
                    ptr_to_bank_offset(mp, bank_base, sub_len),
                    ptr_to_bank_offset(tp, bank_base, sub_len),
                ) {
                    let exp_map = ((w / 16) as usize) * ((h / 16) as usize) * 2;
                    if t_o.checked_sub(m_o) == Some(exp_map) {
                        exact_matches += 1;
                    }
                }
            }
        }
        let mut metadata = [0u32; 11];
        for (mi, slot) in metadata.iter_mut().enumerate() {
            *slot = u32_at(rom, cur + 0x3C + mi * 4)?;
        }
        entries.push(DeLevelEntry {
            level_id: lid,
            width_px: w,
            height_px: h,
            bg,
            metadata,
        });
        cur += LEVEL_ENTRY_STRIDE;
        idx += 1;
    }

    if entries.len() < 3 || exact_matches < 2 {
        return Err(Error::InvalidField {
            what: "DE level table entry count",
            value: entries.len() as u64,
        });
    }

    // Collect all unique referenced objects and compute exact contiguous sizes
    let mut all_objs: BTreeMap<usize, (LevelObjKind, Option<usize>)> = BTreeMap::new();
    for ent in &entries {
        let exp_map = ((ent.width_px / 16) as usize) * ((ent.height_px / 16) as usize) * 2;
        for (li, layer) in ent.bg.iter().enumerate() {
            if let Some(m_o) = ptr_to_bank_offset(layer.map_ptr, bank_base, sub_len) {
                all_objs
                    .entry(m_o)
                    .or_insert((LevelObjKind::Map, if li == 0 { Some(exp_map) } else { None }));
            }
            if let Some(t_o) = ptr_to_bank_offset(layer.tiles_ptr, bank_base, sub_len) {
                all_objs.entry(t_o).or_insert((LevelObjKind::Tiles, None));
            }
            if let Some(c_o) = ptr_to_bank_offset(layer.col_ptr, bank_base, sub_len) {
                all_objs.entry(c_o).or_insert((LevelObjKind::Col, None));
            }
            if let Some(p_o) = ptr_to_bank_offset(layer.pal_ptr, bank_base, sub_len) {
                all_objs
                    .entry(p_o)
                    .or_insert((LevelObjKind::Pal, Some(LEVEL_PALETTE_SIZE)));
            }
        }
    }

    let sorted_offs: Vec<(usize, LevelObjKind, Option<usize>)> = all_objs
        .into_iter()
        .map(|(o, (k, sz))| (o, k, sz))
        .collect();
    let unique_objects = sorted_offs.len();
    let mut obj_spans = Vec::with_capacity(unique_objects + 1);
    for i in 0..sorted_offs.len() {
        let (o, kind, exp_sz) = sorted_offs[i];
        let nxt = sorted_offs.get(i + 1).map(|&(no, _, _)| no);
        let sz: usize = if kind == LevelObjKind::Pal {
            LEVEL_PALETTE_SIZE.min(sub_end.saturating_sub(o))
        } else if let Some(n_off) = nxt.filter(|&no| no > o && no - o <= MAX_LEVEL_OBJ_SPAN) {
            n_off - o
        } else {
            exp_sz.filter(|&es| o + es <= sub_end).unwrap_or_default()
        };
        if sz > 0 {
            obj_spans.push((o, o + sz));
        }
    }
    obj_spans.push((table_offset, table_offset + entries.len() * LEVEL_ENTRY_STRIDE));

    Ok(DeLevelTable {
        bank_base,
        table_offset,
        entries,
        exact_bg0_matches: exact_matches,
        unique_objects,
        spans: merge_intervals(obj_spans),
    })
}

fn discover_level_tables_in_bank(rom: &[u8], bank_base: usize) -> Vec<DeLevelTable> {
    let sub_end = rom.len().min(bank_base + BANK_WINDOW);
    let scan_start = bank_base + 0x1000;
    if scan_start + LEVEL_ENTRY_STRIDE * 3 > sub_end {
        return Vec::new();
    }
    let mut visited: HashSet<usize> = HashSet::new();
    let mut tables = Vec::new();
    let mut off = scan_start;
    while off + LEVEL_ENTRY_STRIDE * 3 <= sub_end {
        if !visited.contains(&off) {
            // Fast pre-filter before full parse
            let lid0 = u32::from_le_bytes([rom[off], rom[off + 1], rom[off + 2], rom[off + 3]]);
            if lid0 <= 1 {
                let w0 =
                    u32::from_le_bytes([rom[off + 4], rom[off + 5], rom[off + 6], rom[off + 7]]);
                let h0 = u32::from_le_bytes([
                    rom[off + 8],
                    rom[off + 9],
                    rom[off + 10],
                    rom[off + 11],
                ]);
                if (128..=16384).contains(&w0)
                    && (128..=16384).contains(&h0)
                    && (w0 & 15) == 0
                    && (h0 & 15) == 0
                {
                    if let Ok(tbl) = parse_level_table_at(rom, bank_base, off) {
                        for k in 0..tbl.entries.len() {
                            visited.insert(off + k * LEVEL_ENTRY_STRIDE);
                        }
                        tables.push(tbl);
                    }
                }
            }
        }
        off += 4;
    }
    tables
}

/// Validate a Digital Eclipse level-table or level-data extent at `[offset .. offset + expected_size)`.
pub fn validate_level_table_in_rom(rom: &[u8], offset: usize, expected_size: usize) -> Result<()> {
    let end = offset.checked_add(expected_size).ok_or(Error::InvalidField {
        what: "DE level table end overflow",
        value: offset as u64,
    })?;
    if expected_size == 0 || end > rom.len() {
        return Err(Error::Truncated {
            offset,
            needed: end,
            available: rom.len(),
        });
    }
    let bank_base = if offset >= BANK_WINDOW {
        BANK_WINDOW
    } else {
        0
    };

    // Fast path: extent starts directly at the descriptor table itself
    if let Ok(tbl) = parse_level_table_at(rom, bank_base, offset) {
        if tbl.spans.contains(&(offset, end)) {
            let tbl_end = tbl.table_offset + tbl.table_byte_len();
            if tbl.to_bytes()? != rom[tbl.table_offset..tbl_end] {
                return Err(Error::InvalidField {
                    what: "DE level table round-trip mismatch",
                    value: offset as u64,
                });
            }
            return Ok(());
        }
    }

    // Data-extent path: locate owning level table in this bank and verify span ownership + table round-trip
    for tbl in discover_level_tables_in_bank(rom, bank_base) {
        if tbl.spans.contains(&(offset, end)) {
            let tbl_end = tbl.table_offset + tbl.table_byte_len();
            if tbl.to_bytes()? != rom[tbl.table_offset..tbl_end] {
                return Err(Error::InvalidField {
                    what: "DE level table round-trip mismatch",
                    value: tbl.table_offset as u64,
                });
            }
            return Ok(());
        }
    }

    Err(Error::InvalidField {
        what: "DE level table span not found",
        value: offset as u64,
    })
}

/// Scan a GBA ROM image for Digital Eclipse `0x68`-byte level tables and referenced BG data
/// (`studio.digitaleclipse-level-table`).
#[must_use]
pub fn scan_de_level_tables(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    for &bank_base in bank_bases_for_rom(rom.len()) {
        for tbl in discover_level_tables_in_bank(rom, bank_base) {
            for &(s, e) in &tbl.spans {
                let subkind = if s == tbl.table_offset {
                    "de_level_table"
                } else {
                    "de_level_data"
                };
                found.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_DE_LEVEL_TABLE,
                    subkind,
                    offset: s,
                    size: e - s,
                });
            }
        }
    }
    found
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn put_u16(buf: &mut [u8], off: usize, v: u16) {
        buf[off..off + 2].copy_from_slice(&v.to_le_bytes());
    }

    fn put_u32(buf: &mut [u8], off: usize, v: u32) {
        buf[off..off + 4].copy_from_slice(&v.to_le_bytes());
    }

    /// Build a synthetic ROM containing a valid Digital Eclipse 4-level sprite bank.
    fn make_synthetic_sprite_bank_rom() -> (Vec<u8>, usize, usize) {
        let mut rom = vec![0u8; 0x4000];

        // Layout bottom-to-top:
        // 0x1200..0x1220: 16-color RGB555 palette (32B)
        // 0x1220..0x1240: 1x 8x8 4bpp tile (32B)
        // 0x1240..0x1254: 1x OamPart (20B, shape=0 size=0 -> 8x8)
        // 0x1254..0x126C: ImageStruct (24B)
        // 0x126C..0x1284: FrameDesc (24B)
        // 0x1284..0x1294: FrameEntry (16B)
        // 0x1294..0x129C: AnimEntry (8B)
        // 0x129C..0x12A4: SpriteBankHeader (8B)
        let pal_off = 0x1200;
        let tile_off = 0x1220;
        let oam_off = 0x1240;
        let img_off = 0x1254;
        let fdesc_off = 0x126C;
        let fentry_off = 0x1284;
        let anim_off = 0x1294;
        let hdr_off = 0x129C;

        // Palette: color 0 transparent, color 1 pure red (0x001F)
        put_u16(&mut rom, pal_off, 0x0000);
        put_u16(&mut rom, pal_off + 2, 0x001F);

        // Tile: first two pixels = palette index 1 (0x11)
        rom[tile_off] = 0x11;

        // OamPart: shape=0 (square), size=0 (8x8), x0=0, y0=0, tile_byte_offset=0
        put_u16(&mut rom, oam_off, 0x0000); // attr0
        put_u16(&mut rom, oam_off + 2, 0x0000); // attr1
        put_u32(&mut rom, oam_off + 16, 0); // tile_byte_offset

        // ImageStruct
        put_u32(&mut rom, img_off, ROM_BASE + pal_off as u32);
        put_u32(&mut rom, img_off + 4, ROM_BASE + tile_off as u32);
        put_u32(&mut rom, img_off + 8, 1); // noam = 1
        put_u32(&mut rom, img_off + 12, ROM_BASE + oam_off as u32);
        put_u16(&mut rom, img_off + 16, 8); // width
        put_u16(&mut rom, img_off + 18, 8); // height

        // FrameDesc
        put_u32(&mut rom, fdesc_off + 20, ROM_BASE + img_off as u32);

        // FrameEntry
        put_u32(&mut rom, fentry_off + 4, ROM_BASE + fdesc_off as u32);

        // AnimEntry
        put_u32(&mut rom, anim_off, 1); // num_frames = 1
        put_u32(&mut rom, anim_off + 4, ROM_BASE + fentry_off as u32);

        // SpriteBankHeader
        put_u32(&mut rom, hdr_off, 1); // num_anims = 1
        put_u32(&mut rom, hdr_off + 4, ROM_BASE + anim_off as u32);

        (rom, pal_off, hdr_off + SPRITE_HEADER_SIZE)
    }

    #[test]
    fn scan_parse_decode_and_roundtrip_sprite_bank() {
        let (rom, start, end) = make_synthetic_sprite_bank_rom();
        let hits = scan_de_sprite_banks(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].format_id, FORMAT_ID_DE_SPRITE_BANK);
        assert_eq!(hits[0].offset, start);
        assert_eq!(hits[0].size, end - start);

        validate_sprite_bank_in_rom(&rom, start, end - start).expect("validate_sprite_bank_in_rom");

        let bank = parse_sprite_bank_at_header(&rom, 0, end - SPRITE_HEADER_SIZE)
            .expect("parse_sprite_bank_at_header");
        assert_eq!(bank.anims.len(), 1);
        assert_eq!(bank.total_frames, 1);
        assert_eq!(bank.images.len(), 1);
        assert_eq!(bank.to_bytes().unwrap(), &rom[start..end]);

        let (rgba, w, h) = bank.decode_image_rgba(0).expect("decode_image_rgba");
        assert_eq!((w, h), (8, 8));
        // Pixel (0, 0) and (1, 0) are pure red (255, 0, 0, 255)
        assert_eq!(&rgba[0..4], &[255, 0, 0, 255]);
        assert_eq!(&rgba[4..8], &[255, 0, 0, 255]);
        // Pixel (2, 0) is transparent (0, 0, 0, 0)
        assert_eq!(&rgba[8..12], &[0, 0, 0, 0]);
    }

    #[test]
    fn rejects_corrupt_sprite_bank() {
        let (mut rom, start, end) = make_synthetic_sprite_bank_rom();
        // Corrupt OAM tile_byte_offset out of bounds
        put_u32(&mut rom, 0x1240 + 16, 64);
        assert!(scan_de_sprite_banks(&rom).is_empty());
        assert!(validate_sprite_bank_in_rom(&rom, start, end - start).is_err());
    }

    #[test]
    fn scan_parse_and_roundtrip_level_table() {
        let mut rom = vec![0u8; 0x8000];
        let table_off = 0x1200;

        // 3 levels (128x128 -> map = 8*8*2 = 128 bytes)
        let mut data_cur = 0x2000usize;
        for lid in 0..3u32 {
            let map_off = data_cur;
            let tiles_off = map_off + 128;
            let pal_off = tiles_off + 512;
            data_cur = pal_off + 512;

            let eo = table_off + (lid as usize) * LEVEL_ENTRY_STRIDE;
            put_u32(&mut rom, eo, lid);
            put_u32(&mut rom, eo + 4, 128);
            put_u32(&mut rom, eo + 8, 128);
            // BG0
            put_u32(&mut rom, eo + 0x0C, ROM_BASE + map_off as u32);
            put_u32(&mut rom, eo + 0x10, ROM_BASE + pal_off as u32);
            put_u32(&mut rom, eo + 0x14, ROM_BASE + tiles_off as u32);
            put_u32(&mut rom, eo + 0x18, 0);
        }

        let hits = scan_de_level_tables(&rom);
        assert_eq!(hits.len(), 2); // descriptor table + merged contiguous data span
        assert_eq!(hits[0].format_id, FORMAT_ID_DE_LEVEL_TABLE);
        assert_eq!(hits[0].offset, table_off);
        assert_eq!(hits[0].size, 3 * LEVEL_ENTRY_STRIDE);
        assert_eq!(hits[1].offset, 0x2000);
        assert_eq!(hits[1].size, data_cur - 0x2000);

        for hit in &hits {
            validate_level_table_in_rom(&rom, hit.offset, hit.size)
                .expect("validate_level_table_in_rom");
        }

        let tbl = parse_level_table_at(&rom, 0, table_off).expect("parse_level_table_at");
        assert_eq!(tbl.entries.len(), 3);
        assert_eq!(tbl.exact_bg0_matches, 3);
        assert_eq!(
            tbl.to_bytes().unwrap(),
            &rom[table_off..table_off + 3 * LEVEL_ENTRY_STRIDE]
        );
    }

    #[test]
    fn rejects_level_table_with_too_few_entries() {
        let mut rom = vec![0u8; 0x4000];
        let table_off = 0x1200;
        for lid in 0..2u32 {
            let eo = table_off + (lid as usize) * LEVEL_ENTRY_STRIDE;
            put_u32(&mut rom, eo, lid);
            put_u32(&mut rom, eo + 4, 128);
            put_u32(&mut rom, eo + 8, 128);
            put_u32(&mut rom, eo + 0x0C, ROM_BASE + 0x2000 + lid * 0x400);
            put_u32(&mut rom, eo + 0x10, ROM_BASE + 0x2200 + lid * 0x400);
            put_u32(&mut rom, eo + 0x14, ROM_BASE + 0x2080 + lid * 0x400);
        }
        assert!(scan_de_level_tables(&rom).is_empty());
        assert!(parse_level_table_at(&rom, 0, table_off).is_err());
    }
}
