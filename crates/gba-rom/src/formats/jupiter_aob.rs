//! Jupiter GBA `.aob`/`.acl` sprite & OAM animation archive parser, symmetric
//! writer, and ROM scanner (`studio.jupiter-aob`).
//!
//! Structure:
//! - Master AOB Descriptor Table: contiguous 32-byte little-endian entries:
//!   `{ flags_or_stride, oam_frame_ptrs, anim_seq_ptrs, tile_data_ptr, anim_count,
//!      palette_ptr, aob_name_ptr, acl_name_ptr }`.
//! - OAM Frame Pointer Table (`oam_frame_ptrs .. anim_seq_ptrs`): `num_frames`
//!   (`1..=2048`) GBA ROM pointers to hardware OAM frame descriptors:
//!   `u16 num_objs` (`0..=128`) followed by `num_objs * 6` bytes of `(attr0, attr1, attr2)`.
//! - Exact tile sheet byte length is derived from the GBA hardware OAM `(shape, size)`
//!   tile counts across all objects in all frames (`max_tile * (64 if bpp8 else 32)`).
//! - Companion BGR555 palette at `palette_ptr` (`32` bytes for 4bpp, `512` bytes for 8bpp).

use std::collections::HashMap;

use formatkit_core::{u16_at, Error, Result};

use super::{DetectedFormatExtent, FORMAT_ID_JUPITER_AOB};

/// GBA Wait State 0 ROM bus base address.
const ROM_BASE: u32 = 0x0800_0000;
/// Size of one master AOB descriptor record in bytes.
pub const MASTER_ENTRY_SIZE: usize = 32;
/// Maximum OAM frames per AOB entry.
pub const MAX_OAM_FRAMES: usize = 2048;
/// Maximum hardware OAM objects per frame.
pub const MAX_OAM_OBJS: usize = 128;
/// Minimum verified AOB entries required in a ROM.
pub const MIN_AOB_ENTRIES: usize = 2;
/// 4bpp 8x8 GBA tile byte size.
pub const TILE_4BPP_BYTES: usize = 32;
/// 8bpp 8x8 GBA tile byte size.
pub const TILE_8BPP_BYTES: usize = 64;
/// 4bpp 16-color BGR555 palette byte size.
pub const PAL_4BPP_BYTES: usize = 32;
/// 8bpp 256-color BGR555 palette byte size.
pub const PAL_8BPP_BYTES: usize = 512;

/// GBA hardware OAM tile count lookup for `(shape, size)` (`shape` in `0..=2`, `size` in `0..=3`).
///
/// Returns `None` for invalid `shape == 3` or out-of-range values.
#[must_use]
pub const fn oam_tile_count(shape: u16, size: u16) -> Option<usize> {
    match (shape, size) {
        (0, 0) => Some(1),
        (0, 1) => Some(4),
        (0, 2) => Some(16),
        (0, 3) => Some(64),
        (1 | 2, 0) => Some(2),
        (1 | 2, 1) => Some(4),
        (1 | 2, 2) => Some(8),
        (1 | 2, 3) => Some(32),
        _ => None,
    }
}

/// Single GBA hardware OAM object entry (`attr0`, `attr1`, `attr2`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JupiterOamObj {
    pub attr0: u16,
    pub attr1: u16,
    pub attr2: u16,
}

impl JupiterOamObj {
    /// OAM shape field (`attr0 >> 14`, `0=square, 1=wide, 2=tall, 3=invalid`).
    #[must_use]
    pub const fn shape(self) -> u16 {
        (self.attr0 >> 14) & 3
    }

    /// OAM size field (`attr1 >> 14`, `0..=3`).
    #[must_use]
    pub const fn size(self) -> u16 {
        (self.attr1 >> 14) & 3
    }

    /// Returns `true` if bit 13 of `attr0` (256-color / 8bpp mode) is set.
    #[must_use]
    pub const fn is_8bpp(self) -> bool {
        (self.attr0 & 0x2000) != 0
    }

    /// Base character tile index (`attr2 & 0x3FF`).
    #[must_use]
    pub const fn tile_index(self) -> usize {
        (self.attr2 & 0x3FF) as usize
    }

    /// 4bpp palette bank (`(attr2 >> 12) & 0xF`).
    #[must_use]
    pub const fn pal_bank(self) -> u8 {
        ((self.attr2 >> 12) & 0xF) as u8
    }

    /// Hardware OAM tile count for this object's `(shape, size)`.
    #[must_use]
    pub const fn tile_count(self) -> Option<usize> {
        oam_tile_count(self.shape(), self.size())
    }
}

/// A parsed Jupiter OAM frame descriptor (`u16 num_objs` + `num_objs * 6` bytes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JupiterOamFrame {
    pub offset: usize,
    pub byte_len: usize,
    pub objs: Vec<JupiterOamObj>,
}

/// Metadata for one verified 32-byte `studio.jupiter-aob` master descriptor entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JupiterAobEntry {
    pub table_offset: usize,
    pub flags_or_stride: u32,
    pub oam_ptr_table: usize,
    pub oam_ptr_table_end: usize,
    pub anim_ptr_table: usize,
    pub anim_count: u32,
    pub tile_offset: usize,
    pub tile_bytes: usize,
    pub bpp: u8,
    pub pal_offset: usize,
    pub pal_size: usize,
    pub aob_name: String,
    pub acl_name: String,
    pub aob_str_offset: usize,
    pub acl_str_offset: usize,
    pub num_frames: usize,
    pub oam_spans: Vec<(usize, usize)>,
}

/// Parsed standalone `studio.jupiter-aob` slice (tile sheet, palette, or OAM frames).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JupiterAobBlob {
    pub data: Vec<u8>,
    pub consumed_end: usize,
}

impl JupiterAobBlob {
    /// Exact consumed byte length.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Serialize back to its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        if self.data.len() != self.consumed_end || self.data.is_empty() {
            return Err(Error::InvalidField {
                what: "jupiter-aob blob length",
                value: self.data.len() as u64,
            });
        }
        Ok(self.data.clone())
    }
}

/// Parse a standalone `studio.jupiter-aob` slice (either a 32-byte-aligned tile/palette/table
/// block or a contiguous sequence of valid GBA hardware OAM frame descriptors).
pub fn parse(slice: &[u8]) -> Result<JupiterAobBlob> {
    if slice.len() < 2 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 2,
            available: slice.len(),
        });
    }
    if (slice.len() >= TILE_4BPP_BYTES && slice.len().is_multiple_of(TILE_4BPP_BYTES))
        || validate_oam_frame_stream(slice)
    {
        return Ok(JupiterAobBlob {
            data: slice.to_vec(),
            consumed_end: slice.len(),
        });
    }
    Err(Error::InvalidField {
        what: "jupiter-aob standalone slice",
        value: slice.len() as u64,
    })
}

/// Compute the exact tile sheet byte length and BPP (`4` or `8`) from a slice of
/// OAM frame descriptors. Returns `None` if any object has invalid `shape == 3`,
/// arithmetic overflows, or `max_tile == 0`.
#[must_use]
pub fn compute_tile_sheet_size(frames: &[JupiterOamFrame]) -> Option<(usize, u8)> {
    let mut max_tile = 0usize;
    let mut bpp8 = false;
    for frame in frames {
        for &obj in &frame.objs {
            let t_cnt = obj.tile_count()?;
            if obj.is_8bpp() {
                bpp8 = true;
            }
            let t_idx = obj.tile_index();
            let base = if bpp8 { t_idx / 2 } else { t_idx };
            let end_t = base.checked_add(t_cnt)?;
            if end_t > max_tile {
                max_tile = end_t;
            }
        }
    }
    if max_tile == 0 {
        return None;
    }
    let tile_stride = if bpp8 { TILE_8BPP_BYTES } else { TILE_4BPP_BYTES };
    let tile_bytes = max_tile.checked_mul(tile_stride)?;
    Some((tile_bytes, if bpp8 { 8 } else { 4 }))
}

/// Parse a single OAM frame descriptor at `offset` in `rom`.
pub fn parse_oam_frame(rom: &[u8], offset: usize) -> Result<JupiterOamFrame> {
    let n_obj = u16_at(rom, offset)? as usize;
    if n_obj > MAX_OAM_OBJS {
        return Err(Error::InvalidField {
            what: "jupiter-aob OAM frame object count",
            value: n_obj as u64,
        });
    }
    let byte_len = n_obj
        .checked_mul(6)
        .and_then(|v| v.checked_add(2))
        .ok_or(Error::InvalidField {
            what: "jupiter-aob OAM frame byte length overflow",
            value: n_obj as u64,
        })?;
    let end = offset.checked_add(byte_len).ok_or(Error::InvalidField {
        what: "jupiter-aob OAM frame end overflow",
        value: offset as u64,
    })?;
    if end > rom.len() {
        return Err(Error::Truncated {
            offset,
            needed: byte_len,
            available: rom.len().saturating_sub(offset),
        });
    }
    let mut objs = Vec::with_capacity(n_obj);
    for oi in 0..n_obj {
        let base = offset + 2 + oi * 6;
        let attr0 = u16_at(rom, base)?;
        let attr1 = u16_at(rom, base + 2)?;
        let attr2 = u16_at(rom, base + 4)?;
        let obj = JupiterOamObj {
            attr0,
            attr1,
            attr2,
        };
        if obj.shape() == 3 {
            return Err(Error::InvalidField {
                what: "jupiter-aob OAM object shape",
                value: 3,
            });
        }
        objs.push(obj);
    }
    Ok(JupiterOamFrame {
        offset,
        byte_len,
        objs,
    })
}

/// Returns `true` if `slice` is a contiguous sequence of one or more valid
/// `JupiterOamFrame` records consuming `slice.len()` exactly.
#[must_use]
fn validate_oam_frame_stream(slice: &[u8]) -> bool {
    if slice.len() < 2 {
        return false;
    }
    let mut pos = 0usize;
    while pos < slice.len() {
        let Ok(frame) = parse_oam_frame(slice, pos) else {
            return false;
        };
        let Some(next) = pos.checked_add(frame.byte_len) else {
            return false;
        };
        pos = next;
    }
    pos == slice.len()
}

/// Validate a 32-byte master AOB descriptor at `table_off` in `rom`.
fn parse_master_entry_at(
    rom: &[u8],
    table_off: usize,
    aob_name_override: Option<(usize, String)>,
) -> Option<JupiterAobEntry> {
    let n = rom.len();
    let end_addr = (ROM_BASE as u64).checked_add(n as u64)?;
    if table_off.checked_add(MASTER_ENTRY_SIZE)? > n {
        return None;
    }

    let w0 = read_u32_le(rom, table_off)?;
    let w1 = read_u32_le(rom, table_off + 4)?;
    let w2 = read_u32_le(rom, table_off + 8)?;
    let w3 = read_u32_le(rom, table_off + 12)?;
    let w4 = read_u32_le(rom, table_off + 16)?;
    let w5 = read_u32_le(rom, table_off + 20)?;
    let w6 = read_u32_le(rom, table_off + 24)?;
    let w7 = read_u32_le(rom, table_off + 28)?;

    if w1 < ROM_BASE || w2 <= w1 || (w2 as u64) >= end_addr {
        return None;
    }
    if (w1 & 3) != 0 || (w2 & 3) != 0 {
        return None;
    }
    if w3 < ROM_BASE || (w3 as u64) >= end_addr {
        return None;
    }
    if w5 < ROM_BASE || (w5 as u64) >= end_addr {
        return None;
    }
    if w6 < ROM_BASE || (w6 as u64) >= end_addr {
        return None;
    }
    if w7 < ROM_BASE || (w7 as u64) >= end_addr {
        return None;
    }

    let (aob_str_offset, aob_name) = match aob_name_override {
        Some(pair) => pair,
        None => {
            let off = (w6 - ROM_BASE) as usize;
            let name = read_cstr_ascii(rom, off, 32)?;
            if !name.ends_with(".aob") || name.len() <= 4 {
                return None;
            }
            (off, name)
        }
    };

    let acl_str_offset = (w7 - ROM_BASE) as usize;
    let acl_name = read_cstr_ascii(rom, acl_str_offset, 32)?;
    if !acl_name.ends_with(".acl") || acl_name.len() <= 4 {
        return None;
    }

    let n_frames = ((w2 - w1) / 4) as usize;
    if !(1..=MAX_OAM_FRAMES).contains(&n_frames) {
        return None;
    }

    let p1 = (w1 - ROM_BASE) as usize;
    let p2 = (w2 - ROM_BASE) as usize;
    let p3 = (w3 - ROM_BASE) as usize;
    let p5 = (w5 - ROM_BASE) as usize;

    let mut max_tile = 0usize;
    let mut bpp8 = false;
    let mut oam_spans = Vec::with_capacity(n_frames);

    for fi in 0..n_frames {
        let fp_off = p1.checked_add(fi.checked_mul(4)?)?;
        let fp_addr = read_u32_le(rom, fp_off)?;
        if fp_addr < ROM_BASE || (fp_addr as u64).checked_add(2)? > end_addr {
            return None;
        }
        let fp = (fp_addr - ROM_BASE) as usize;
        let frame = parse_oam_frame(rom, fp).ok()?;
        oam_spans.push((fp, fp.checked_add(frame.byte_len)?));
        for &obj in &frame.objs {
            let t_cnt = obj.tile_count()?;
            if obj.is_8bpp() {
                bpp8 = true;
            }
            let t_idx = obj.tile_index();
            let base = if bpp8 { t_idx / 2 } else { t_idx };
            let end_t = base.checked_add(t_cnt)?;
            if end_t > max_tile {
                max_tile = end_t;
            }
        }
    }

    if max_tile == 0 {
        return None;
    }
    let tile_stride = if bpp8 { TILE_8BPP_BYTES } else { TILE_4BPP_BYTES };
    let tile_bytes = max_tile.checked_mul(tile_stride)?;
    if p3.checked_add(tile_bytes)? > n {
        return None;
    }
    let pal_size = if bpp8 { PAL_8BPP_BYTES } else { PAL_4BPP_BYTES };
    if p5.checked_add(pal_size)? > n {
        return None;
    }

    Some(JupiterAobEntry {
        table_offset: table_off,
        flags_or_stride: w0,
        oam_ptr_table: p1,
        oam_ptr_table_end: p2,
        anim_ptr_table: p2,
        anim_count: w4,
        tile_offset: p3,
        tile_bytes,
        bpp: if bpp8 { 8 } else { 4 },
        pal_offset: p5,
        pal_size,
        aob_name,
        acl_name,
        aob_str_offset,
        acl_str_offset,
        num_frames: n_frames,
        oam_spans,
    })
}

/// Detect all verified 32-byte `studio.jupiter-aob` master entries in `rom`.
#[must_use]
pub fn detect_jupiter_aob(rom: &[u8]) -> Vec<JupiterAobEntry> {
    const NEEDLE: &[u8] = b".aob\0";
    let n = rom.len();
    if n < MASTER_ENTRY_SIZE {
        return Vec::new();
    }

    // Fast pre-filter and index of all NUL-terminated printable ASCII "*.aob" strings.
    let mut aob_str_ptrs: HashMap<u32, (usize, String)> = HashMap::new();
    let mut pos = 0usize;
    while pos + NEEDLE.len() <= n {
        let Some(rel) = find_subslice(&rom[pos..], NEEDLE) else {
            break;
        };
        let idx = pos + rel;
        let mut s = idx;
        while s > 0 && idx - s < 24 && (32..127).contains(&rom[s - 1]) {
            s -= 1;
        }
        if idx > s {
            if let Some(va) = (ROM_BASE as u64)
                .checked_add(s as u64)
                .and_then(|v| u32::try_from(v).ok())
            {
                if let Ok(name) = std::str::from_utf8(&rom[s..idx + 4]) {
                    aob_str_ptrs.insert(va, (s, name.to_string()));
                }
            }
        }
        pos = idx + NEEDLE.len();
    }

    if aob_str_ptrs.is_empty() {
        return Vec::new();
    }

    let nw = n / 4;
    if nw < 8 {
        return Vec::new();
    }

    let mut entries = Vec::new();
    for wi in 6..(nw - 1) {
        let Some(w6) = read_u32_le(rom, wi * 4) else {
            continue;
        };
        let Some(aob_info) = aob_str_ptrs.get(&w6) else {
            continue;
        };
        let base_wi = wi - 6;
        if base_wi + 8 > nw {
            continue;
        }
        if let Some(entry) = parse_master_entry_at(rom, base_wi * 4, Some(aob_info.clone())) {
            entries.push(entry);
        }
    }

    if entries.len() < MIN_AOB_ENTRIES {
        return Vec::new();
    }
    entries
}

/// Validate a `studio.jupiter-aob` extent in `rom` in `O(expected_size)` time without
/// rescanning the full ROM image.
pub fn validate_in_rom(rom: &[u8], offset: usize, expected_size: usize) -> Result<()> {
    if expected_size < 2 {
        return Err(Error::InvalidField {
            what: "jupiter-aob extent size",
            value: expected_size as u64,
        });
    }
    let end = offset
        .checked_add(expected_size)
        .filter(|&e| e <= rom.len())
        .ok_or(Error::Truncated {
            offset,
            needed: expected_size,
            available: rom.len().saturating_sub(offset),
        })?;
    let slice = &rom[offset..end];

    // 1. Master AOB descriptor table (contiguous 32-byte entries).
    if expected_size.is_multiple_of(MASTER_ENTRY_SIZE)
        && parse_master_entry_at(rom, offset, None).is_some()
    {
        let count = expected_size / MASTER_ENTRY_SIZE;
        let all_valid = (0..count).all(|i| {
            offset
                .checked_add(i * MASTER_ENTRY_SIZE)
                .and_then(|off| parse_master_entry_at(rom, off, None))
                .is_some()
        });
        if all_valid {
            return Ok(());
        }
    }

    // 2. OAM frame pointer table (4-byte-aligned ROM pointers to valid OAM frames).
    if expected_size.is_multiple_of(4) && validate_oam_ptr_table(rom, offset, expected_size) {
        return Ok(());
    }

    // 3. Tile sheet or BGR555 palette (32-byte-aligned non-empty block).
    if expected_size >= TILE_4BPP_BYTES && expected_size.is_multiple_of(TILE_4BPP_BYTES) {
        return Ok(());
    }

    // 4. Contiguous OAM frame descriptor stream.
    if validate_oam_frame_stream(slice) {
        return Ok(());
    }

    Err(Error::InvalidField {
        what: "jupiter-aob extent failed structural validation",
        value: offset as u64,
    })
}

fn validate_oam_ptr_table(rom: &[u8], offset: usize, byte_len: usize) -> bool {
    if byte_len == 0 || !byte_len.is_multiple_of(4) {
        return false;
    }
    let end_addr = (ROM_BASE as u64).saturating_add(rom.len() as u64);
    let count = byte_len / 4;
    for i in 0..count {
        let Some(ptr_off) = offset.checked_add(i * 4) else {
            return false;
        };
        let Some(fp_addr) = read_u32_le(rom, ptr_off) else {
            return false;
        };
        if fp_addr < ROM_BASE || (fp_addr as u64).saturating_add(2) > end_addr {
            return false;
        }
        let fp = (fp_addr - ROM_BASE) as usize;
        if parse_oam_frame(rom, fp).is_err() {
            return false;
        }
    }
    true
}

/// Scan a GBA ROM image for verified `studio.jupiter-aob` sprite archive extents.
///
/// Adjacent spans within each subkind (`table`, `tiles`, `pal`, `oam_ptrs`, `oam`) are
/// coalesced into clean non-overlapping extents.
#[must_use]
pub fn scan_jupiter_aob(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let entries = detect_jupiter_aob(rom);
    if entries.is_empty() {
        return Vec::new();
    }

    let mut tbl_spans = Vec::with_capacity(entries.len());
    let mut tile_spans = Vec::with_capacity(entries.len());
    let mut pal_spans = Vec::with_capacity(entries.len());
    let mut oam_ptr_spans = Vec::with_capacity(entries.len());
    let mut oam_frame_spans = Vec::new();

    for e in &entries {
        if let Some(end) = e.table_offset.checked_add(MASTER_ENTRY_SIZE) {
            tbl_spans.push((e.table_offset, end));
        }
        if let Some(end) = e.tile_offset.checked_add(e.tile_bytes) {
            tile_spans.push((e.tile_offset, end));
        }
        if let Some(end) = e.pal_offset.checked_add(e.pal_size) {
            pal_spans.push((e.pal_offset, end));
        }
        if e.oam_ptr_table < e.oam_ptr_table_end {
            oam_ptr_spans.push((e.oam_ptr_table, e.oam_ptr_table_end));
        }
        oam_frame_spans.extend_from_slice(&e.oam_spans);
    }

    let mut out = Vec::new();
    for (subkind, spans) in [
        ("jupiter_aob_table", merge_intervals(tbl_spans)),
        ("jupiter_aob_tiles", merge_intervals(tile_spans)),
        ("jupiter_aob_pal", merge_intervals(pal_spans)),
        ("jupiter_aob_oam_ptrs", merge_intervals(oam_ptr_spans)),
        ("jupiter_aob_oam", merge_intervals(oam_frame_spans)),
    ] {
        for (start, end) in spans {
            if start < end && end <= rom.len() {
                out.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_JUPITER_AOB,
                    subkind,
                    offset: start,
                    size: end - start,
                });
            }
        }
    }
    out
}

fn merge_intervals(mut ivs: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    if ivs.is_empty() {
        return ivs;
    }
    ivs.sort_unstable();
    let mut out: Vec<(usize, usize)> = Vec::with_capacity(ivs.len());
    for (s, e) in ivs {
        if s >= e {
            continue;
        }
        if let Some(last) = out.last_mut() {
            if s <= last.1 {
                if e > last.1 {
                    last.1 = e;
                }
                continue;
            }
        }
        out.push((s, e));
    }
    out
}

fn read_cstr_ascii(rom: &[u8], off: usize, max_len: usize) -> Option<String> {
    if off >= rom.len() {
        return None;
    }
    let limit = off.saturating_add(max_len).min(rom.len());
    let slice = rom.get(off..limit)?;
    let nul = slice.iter().position(|&b| b == 0)?;
    if nul == 0 {
        return None;
    }
    let raw = &slice[..nul];
    if !raw.iter().all(|&b| (32..127).contains(&b)) {
        return None;
    }
    std::str::from_utf8(raw).ok().map(ToString::to_string)
}

#[inline]
fn read_u32_le(buf: &[u8], off: usize) -> Option<u32> {
    let end = off.checked_add(4)?;
    let bytes: [u8; 4] = buf.get(off..end)?.try_into().ok()?;
    Some(u32::from_le_bytes(bytes))
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_u16(rom: &mut [u8], off: usize, val: u16) {
        rom[off..off + 2].copy_from_slice(&val.to_le_bytes());
    }

    fn write_u32(rom: &mut [u8], off: usize, val: u32) {
        rom[off..off + 4].copy_from_slice(&val.to_le_bytes());
    }

    #[test]
    fn oam_tile_count_table_and_sheet_size_math() {
        assert_eq!(oam_tile_count(0, 0), Some(1));
        assert_eq!(oam_tile_count(0, 3), Some(64));
        assert_eq!(oam_tile_count(1, 2), Some(8));
        assert_eq!(oam_tile_count(2, 3), Some(32));
        assert_eq!(oam_tile_count(3, 0), None);

        // 4bpp: square 16x16 (4 tiles) at tile_index 12 => end_tile = 16 => 512 bytes
        let f4 = JupiterOamFrame {
            offset: 0,
            byte_len: 8,
            objs: vec![JupiterOamObj {
                attr0: 0x0000,         // shape=0, 4bpp
                attr1: 1u16 << 14,     // size=1 (4 tiles)
                attr2: 12,             // tile_index=12
            }],
        };
        assert_eq!(compute_tile_sheet_size(&[f4]), Some((16 * 32, 4)));

        // 8bpp: wide 64x32 (32 tiles) at tile_index 10 (5 in 8bpp) => end_tile = 37 => 2368 bytes
        let f8 = JupiterOamFrame {
            offset: 0,
            byte_len: 8,
            objs: vec![JupiterOamObj {
                attr0: (1u16 << 14) | 0x2000, // shape=1, 8bpp
                attr1: 3u16 << 14,            // size=3 (32 tiles)
                attr2: 10,                    // tile_index=10 -> /2 = 5
            }],
        };
        assert_eq!(compute_tile_sheet_size(&[f8]), Some((37 * 64, 8)));
    }

    #[test]
    fn detects_and_validates_synthetic_jupiter_aob_archive() {
        let mut rom = vec![0u8; 0x8000];

        // Strings
        let aob0_off = 0x1000usize;
        rom[aob0_off..aob0_off + 9].copy_from_slice(b"hero.aob\0");
        let acl0_off = 0x1010usize;
        rom[acl0_off..acl0_off + 9].copy_from_slice(b"hero.acl\0");
        let aob1_off = 0x1020usize;
        rom[aob1_off..aob1_off + 9].copy_from_slice(b"boss.aob\0");
        let acl1_off = 0x1030usize;
        rom[acl1_off..acl1_off + 9].copy_from_slice(b"boss.acl\0");

        // Entry 0 (4bpp): 1 frame, 1 obj (shape=0, size=2 => 16 tiles, tile_idx=0 => 512B)
        let oam_f0 = 0x1200usize;
        write_u16(&mut rom, oam_f0, 1);
        write_u16(&mut rom, oam_f0 + 2, 0x0000);
        write_u16(&mut rom, oam_f0 + 4, 2u16 << 14);
        write_u16(&mut rom, oam_f0 + 6, 0);
        let oam_ptrs0 = 0x1300usize;
        write_u32(&mut rom, oam_ptrs0, ROM_BASE + oam_f0 as u32);
        let anim_ptrs0 = oam_ptrs0 + 4;
        let tiles0 = 0x2000usize;
        let pal0 = 0x2800usize;

        // Entry 1 (8bpp): 1 frame, 1 obj (shape=2, size=1 => 4 tiles, tile_idx=4 => (2+4)*64 = 384B)
        let oam_f1 = 0x1240usize;
        write_u16(&mut rom, oam_f1, 1);
        write_u16(&mut rom, oam_f1 + 2, (2u16 << 14) | 0x2000);
        write_u16(&mut rom, oam_f1 + 4, 1u16 << 14);
        write_u16(&mut rom, oam_f1 + 6, 4);
        let oam_ptrs1 = 0x1310usize;
        write_u32(&mut rom, oam_ptrs1, ROM_BASE + oam_f1 as u32);
        let anim_ptrs1 = oam_ptrs1 + 4;
        let tiles1 = 0x3000usize;
        let pal1 = 0x3800usize;

        // Master 32-byte table at 0x0400 (2 contiguous entries)
        let tbl = 0x0400usize;
        // Entry 0
        write_u32(&mut rom, tbl, 0x20);
        write_u32(&mut rom, tbl + 4, ROM_BASE + oam_ptrs0 as u32);
        write_u32(&mut rom, tbl + 8, ROM_BASE + anim_ptrs0 as u32);
        write_u32(&mut rom, tbl + 12, ROM_BASE + tiles0 as u32);
        write_u32(&mut rom, tbl + 16, 1);
        write_u32(&mut rom, tbl + 20, ROM_BASE + pal0 as u32);
        write_u32(&mut rom, tbl + 24, ROM_BASE + aob0_off as u32);
        write_u32(&mut rom, tbl + 28, ROM_BASE + acl0_off as u32);
        // Entry 1
        let tbl1 = tbl + 32;
        write_u32(&mut rom, tbl1, 0x20);
        write_u32(&mut rom, tbl1 + 4, ROM_BASE + oam_ptrs1 as u32);
        write_u32(&mut rom, tbl1 + 8, ROM_BASE + anim_ptrs1 as u32);
        write_u32(&mut rom, tbl1 + 12, ROM_BASE + tiles1 as u32);
        write_u32(&mut rom, tbl1 + 16, 2);
        write_u32(&mut rom, tbl1 + 20, ROM_BASE + pal1 as u32);
        write_u32(&mut rom, tbl1 + 24, ROM_BASE + aob1_off as u32);
        write_u32(&mut rom, tbl1 + 28, ROM_BASE + acl1_off as u32);

        let detected = detect_jupiter_aob(&rom);
        assert_eq!(detected.len(), 2);
        assert_eq!(detected[0].aob_name, "hero.aob");
        assert_eq!(detected[0].acl_name, "hero.acl");
        assert_eq!(detected[0].bpp, 4);
        assert_eq!(detected[0].tile_bytes, 16 * 32);
        assert_eq!(detected[0].pal_size, 32);

        assert_eq!(detected[1].aob_name, "boss.aob");
        assert_eq!(detected[1].acl_name, "boss.acl");
        assert_eq!(detected[1].bpp, 8);
        assert_eq!(detected[1].tile_bytes, 6 * 64);
        assert_eq!(detected[1].pal_size, 512);

        let extents = scan_jupiter_aob(&rom);
        assert!(!extents.is_empty());
        for ext in &extents {
            assert_eq!(ext.format_id, FORMAT_ID_JUPITER_AOB);
            validate_in_rom(&rom, ext.offset, ext.size)
                .unwrap_or_else(|e| panic!("failed {} @ {:#x}: {e}", ext.subkind, ext.offset));
        }
    }

    #[test]
    fn rejects_invalid_shape_and_truncated_inputs() {
        let mut bad_frame = vec![0u8; 8];
        write_u16(&mut bad_frame, 0, 1);
        write_u16(&mut bad_frame, 2, 3u16 << 14); // invalid shape == 3
        assert!(parse_oam_frame(&bad_frame, 0).is_err());
        assert!(parse(&bad_frame).is_err());
        assert!(parse(&[]).is_err());
        assert!(detect_jupiter_aob(&[0u8; 16]).is_empty());
        assert!(validate_in_rom(&[0u8; 16], 0, 1).is_err());
        assert!(validate_in_rom(&[0u8; 16], 12, 8).is_err());
    }
}
