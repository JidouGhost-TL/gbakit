//! Griptonite / Amaze Entertainment BG / Screen Mode-3 container
//! parser, symmetric writer, and ROM scanner (`studio.griptonite-bg-m3`).
//!
//! Layout (4-byte aligned container):
//! - `+0x00`: `u8 flags`
//!   - bits `0..2`: palette type (`0` = none, `1` = 512B 256-color BGR555, `2` = 32B 16-color BGR555)
//!   - bits `2..5`: tilemap flags (`0x08`/`0x18` = regular 2B/tile or 1B/tile if `attr==1`, `0x10` = affine 1B/tile)
//!   - bits `5..7`: compression mode `((flags & 0x7F) >> 5)` (must be `3` for Mode-3)
//!   - bit `7`: 8bpp / screen flag
//! - `+0x01`: `u8 attr` (`0x00` = standard, `0x01` = 1B/tile map)
//! - `+0x02`: optional BGR555 palette (`0`, `32`, or `512` bytes)
//! - optional tilemap: `u16 width`, `u16 height` (`1..=256`), `align4(width * height * entry_size)` bytes
//! - `4n + 2`: `u16 compressed_len` — exact byte length of the Mode-3 payload (multiple of 4, `>= 16`)
//! - `4n`: Griptonite Mode-3 payload (`gba_compress::decode_griptonite_m3`), terminating cleanly with
//!   `consumed == compressed_len`.

use formatkit_core::{u16_at, u32_at, Error, Result};
use gba_compress::{decode_griptonite_m3, GRIPTONITE_M3_MAX_DICT, GRIPTONITE_M3_MAX_OUTPUT};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_GRIPTONITE_BG_M3};

/// Minimum compressed Mode-3 payload length in bytes.
const MIN_M3_COMP_LEN: usize = 16;

/// Minimum decoded tile byte length required for BG Mode-3 containers.
const MIN_M3_UNPACKED_LEN: usize = 32;

/// Maximum tilemap width or height in tiles.
const MAX_TILEMAP_DIM: usize = 256;

/// Maximum aligned tilemap entry data length in bytes (`0x2000` = 8 KiB).
const MAX_TILEMAP_DATA_BYTES: usize = 0x2000;

/// Optional inline tilemap embedded in a [`GriptoniteBgM3Container`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GriptoniteBgTilemap {
    /// Tilemap width in tiles (`1..=256`).
    pub width: u16,
    /// Tilemap height in tiles (`1..=256`).
    pub height: u16,
    /// Entry size in bytes (`1` for affine/byte map, `2` for regular screenblock entries).
    pub entry_size: u8,
    /// Raw tilemap entries padded to a 4-byte multiple (`len == align4(w * h * entry_size)`).
    pub data: Vec<u8>,
}

/// Parsed Griptonite BG / Screen Mode-3 container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GriptoniteBgM3Container {
    /// Container flags byte (`+0x00`).
    pub flags: u8,
    /// Container attribute byte (`+0x01`, `0` or `1`).
    pub attr: u8,
    /// Optional inline BGR555 palette (`0`, `32`, or `512` bytes).
    pub palette: Vec<u8>,
    /// Optional inline tilemap.
    pub tilemap: Option<GriptoniteBgTilemap>,
    /// Exact compressed byte length of the Mode-3 payload (`u16` at `4n+2`).
    pub m3_comp_len: u16,
    /// Raw Mode-3 compressed payload bytes (`len == m3_comp_len`).
    pub m3_payload: Vec<u8>,
    /// Verified uncompressed byte length of the Mode-3 payload.
    pub m3_uncomp_len: usize,
    /// Exact consumed byte length of the entire container.
    pub consumed_end: usize,
}

impl GriptoniteBgM3Container {
    /// Exact consumed byte length of this container.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Decompress the embedded Mode-3 tile payload.
    pub fn decode_tiles(&self) -> Result<Vec<u8>> {
        let outcome = decode_griptonite_m3(&self.m3_payload, GRIPTONITE_M3_MAX_OUTPUT)?;
        Ok(outcome.bytes)
    }

    /// Serialize this container back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(self.consumed_end);
        out.push(self.flags);
        out.push(self.attr);
        out.extend_from_slice(&self.palette);
        if let Some(tm) = &self.tilemap {
            out.extend_from_slice(&tm.width.to_le_bytes());
            out.extend_from_slice(&tm.height.to_le_bytes());
            out.extend_from_slice(&tm.data);
        }
        out.extend_from_slice(&self.m3_comp_len.to_le_bytes());
        out.extend_from_slice(&self.m3_payload);
        Ok(out)
    }
}

#[inline]
fn prefilter_raw_m3(slice: &[u8]) -> bool {
    if slice.len() < MIN_M3_COMP_LEN {
        return false;
    }
    let Ok(w) = u32_at(slice, 0) else {
        return false;
    };
    let dict_len = (w & 0xFF) as usize;
    let esc = (w >> 8) & 0xFF;
    let dist_extra = (w >> 16) & 0xFF;
    let prefix_bits = (w >> 24) & 0xFF;
    dict_len != 0
        && (dict_len & 3) == 0
        && dict_len <= GRIPTONITE_M3_MAX_DICT
        && prefix_bits <= 8
        && dist_extra <= 16
        && esc < (1u32 << prefix_bits)
}

#[inline]
fn palette_len_from_flags(flags: u8) -> Option<usize> {
    match flags & 3 {
        0 => Some(0),
        1 => Some(0x200),
        2 => Some(0x20),
        _ => None,
    }
}

fn try_parse_m3_at(slice: &[u8], u16_off: usize) -> Option<(u16, Vec<u8>, usize, usize)> {
    let comp_len_u16 = u16_at(slice, u16_off).ok()?;
    let comp_len = usize::from(comp_len_u16);
    if comp_len < MIN_M3_COMP_LEN || (comp_len & 3) != 0 {
        return None;
    }
    let m3_start = u16_off.checked_add(2)?;
    let m3_end = m3_start.checked_add(comp_len)?;
    if m3_end > slice.len() {
        return None;
    }
    let payload = &slice[m3_start..m3_end];
    if !prefilter_raw_m3(payload) {
        return None;
    }
    let outcome = decode_griptonite_m3(payload, GRIPTONITE_M3_MAX_OUTPUT).ok()?;
    if outcome.consumed != comp_len || outcome.bytes.len() < MIN_M3_UNPACKED_LEN {
        return None;
    }
    Some((comp_len_u16, payload.to_vec(), outcome.bytes.len(), m3_end))
}

fn try_parse_with_tilemap(
    slice: &[u8],
    flags: u8,
    attr: u8,
    pal_len: usize,
    entry_size: u8,
) -> Option<GriptoniteBgM3Container> {
    let tm_hdr_off = 2usize.checked_add(pal_len)?;
    let w = u16_at(slice, tm_hdr_off).ok()?;
    let h = u16_at(slice, tm_hdr_off.checked_add(2)?).ok()?;
    let w_us = usize::from(w);
    let h_us = usize::from(h);
    if !(1..=MAX_TILEMAP_DIM).contains(&w_us) || !(1..=MAX_TILEMAP_DIM).contains(&h_us) {
        return None;
    }
    let raw_tm_bytes = w_us.checked_mul(h_us)?.checked_mul(usize::from(entry_size))?;
    let tm_bytes = align_up_4(raw_tm_bytes);
    if tm_bytes == 0 || tm_bytes > MAX_TILEMAP_DATA_BYTES {
        return None;
    }
    let tm_data_start = tm_hdr_off.checked_add(4)?;
    let u16_off = tm_data_start.checked_add(tm_bytes)?;
    if u16_off > slice.len() {
        return None;
    }
    let (m3_comp_len, m3_payload, m3_uncomp_len, consumed_end) = try_parse_m3_at(slice, u16_off)?;
    Some(GriptoniteBgM3Container {
        flags,
        attr,
        palette: slice[2..tm_hdr_off].to_vec(),
        tilemap: Some(GriptoniteBgTilemap {
            width: w,
            height: h,
            entry_size,
            data: slice[tm_data_start..u16_off].to_vec(),
        }),
        m3_comp_len,
        m3_payload,
        m3_uncomp_len,
        consumed_end,
    })
}

/// Parse and verify a Griptonite BG / Screen Mode-3 container starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<GriptoniteBgM3Container> {
    if slice.len() < 2 + 2 + MIN_M3_COMP_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: 2 + 2 + MIN_M3_COMP_LEN,
            available: slice.len(),
        });
    }
    let flags = slice[0];
    let attr = slice[1];
    if ((flags & 0x7F) >> 5) != 3 || attr > 1 {
        return Err(Error::InvalidField {
            what: "Griptonite BG Mode-3 header",
            value: u64::from(flags) | (u64::from(attr) << 8),
        });
    }
    let Some(pal_len) = palette_len_from_flags(flags) else {
        return Err(Error::InvalidField {
            what: "Griptonite BG Mode-3 palette type",
            value: u64::from(flags & 3),
        });
    };
    let Some(after_pal) = 2usize.checked_add(pal_len) else {
        return Err(Error::InvalidField {
            what: "Griptonite BG Mode-3 palette length",
            value: pal_len as u64,
        });
    };
    if after_pal > slice.len() {
        return Err(Error::Truncated {
            offset: 2,
            needed: pal_len,
            available: slice.len().saturating_sub(2),
        });
    }

    let tm_flags = flags & 0x1C;

    // 1. No tilemap
    if attr == 0 && tm_flags != 0x08 && tm_flags != 0x18 {
        if let Some((m3_comp_len, m3_payload, m3_uncomp_len, consumed_end)) =
            try_parse_m3_at(slice, after_pal)
        {
            return Ok(GriptoniteBgM3Container {
                flags,
                attr,
                palette: slice[2..after_pal].to_vec(),
                tilemap: None,
                m3_comp_len,
                m3_payload,
                m3_uncomp_len,
                consumed_end,
            });
        }
    }

    // 2. Regular 2B/tile map
    if attr == 0 && (tm_flags == 0x08 || tm_flags == 0x18) {
        if let Some(c) = try_parse_with_tilemap(slice, flags, attr, pal_len, 2) {
            return Ok(c);
        }
    }

    // 3. Affine / 1B/tile map
    if tm_flags == 0x08 || tm_flags == 0x10 || tm_flags == 0x18 {
        if let Some(c) = try_parse_with_tilemap(slice, flags, attr, pal_len, 1) {
            return Ok(c);
        }
    }

    Err(Error::InvalidField {
        what: "Griptonite BG Mode-3 container",
        value: u64::from(flags) | (u64::from(attr) << 8),
    })
}

/// Locate the enclosing 4-byte-aligned BG header backwards from `u16_off` (at `4n+2`).
/// Returns `(hdr_off, has_tilemap)` if a strict BG header gate matches.
fn find_bg_header_before(rom: &[u8], u16_off: usize, min_off: usize) -> Option<(usize, bool)> {
    const PAL_LENS: [usize; 3] = [0, 0x200, 0x20];

    // 1. No tilemap
    for (pt, &pl) in PAL_LENS.iter().enumerate() {
        if let Some(ho) = u16_off.checked_sub(pl).and_then(|v| v.checked_sub(2)) {
            if ho >= min_off {
                let fl = rom[ho];
                let attr = rom[ho + 1];
                let tm_flags = fl & 0x1C;
                if attr == 0
                    && usize::from(fl & 3) == pt
                    && ((fl & 0x7F) >> 5) == 3
                    && tm_flags != 0x08
                    && tm_flags != 0x18
                {
                    return Some((ho, false));
                }
            }
        }
    }

    // 2. With tilemap (2B/tile or 1B/tile)
    let mut tm_bytes = 4usize;
    while tm_bytes <= MAX_TILEMAP_DATA_BYTES {
        let Some(wh_off) = u16_off.checked_sub(tm_bytes).and_then(|v| v.checked_sub(4)) else {
            break;
        };
        if wh_off < min_off.saturating_add(2) {
            break;
        }
        let w = usize::from(u16_at(rom, wh_off).ok()?);
        let h = usize::from(u16_at(rom, wh_off + 2).ok()?);
        if (1..=MAX_TILEMAP_DIM).contains(&w) && (1..=MAX_TILEMAP_DIM).contains(&h) {
            let sz2 = align_up_4(w * h * 2);
            let sz1 = align_up_4(w * h);
            if sz2 == tm_bytes || sz1 == tm_bytes {
                for (pt, &pl) in PAL_LENS.iter().enumerate() {
                    if let Some(ho) = wh_off.checked_sub(pl).and_then(|v| v.checked_sub(2)) {
                        if ho >= min_off {
                            let fl = rom[ho];
                            let attr = rom[ho + 1];
                            let tm_flags = fl & 0x1C;
                            if attr <= 1
                                && usize::from(fl & 3) == pt
                                && ((fl & 0x7F) >> 5) == 3
                            {
                                let ok_2b = sz2 == tm_bytes
                                    && attr == 0
                                    && (tm_flags == 0x08 || tm_flags == 0x18);
                                let ok_1b = sz1 == tm_bytes
                                    && (tm_flags == 0x08 || tm_flags == 0x10 || tm_flags == 0x18);
                                if ok_2b || ok_1b {
                                    return Some((ho, true));
                                }
                            }
                        }
                    }
                }
            }
        }
        tm_bytes += 4;
    }

    None
}

/// Scan a GBA ROM image for verified Griptonite BG / Screen Mode-3 containers.
pub fn scan_griptonite_bg_m3(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    let mut off = 0x100usize;
    let mut last_end = 0x100usize;

    while off
        .checked_add(MIN_M3_COMP_LEN)
        .is_some_and(|end| end <= rom.len())
    {
        if prefilter_raw_m3(&rom[off..]) {
            let u16_off = off - 2;
            if let Ok(comp_len_u16) = u16_at(rom, u16_off) {
                let comp_len = usize::from(comp_len_u16);
                if comp_len >= MIN_M3_COMP_LEN && (comp_len & 3) == 0 {
                    if let Some(end) = off.checked_add(comp_len) {
                        if end <= rom.len() {
                            if let Ok(outcome) =
                                decode_griptonite_m3(&rom[off..end], GRIPTONITE_M3_MAX_OUTPUT)
                            {
                                if outcome.consumed == comp_len
                                    && outcome.bytes.len() >= MIN_M3_UNPACKED_LEN
                                {
                                    if let Some((hdr_off, has_tilemap)) =
                                        find_bg_header_before(rom, u16_off, last_end)
                                    {
                                        if let Ok(parsed) = parse(&rom[hdr_off..end]) {
                                            let size = end - hdr_off;
                                            if parsed.consumed_end() == size {
                                                found.push(DetectedFormatExtent {
                                                    format_id: FORMAT_ID_GRIPTONITE_BG_M3,
                                                    subkind: if has_tilemap {
                                                        "griptonite_bg_m3_map"
                                                    } else {
                                                        "griptonite_bg_m3"
                                                    },
                                                    offset: hdr_off,
                                                    size,
                                                });
                                                last_end = end;
                                                off = end;
                                                continue;
                                            }
                                        }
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

    // Pass 2: Multi-chunk Griptonite Mode-3 tile banks (e.g. LOTR: Return of the King,
    // The Sims: Bustin' Out, The Sims JP).
    // Header: `[0x00, bpp_mode (1=4bpp, 2=8bpp), u16 chunk_tiles]`, followed by `count`
    // 8-byte descriptors `(u16 flags, u16 tile_count, u32 rel_offset)` where
    // `rel_offset[0] == 4 + count * 8`, and each `flags == 6` chunk decodes cleanly via
    // `decode_griptonite_m3` to `tile_count * tile_bytes`.
    let banks = scan_griptonite_m3_banks(rom);
    if !banks.is_empty() {
        for bank in banks {
            let b_end = bank.offset + bank.size;
            let overlaps = found
                .iter()
                .any(|e| e.offset < b_end && bank.offset < e.offset + e.size);
            if !overlaps {
                found.push(bank);
            }
        }
        found.sort_by_key(|e| e.offset);
    }

    found
}

/// Scan `rom` for Griptonite multi-chunk Mode-3 tile banks (`[0x00, 1|2, u16 chunk_tiles]`).
pub fn scan_griptonite_m3_banks(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    if rom.len() < 0x100 + 28 {
        return found;
    }

    let mut off = 0x100usize;
    while off + 28 <= rom.len() {
        if rom[off] == 0x00 && (rom[off + 1] == 0x01 || rom[off + 1] == 0x02) {
            let chunk_tiles = u16::from_le_bytes([rom[off + 2], rom[off + 3]]);
            let flags0 = u16::from_le_bytes([rom[off + 4], rom[off + 5]]);
            let off0 = u32::from_le_bytes([rom[off + 8], rom[off + 9], rom[off + 10], rom[off + 11]])
                as usize;
            if (16..=2048).contains(&chunk_tiles)
                && (flags0 == 6 || flags0 == 0)
                && off0 >= 12
                && (off0 - 4).is_multiple_of(8)
            {
                let count = (off0 - 4) / 8;
                if (1..=64).contains(&count) && off + off0 + MIN_M3_COMP_LEN <= rom.len() {
                    let tile_bytes = if rom[off + 1] == 0x01 { 32usize } else { 64usize };
                    if let Some(total_size) =
                        validate_m3_bank(&rom[off..], count, tile_bytes)
                    {
                        found.push(DetectedFormatExtent {
                            format_id: FORMAT_ID_GRIPTONITE_BG_M3,
                            subkind: "griptonite_m3_bank",
                            offset: off,
                            size: total_size,
                        });
                        off = align_up_4(off + total_size.max(4));
                        continue;
                    }
                }
            }
        }
        off += 4;
    }

    found
}

/// Validate a Griptonite multi-chunk Mode-3 tile bank starting at `slice[0]`, returning its
/// exact consumed byte length on success.
pub fn validate_m3_bank_slice(slice: &[u8]) -> Result<usize> {
    if slice.len() < 28 || slice[0] != 0x00 || (slice[1] != 0x01 && slice[1] != 0x02) {
        return Err(Error::InvalidField {
            what: "Griptonite M3 bank header",
            value: u64::from(slice.first().copied().unwrap_or(0)),
        });
    }
    let chunk_tiles = u16_at(slice, 2)?;
    let off0 = u32_at(slice, 8)? as usize;
    if !(16..=2048).contains(&chunk_tiles) || off0 < 12 || !(off0 - 4).is_multiple_of(8) {
        return Err(Error::InvalidField {
            what: "Griptonite M3 bank table offset",
            value: off0 as u64,
        });
    }
    let count = (off0 - 4) / 8;
    if !(1..=64).contains(&count) {
        return Err(Error::InvalidField {
            what: "Griptonite M3 bank chunk count",
            value: count as u64,
        });
    }
    let tile_bytes = if slice[1] == 0x01 { 32usize } else { 64usize };
    validate_m3_bank(slice, count, tile_bytes).ok_or(Error::InvalidField {
        what: "Griptonite M3 bank payload validation",
        value: count as u64,
    })
}

fn validate_m3_bank(slice: &[u8], count: usize, tile_bytes: usize) -> Option<usize> {
    let mut prev_off = 0usize;
    let mut m3_chunks = 0usize;
    let mut entries: Vec<(u16, usize, usize)> = Vec::with_capacity(count);

    for i in 0..count {
        let base = 4 + i * 8;
        let flags = u16_at(slice, base).ok()?;
        let tiles = usize::from(u16_at(slice, base + 2).ok()?);
        let rel_off = u32_at(slice, base + 4).ok()? as usize;
        if (flags != 6 && flags != 0) || tiles == 0 || tiles > 4096 {
            return None;
        }
        if i == 0 {
            if rel_off != 4 + count * 8 {
                return None;
            }
        } else if rel_off <= prev_off {
            return None;
        }
        if rel_off >= slice.len() {
            return None;
        }
        prev_off = rel_off;
        entries.push((flags, tiles, rel_off));
    }

    let mut bank_end = 0usize;
    for i in 0..count {
        let (flags, tiles, rel_off) = entries[i];
        let expected_uncomp = tiles.checked_mul(tile_bytes)?;
        if expected_uncomp > GRIPTONITE_M3_MAX_OUTPUT {
            return None;
        }
        let next_off = if i + 1 < count {
            entries[i + 1].2
        } else {
            slice.len()
        };
        if flags == 6 {
            let chunk = slice.get(rel_off..next_off)?;
            if !prefilter_raw_m3(chunk) {
                return None;
            }
            let outcome = decode_griptonite_m3(chunk, expected_uncomp).ok()?;
            if outcome.bytes.len() != expected_uncomp || outcome.consumed < MIN_M3_COMP_LEN {
                return None;
            }
            let consumed_end = align_up_4(rel_off + outcome.consumed).min(slice.len());
            if i + 1 < count && consumed_end != next_off {
                return None;
            }
            bank_end = consumed_end;
            m3_chunks += 1;
        } else {
            let raw_end = align_up_4(rel_off + expected_uncomp);
            if raw_end > slice.len() {
                return None;
            }
            if i + 1 < count && raw_end != next_off {
                return None;
            }
            bank_end = raw_end;
        }
    }

    if m3_chunks == 0 || bank_end < 32 {
        return None;
    }
    Some(bank_end)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gba_compress::encode_griptonite_m3;

    fn build_bg_container(
        flags: u8,
        attr: u8,
        pal: &[u8],
        tilemap: Option<(u16, u16, &[u8])>,
        raw_tiles: &[u8],
    ) -> Vec<u8> {
        let m3 = encode_griptonite_m3(raw_tiles).unwrap();
        let mut buf = Vec::new();
        buf.push(flags);
        buf.push(attr);
        buf.extend_from_slice(pal);
        if let Some((w, h, tm)) = tilemap {
            buf.extend_from_slice(&w.to_le_bytes());
            buf.extend_from_slice(&h.to_le_bytes());
            buf.extend_from_slice(tm);
        }
        buf.extend_from_slice(&(m3.len() as u16).to_le_bytes());
        buf.extend_from_slice(&m3);
        buf
    }

    #[test]
    fn roundtrip_no_tilemap_and_with_tilemap() {
        let tiles1 = [0x11u8, 0x22, 0x33, 0x44].repeat(32);
        let tiles2 = [0xAAu8, 0xBB, 0x00, 0x00].repeat(40);
        let tiles3 = [0x55u8, 0x66, 0x77, 0x88].repeat(24);

        // 1. 16-color palette (32B), no tilemap, Mode-3: flags = (3 << 5) | 2 = 0x62
        let pal16 = vec![0x34u8; 32];
        let c1 = build_bg_container(0x62, 0x00, &pal16, None, &tiles1);

        // 2. 256-color palette (512B), 2B/tile 32x20 map, 8bpp screen flag: flags = 0x80 | (3 << 5) | 0x18 | 1 = 0xF9
        let pal256 = vec![0x12u8; 512];
        let tm2 = vec![0x01u8; 32 * 20 * 2];
        let c2 = build_bg_container(0xF9, 0x00, &pal256, Some((32, 20, &tm2)), &tiles2);

        // 3. No palette (0B), affine 1B/tile 16x16 map: flags = (3 << 5) | 0x10 | 0 = 0x70, attr = 0x01
        let tm1 = vec![0x07u8; 16 * 16];
        let c3 = build_bg_container(0x70, 0x01, &[], Some((16, 16, &tm1)), &tiles3);

        let mut rom = vec![0u8; 0x200];
        let off1 = rom.len();
        rom.extend_from_slice(&c1);
        let off2 = rom.len();
        rom.extend_from_slice(&c2);
        let off3 = rom.len();
        rom.extend_from_slice(&c3);
        rom.extend_from_slice(&[0u8; 0x40]);

        let found = scan_griptonite_bg_m3(&rom);
        assert_eq!(found.len(), 3);

        assert_eq!(found[0].format_id, FORMAT_ID_GRIPTONITE_BG_M3);
        assert_eq!(found[0].subkind, "griptonite_bg_m3");
        assert_eq!(found[0].offset, off1);
        assert_eq!(found[0].size, c1.len());

        assert_eq!(found[1].format_id, FORMAT_ID_GRIPTONITE_BG_M3);
        assert_eq!(found[1].subkind, "griptonite_bg_m3_map");
        assert_eq!(found[1].offset, off2);
        assert_eq!(found[1].size, c2.len());

        assert_eq!(found[2].format_id, FORMAT_ID_GRIPTONITE_BG_M3);
        assert_eq!(found[2].subkind, "griptonite_bg_m3_map");
        assert_eq!(found[2].offset, off3);
        assert_eq!(found[2].size, c3.len());

        let p1 = parse(&c1).unwrap();
        assert_eq!(p1.to_bytes().unwrap(), c1);
        assert_eq!(p1.decode_tiles().unwrap(), tiles1);
        assert!(p1.tilemap.is_none());

        let p2 = parse(&c2).unwrap();
        assert_eq!(p2.to_bytes().unwrap(), c2);
        assert_eq!(p2.decode_tiles().unwrap(), tiles2);
        assert_eq!(p2.tilemap.as_ref().unwrap().entry_size, 2);

        let p3 = parse(&c3).unwrap();
        assert_eq!(p3.to_bytes().unwrap(), c3);
        assert_eq!(p3.decode_tiles().unwrap(), tiles3);
        assert_eq!(p3.tilemap.as_ref().unwrap().entry_size, 1);
    }

    #[test]
    fn rejects_bare_m3_without_valid_bg_header_and_malformed_inputs() {
        let tiles = [0x11u8, 0x22, 0x33, 0x44].repeat(32);
        let m3 = encode_griptonite_m3(&tiles).unwrap();

        // Bare u16_len + Mode-3 without a valid BG header before it must be rejected by strict gate.
        let mut rom = vec![0u8; 0x200];
        rom[0x1FE..0x200].copy_from_slice(&(m3.len() as u16).to_le_bytes());
        rom.extend_from_slice(&m3);
        assert!(scan_griptonite_bg_m3(&rom).is_empty());

        // Malformed / truncated parse calls
        assert!(parse(&[]).is_err());
        assert!(parse(&[0x60; 10]).is_err());
        assert!(parse(&[0x00; 64]).is_err());
        assert!(scan_griptonite_bg_m3(&[]).is_empty());
        assert!(scan_griptonite_bg_m3(&vec![0u8; 4096]).is_empty());
    }

    #[test]
    fn scans_and_validates_multichunk_m3_tile_bank() {
        let chunk0_tiles = [0x11u8, 0x22, 0x33, 0x44].repeat(32); // 128 B = 4 4bpp tiles
        let chunk1_tiles = [0xAAu8, 0xBB, 0xCC, 0xDD].repeat(24); // 96 B = 3 4bpp tiles
        let m3_0 = encode_griptonite_m3(&chunk0_tiles).expect("encode m3 0");
        let m3_1 = encode_griptonite_m3(&chunk1_tiles).expect("encode m3 1");

        let off0 = 4 + 2 * 8; // 0x14
        let off1 = align_up_4(off0 + m3_0.len());
        let mut bank = Vec::new();
        bank.extend_from_slice(&[0x00, 0x01]); // 4bpp mode
        bank.extend_from_slice(&1024u16.to_le_bytes()); // chunk_tiles
        // entry 0
        bank.extend_from_slice(&6u16.to_le_bytes());
        bank.extend_from_slice(&4u16.to_le_bytes());
        bank.extend_from_slice(&(off0 as u32).to_le_bytes());
        // entry 1
        bank.extend_from_slice(&6u16.to_le_bytes());
        bank.extend_from_slice(&3u16.to_le_bytes());
        bank.extend_from_slice(&(off1 as u32).to_le_bytes());
        assert_eq!(bank.len(), off0);
        bank.extend_from_slice(&m3_0);
        while bank.len() < off1 {
            bank.push(0);
        }
        bank.extend_from_slice(&m3_1);
        while !bank.len().is_multiple_of(4) {
            bank.push(0);
        }

        let mut rom = vec![0u8; 0x200];
        rom.extend_from_slice(&bank);
        rom.extend_from_slice(&[0u8; 0x40]);

        let found = scan_griptonite_bg_m3(&rom);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].offset, 0x200);
        assert_eq!(found[0].size, bank.len());
        assert_eq!(found[0].subkind, "griptonite_m3_bank");
        assert_eq!(validate_m3_bank_slice(&bank).expect("validate"), bank.len());
    }
}
