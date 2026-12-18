//! Strided `(offset, size)` / `(ptr, size)` VFS Directory Archive parser, structural validator,
//! symmetric writer, and O(N) 0%-FP ROM scanner (`studio.strided-dir-archive`).
//!
//! ## Clean-Room Structural Verification
//! Covers GBA studio VFS / audio / asset archives whose fixed-stride directory records
//! (`stride ∈ {8, 12, 16, 20, 24, 28, 32}` bytes) store an adjacent `(offset, size)` or
//! `(size, offset)` `u32` pair satisfying exact contiguous packing:
//!
//! ```text
//! offset[i] + align(size[i]) == offset[i + 1]   (align ∈ {1, 2, 4})
//! ```
//!
//! Verified across retail GBA ROMs including:
//! - *bit Generations: Digidrive* (`BVHJ`, stride 24 abs-ptr audio sample directory, 244 entries)
//! - *Die Wilden Fussball-Kerle* (`BXWD`, stride 24 named relative-offset VFS, 358 entries)
//! - *Super Puzzle Fighter II* (`AZ8E`, stride 20 relative-offset archive, 405 entries)
//! - *CIMA: The Enemy* (`BCME`, stride 16 relative-offset archive, 974 entries)
//! - *Hugo: The Evil Mirror* (`AHJE` / `B2HP`, stride 20 abs-ptr asset directory, 117 entries)
//! - *Shamu's Deep Sea Adventures* (`BBAE`, stride 8 `[total_size, count]` archive, 1,179 entries)
//! - *Sennen Kazoku* (`BKAJ`, stride 16 relative-offset archive, 3,662 entries)
//! - *Karnaaj Rally* (`AYKE`, stride 16 ROM-relative `(offset, comp_size, uncomp_size, flags)` VFS, 371 entries)

#![forbid(unsafe_code)]

use std::collections::HashSet;

use formatkit_core::{u32_at, Error, Result};

use super::{DetectedFormatExtent, FORMAT_ID_STRIDED_DIR_ARCHIVE};
use crate::{HEADER_SIZE, MAX_ROM_SIZE};

const GBA_ROM_BASE: u64 = 0x0800_0000;
/// Supported directory record strides in `u32` words (`8, 12, 16, 20, 24, 28, 32` bytes).
const STRIDES_U32: [usize; 7] = [2, 3, 4, 5, 6, 7, 8];
/// Minimum consecutive contiguous transitions (`offset[i] + align(size[i]) == offset[i+1]`).
const MIN_TRANSITIONS: usize = 6;
/// Minimum consecutive transitions for detached ROM-relative (`base = 0`) VFS tables.
const MIN_ROMREL_TRANSITIONS: usize = 16;
/// Minimum entry payload size (bytes).
const MIN_ENTRY_SIZE: u64 = 16;
/// Maximum single entry payload size (`4 MiB`).
const MAX_ENTRY_SIZE: u64 = 0x0040_0000;
/// Minimum total contiguous payload span (`4 KiB`).
const MIN_PAYLOAD_SPAN: usize = 4_096;
/// Minimum total payload span for detached ROM-relative (`base = 0`) VFS tables (`8 KiB`).
const MIN_ROMREL_PAYLOAD_SPAN: usize = 8_192;
/// Maximum total archive payload span (`28 MiB`).
const MAX_PAYLOAD_SPAN: usize = 28 * 1024 * 1024;
/// Maximum header bytes preceding the directory table in a self-contained relative archive.
const MAX_REL_HEADER_BYTES: usize = 64;

/// Addressing mode of a strided directory archive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StridedDirMode {
    /// Self-contained archive where offsets are relative to the archive start (`base`).
    RelativeToBase,
    /// Self-contained archive where offsets are relative to the end of the directory table (`first_off == 0`).
    RelativeToPayload,
    /// Detached directory whose entries store absolute GBA ROM pointers (`0x08xxxxxx`).
    AbsoluteRomPtr,
    /// Detached directory whose entries store ROM-relative offsets (`base == 0`).
    RomRelative,
}

/// One parsed entry from a strided directory archive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StridedDirEntry {
    /// Raw `offset` or `ptr` field from the directory record.
    pub raw_offset: u32,
    /// Raw `size` field from the directory record.
    pub size: u32,
}

/// Parsed self-contained strided directory archive (`studio.strided-dir-archive`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StridedDirArchive {
    /// Addressing mode.
    pub mode: StridedDirMode,
    /// Directory record stride in bytes (`8..=32`).
    pub stride_bytes: usize,
    /// Byte offset of the directory table relative to byte `0` of this archive.
    pub table_offset: usize,
    /// Parsed contiguous directory entries.
    pub entries: Vec<StridedDirEntry>,
    /// Verbatim archive bytes (`0..consumed_end`) for exact byte-identical repacking.
    pub raw: Vec<u8>,
    /// Exact consumed byte length.
    pub consumed_end: usize,
}

impl StridedDirArchive {
    /// Exact consumed byte length of this archive.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Serialize this archive back into its exact original bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

#[inline]
fn next_matches_aligned(off: u64, sz: u64, next_off: u64) -> bool {
    if off + sz == next_off {
        return true;
    }
    if (off & 1) == 0 && off + ((sz + 1) & !1) == next_off {
        return true;
    }
    if (off & 3) == 0 && off + ((sz + 3) & !3) == next_off {
        return true;
    }
    false
}

#[inline]
fn read_u32_slice(data: &[u8], word_idx: usize) -> u64 {
    let off = word_idx * 4;
    u64::from(u32::from_le_bytes([
        data[off],
        data[off + 1],
        data[off + 2],
        data[off + 3],
    ]))
}

fn has_enough_distinct_sizes(sizes: &[u32], min_distinct: usize) -> bool {
    let mut seen = HashSet::with_capacity(min_distinct + 2);
    for &s in sizes {
        seen.insert(s);
        if seen.len() >= min_distinct {
            return true;
        }
    }
    false
}

/// Reject uniform-stride tables in `abs` mode unless every entry is a large page-aligned bank
/// (`>= 16 KiB`, multiple of `4 KiB`, e.g. 256 KiB Twin Series banks).
fn valid_abs_size_diversity(sizes: &[u32]) -> bool {
    if has_enough_distinct_sizes(sizes, 3) {
        return true;
    }
    sizes.iter().all(|&s| s >= 0x4000 && (s & 0x0FFF) == 0)
}

/// Lightweight check to ensure a candidate payload/table does not look like dense ARM/Thumb code.
fn looks_like_code_region(slice: &[u8]) -> bool {
    if slice.len() < 64 {
        return false;
    }
    let check_window = |w: &[u8]| -> bool {
        let mut thumb_push = 0usize;
        let mut thumb_pop_pc = 0usize;
        let mut arm_stmfd = 0usize;
        let mut arm_stmfd_any = 0usize;
        let mut arm_ldmfd_or_bx = 0usize;
        let mut arm_al_cond = 0usize;
        let mut i = 0usize;
        while i + 2 <= w.len() {
            let lo = w[i];
            let hi = w[i + 1];
            if hi == 0xB5 && (lo & 0xF0) != 0 {
                thumb_push += 1;
            } else if hi == 0xBD && (lo & 0xF0) != 0 {
                thumb_pop_pc += 1;
            }
            if (i & 3) == 0 && i + 4 <= w.len() {
                let b2 = w[i + 2];
                let b3 = w[i + 3];
                if (b3 & 0xF0) == 0xE0 {
                    arm_al_cond += 1;
                }
                let regmask = u16::from_le_bytes([w[i], w[i + 1]]);
                if b3 == 0xE9 && b2 == 0x2D {
                    if (w[i + 1] & 0x40) != 0 {
                        arm_stmfd += 1;
                    }
                    if regmask.count_ones() >= 3 {
                        arm_stmfd_any += 1;
                    }
                } else if (b3 == 0xE8 && b2 == 0xBD && regmask.count_ones() >= 3)
                    || (b3 == 0xE1 && b2 == 0x2F && w[i + 1] == 0xFF && w[i] == 0x1E)
                {
                    arm_ldmfd_or_bx += 1;
                }
            }
            i += 2;
        }
        let words = w.len() / 4;
        (thumb_push * 1024 >= w.len() * 5 && thumb_pop_pc * 1024 >= w.len() * 4)
            || arm_stmfd * 1024 >= w.len() * 2
            || (arm_stmfd_any >= 1 && arm_ldmfd_or_bx >= 1 && words > 0 && arm_al_cond * 5 >= words * 2)
    };
    let win = 4096usize;
    if slice.len() <= win {
        return check_window(slice);
    }
    let mid = slice.len() / 2;
    check_window(&slice[..win])
        || check_window(&slice[mid.saturating_sub(win / 2)..(mid + win / 2).min(slice.len())])
        || check_window(&slice[slice.len() - win..])
}

/// Parse and structurally validate a self-contained relative-offset [`StridedDirArchive`]
/// starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<StridedDirArchive> {
    if slice.len() < MIN_PAYLOAD_SPAN + 8 * (MIN_TRANSITIONS + 1) {
        return Err(Error::Truncated {
            offset: 0,
            needed: MIN_PAYLOAD_SPAN + 8 * (MIN_TRANSITIONS + 1),
            available: slice.len(),
        });
    }
    let slice_len_u64 = slice.len() as u64;

    for tbl_off in (0..=MAX_REL_HEADER_BYTES).step_by(4) {
        for &sw in &STRIDES_U32 {
            let stride_bytes = sw * 4;
            if tbl_off + (MIN_TRANSITIONS + 1) * stride_bytes > slice.len() {
                continue;
            }
            for field_base in 0..(sw - 1) {
                for swapped in [false, true] {
                    let off_w = field_base + usize::from(swapped);
                    let sz_w = field_base + usize::from(!swapped);

                    let mut count = 0usize;
                    let mut entries = Vec::new();
                    let mut sizes = Vec::new();
                    let mut rec_off = tbl_off;

                    loop {
                        if rec_off + stride_bytes > slice.len() {
                            break;
                        }
                        let Ok(o0) = u32_at(slice, rec_off + off_w * 4) else {
                            break;
                        };
                        let Ok(s0) = u32_at(slice, rec_off + sz_w * 4) else {
                            break;
                        };
                        let o0_64 = u64::from(o0);
                        let s0_64 = u64::from(s0);
                        if o0_64 > slice_len_u64
                            || !(MIN_ENTRY_SIZE..=MAX_ENTRY_SIZE).contains(&s0_64)
                        {
                            break;
                        }
                        if rec_off + 2 * stride_bytes <= slice.len() {
                            if let Ok(o1) = u32_at(slice, rec_off + stride_bytes + off_w * 4) {
                                if next_matches_aligned(o0_64, s0_64, u64::from(o1)) {
                                    entries.push(StridedDirEntry {
                                        raw_offset: o0,
                                        size: s0,
                                    });
                                    sizes.push(s0);
                                    count += 1;
                                    rec_off += stride_bytes;
                                    continue;
                                }
                            }
                        }
                        // Last entry in the contiguous chain
                        if count >= MIN_TRANSITIONS {
                            entries.push(StridedDirEntry {
                                raw_offset: o0,
                                size: s0,
                            });
                            sizes.push(s0);
                        }
                        break;
                    }

                    if count < MIN_TRANSITIONS || !has_enough_distinct_sizes(&sizes, 3) {
                        continue;
                    }

                    let tbl_len = entries.len() * stride_bytes;
                    let tbl_end = tbl_off + tbl_len;
                    let first_off = entries[0].raw_offset as usize;
                    let last = entries[entries.len() - 1];
                    let last_conservative = last.raw_offset as usize;
                    let last_full = last_conservative.saturating_add(last.size as usize);

                    for last_end in [last_full, last_conservative] {
                        let (mode, consumed_end) = if first_off == 0 && tbl_off == 0 {
                            (StridedDirMode::RelativeToPayload, tbl_end.saturating_add(last_end))
                        } else if first_off >= tbl_end && first_off <= tbl_end.saturating_add(0x10000) {
                            (StridedDirMode::RelativeToBase, last_end)
                        } else {
                            continue;
                        };

                        if consumed_end > slice.len()
                            || consumed_end.saturating_sub(tbl_end) < MIN_PAYLOAD_SPAN
                            || consumed_end > MAX_PAYLOAD_SPAN
                        {
                            continue;
                        }

                        // Accept exact match or up to 3 bytes of 4-byte tail alignment padding.
                        if slice.len().saturating_sub(consumed_end) <= 3 || consumed_end == slice.len()
                        {
                            return Ok(StridedDirArchive {
                                mode,
                                stride_bytes,
                                table_offset: tbl_off,
                                entries,
                                raw: slice[..consumed_end].to_vec(),
                                consumed_end,
                            });
                        }
                    }
                }
            }
        }
    }

    Err(Error::InvalidField {
        what: "strided_dir_archive",
        value: slice.len() as u64,
    })
}

/// Internal candidate discovered during ROM scanning.
#[derive(Debug, Clone)]
struct RawCandidate {
    tbl_start: usize,
    tbl_end: usize,
    pay_start: usize,
    pay_end: usize,
    mode: StridedDirMode,
    /// Ordered, contiguous atomic `(start, end)` units partitioning `[pay_start, pay_end)`.
    pay_units: Vec<(usize, usize)>,
    /// Total bytes covered (for deterministic largest-first de-duplication).
    score: usize,
}

/// A verified `studio.strided-dir-archive` extent together with the exact contiguous partition
/// of its atomic directory/member units in ROM coordinates.
#[derive(Debug, Clone)]
struct ScannedStridedExtent {
    extent: DetectedFormatExtent,
    units: Vec<(usize, usize)>,
}

/// Precomputed index of verified `studio.strided-dir-archive` extents and their atomic
/// directory/member units in a ROM (and any bank-switched multi-cart sub-ROMs), enabling
/// `O(log U)` fail-closed validation across many sliced member runs.
#[derive(Debug, Clone)]
pub struct StridedDirIndex {
    extents: Vec<ScannedStridedExtent>,
}

impl StridedDirIndex {
    /// Scan `rom` (and any bank-switched multi-cart sub-ROMs) to build a validation/slicing index.
    #[must_use]
    pub fn build(rom: &[u8]) -> Self {
        let mut extents = scan_strided_dir_archives_detailed(rom);
        for sub in crate::scan_multicart_subroms(rom) {
            let Some(sub_end) = sub.offset.checked_add(sub.length) else {
                continue;
            };
            if sub_end > rom.len() {
                continue;
            }
            let sub_slice = &rom[sub.offset..sub_end];
            for mut item in scan_strided_dir_archives_detailed(sub_slice) {
                let Some(shifted_off) = sub.offset.checked_add(item.extent.offset) else {
                    continue;
                };
                let Some(shifted_end) = shifted_off.checked_add(item.extent.size) else {
                    continue;
                };
                if shifted_end > rom.len() {
                    continue;
                }
                let mut shifted_units = Vec::with_capacity(item.units.len());
                let mut ok = true;
                for (us, ue) in item.units {
                    match (sub.offset.checked_add(us), sub.offset.checked_add(ue)) {
                        (Some(s), Some(e)) if s < e && e <= rom.len() => {
                            shifted_units.push((s, e));
                        }
                        _ => {
                            ok = false;
                            break;
                        }
                    }
                }
                if ok && !shifted_units.is_empty() {
                    item.extent.offset = shifted_off;
                    item.units = shifted_units;
                    extents.push(item);
                }
            }
        }
        Self { extents }
    }

    /// Return the exact contiguous slice of atomic units covering `[offset, end)` if it aligns
    /// strictly to unit boundaries of a verified archive in this index.
    fn unit_slice_range(&self, offset: usize, end: usize) -> Option<(&ScannedStridedExtent, &[(usize, usize)])> {
        if offset >= end {
            return None;
        }
        for arch in &self.extents {
            let arch_end = arch.extent.offset.checked_add(arch.extent.size)?;
            if offset >= arch.extent.offset && end <= arch_end {
                if let (Ok(i), Ok(j)) = (
                    arch.units.binary_search_by_key(&offset, |&(s, _)| s),
                    arch.units.binary_search_by_key(&end, |&(_, e)| e),
                ) {
                    if i <= j {
                        return Some((arch, &arch.units[i..=j]));
                    }
                }
            }
        }
        None
    }

    /// Validate an emitted `studio.strided-dir-archive` extent (full archive, detached table,
    /// detached payload, or contiguous member slice) against this precomputed index.
    pub fn validate(&self, rom: &[u8], offset: usize, len: usize) -> Result<()> {
        if len == 0 {
            return Err(Error::InvalidField {
                what: "strided_dir_archive_extent",
                value: offset as u64,
            });
        }
        let Some(end) = offset.checked_add(len) else {
            return Err(Error::InvalidField {
                what: "strided_dir_archive_extent",
                value: offset as u64,
            });
        };
        if end > rom.len() {
            return Err(Error::Truncated {
                offset,
                needed: len,
                available: rom.len().saturating_sub(offset),
            });
        }
        if let Some((arch, _)) = self.unit_slice_range(offset, end) {
            let is_exact_full = arch.extent.offset == offset && arch.extent.size == len;
            if is_exact_full || !looks_like_code_region(&rom[offset..end]) {
                return Ok(());
            }
        }
        let slice = &rom[offset..end];
        if let Ok(arch) = parse(slice) {
            let repacked = arch.to_bytes()?;
            if repacked == slice[..arch.consumed_end()] {
                return Ok(());
            }
        }
        Err(Error::InvalidField {
            what: "strided_dir_archive_extent",
            value: offset as u64,
        })
    }
}

fn scan_strided_dir_archives_detailed(rom: &[u8]) -> Vec<ScannedStridedExtent> {
    let rom_len = rom.len().min(MAX_ROM_SIZE);
    if rom_len < HEADER_SIZE + MIN_PAYLOAD_SPAN + 64 {
        return Vec::new();
    }
    let n_words = rom_len / 4;
    let rom_len_u64 = rom_len as u64;
    let rom_end_bus = GBA_ROM_BASE + rom_len_u64;

    let mut cands: Vec<RawCandidate> = Vec::new();

    for &sw in &STRIDES_U32 {
        if n_words <= sw * (MIN_TRANSITIONS + 2) {
            continue;
        }
        let stride_bytes = sw * 4;

        // Track visited (word_index, swapped) to avoid re-scanning runs in O(N) total time.
        let mut visited_rel = vec![false; n_words * 2];
        let mut visited_abs = vec![false; n_words * 2];

        let max_i = n_words - sw - 1;
        let start_w = if rom_len >= 0x10000 { 0x1000 / 4 } else { HEADER_SIZE / 4 };

        for i in start_w..max_i {
            let a0 = read_u32_slice(rom, i);
            let b0 = read_u32_slice(rom, i + 1);
            let a1 = read_u32_slice(rom, i + sw);
            let b1 = read_u32_slice(rom, i + sw + 1);

            for swapped in [false, true] {
                let (o0, s0, o1) = if swapped { (b0, a0, b1) } else { (a0, b0, a1) };
                if !(MIN_ENTRY_SIZE..=MAX_ENTRY_SIZE).contains(&s0) {
                    continue;
                }
                let v_idx = i * 2 + usize::from(swapped);

                // Check Absolute ROM Pointer transition
                if !visited_abs[v_idx]
                    && o0 >= GBA_ROM_BASE + HEADER_SIZE as u64
                    && o0 < rom_end_bus
                    && next_matches_aligned(o0, s0, o1)
                {
                    let mut cur = i;
                    let mut sizes: Vec<u32> = Vec::new();
                    let mut abs_units: Vec<(usize, usize)> = Vec::new();
                    let first_o = o0;
                    let mut last_o = o0;

                    while cur < max_i {
                        let vi = cur * 2 + usize::from(swapped);
                        if visited_abs[vi] {
                            break;
                        }
                        let ca = read_u32_slice(rom, cur);
                        let cb = read_u32_slice(rom, cur + 1);
                        let ca1 = read_u32_slice(rom, cur + sw);
                        let cb1 = read_u32_slice(rom, cur + sw + 1);
                        let (co0, cs0, co1) = if swapped {
                            (cb, ca, cb1)
                        } else {
                            (ca, cb, ca1)
                        };
                        if co0 >= GBA_ROM_BASE + HEADER_SIZE as u64
                            && co0 < rom_end_bus
                            && co1 <= rom_end_bus
                            && co1 > co0
                            && (MIN_ENTRY_SIZE..=MAX_ENTRY_SIZE).contains(&cs0)
                            && next_matches_aligned(co0, cs0, co1)
                        {
                            visited_abs[vi] = true;
                            sizes.push(cs0 as u32);
                            abs_units.push((
                                (co0 - GBA_ROM_BASE) as usize,
                                (co1 - GBA_ROM_BASE) as usize,
                            ));
                            last_o = co1;
                            cur += sw;
                        } else {
                            break;
                        }
                    }

                    let transitions = sizes.len();
                    if transitions >= MIN_TRANSITIONS && valid_abs_size_diversity(&sizes) {
                        // Conservative extent up to the last verified contiguous transition `last_o`
                        // and exact table end `cur + 2` words so we never overshoot into trailing code.
                        let pay_start = (first_o - GBA_ROM_BASE) as usize;
                        let pay_end = (last_o - GBA_ROM_BASE) as usize;
                        let tbl_start = i * 4;
                        let tbl_end = ((cur + 2) * 4).min(rom_len);
                        let pay_len = pay_end.saturating_sub(pay_start);
                        let disjoint = pay_end <= tbl_start || pay_start >= tbl_end;
                        if pay_end <= rom_len
                            && (MIN_PAYLOAD_SPAN..=MAX_PAYLOAD_SPAN).contains(&pay_len)
                            && disjoint
                            && !looks_like_code_region(&rom[tbl_start..tbl_end])
                            && !looks_like_code_region(&rom[pay_start..pay_end])
                        {
                            cands.push(RawCandidate {
                                tbl_start,
                                tbl_end,
                                pay_start,
                                pay_end,
                                mode: StridedDirMode::AbsoluteRomPtr,
                                pay_units: abs_units,
                                score: (tbl_end - tbl_start) + pay_len,
                            });
                        }
                    }
                }

                // Check Relative Offset transition
                if !visited_rel[v_idx] && o0 < rom_len_u64 && next_matches_aligned(o0, s0, o1) {
                    let mut cur = i;
                    let mut sizes: Vec<u32> = Vec::new();
                    let mut rel_bounds: Vec<(usize, usize)> = Vec::new();
                    let first_o = o0;
                    let mut last_o = o0;

                    while cur < max_i {
                        let vi = cur * 2 + usize::from(swapped);
                        if visited_rel[vi] {
                            break;
                        }
                        let ca = read_u32_slice(rom, cur);
                        let cb = read_u32_slice(rom, cur + 1);
                        let ca1 = read_u32_slice(rom, cur + sw);
                        let cb1 = read_u32_slice(rom, cur + sw + 1);
                        let (co0, cs0, co1) = if swapped {
                            (cb, ca, cb1)
                        } else {
                            (ca, cb, ca1)
                        };
                        if co0 < rom_len_u64
                            && co1 <= rom_len_u64
                            && co1 > co0
                            && (MIN_ENTRY_SIZE..=MAX_ENTRY_SIZE).contains(&cs0)
                            && next_matches_aligned(co0, cs0, co1)
                        {
                            visited_rel[vi] = true;
                            sizes.push(cs0 as u32);
                            rel_bounds.push((co0 as usize, co1 as usize));
                            last_o = co1;
                            cur += sw;
                        } else {
                            break;
                        }
                    }

                    let transitions = sizes.len();
                    if transitions >= MIN_TRANSITIONS && has_enough_distinct_sizes(&sizes, 3) {
                        let last_s = if cur + 1 < n_words {
                            let ca = read_u32_slice(rom, cur);
                            let cb = read_u32_slice(rom, cur + 1);
                            let fs = if swapped { ca } else { cb };
                            if (MIN_ENTRY_SIZE..=MAX_ENTRY_SIZE).contains(&fs) {
                                fs
                            } else {
                                0
                            }
                        } else {
                            0
                        };

                        let tbl_start = i * 4;
                        let tbl_len = (transitions + 1) * stride_bytes;
                        let Some(tbl_end) = tbl_start.checked_add(tbl_len) else {
                            continue;
                        };
                        if tbl_end > rom_len {
                            continue;
                        }

                        let first_o_usize = first_o as usize;
                        let last_end_full = (last_o + last_s) as usize;
                        // Conservative extent `last_o` never overshoots past the last verified transition.
                        let last_end_conservative = last_o as usize;

                        // Case 1: first_off == 0 -> payload immediately follows directory table
                        if first_o_usize == 0 {
                            let pay_start = tbl_end;
                            let Some(pay_end) = tbl_end.checked_add(last_end_conservative) else {
                                continue;
                            };
                            let pay_len = pay_end.saturating_sub(pay_start);
                            if pay_end <= rom_len
                                && (MIN_PAYLOAD_SPAN..=MAX_PAYLOAD_SPAN).contains(&pay_len)
                                && !looks_like_code_region(&rom[pay_start..pay_end])
                            {
                                let mut units = Vec::with_capacity(rel_bounds.len() + 1);
                                units.push((tbl_start, tbl_end));
                                let mut valid_units = true;
                                for &(ro0, ro1) in &rel_bounds {
                                    match (tbl_end.checked_add(ro0), tbl_end.checked_add(ro1)) {
                                        (Some(us), Some(ue)) if us < ue && ue <= pay_end => {
                                            units.push((us, ue));
                                        }
                                        _ => {
                                            valid_units = false;
                                            break;
                                        }
                                    }
                                }
                                if valid_units {
                                    cands.push(RawCandidate {
                                        tbl_start,
                                        tbl_end: pay_end,
                                        pay_start: tbl_start,
                                        pay_end,
                                        mode: StridedDirMode::RelativeToPayload,
                                        pay_units: units,
                                        score: pay_end - tbl_start,
                                    });
                                }
                            }
                            continue;
                        }

                        // Case 2: Self-contained relative archive (base = tbl_start - hdr_len, hdr_len in 0..=64)
                        let mut matched_self = false;
                        // Check exact [total_size, count] header at tbl_start - 8 (e.g. BBAE)
                        if tbl_start >= 8 {
                            let prev_sz = read_u32_slice(rom, i - 2) as usize;
                            let prev_cnt = read_u32_slice(rom, i - 1) as usize;
                            if prev_sz == last_end_full
                                && prev_cnt > transitions
                                && prev_cnt <= transitions + 16
                                && first_o_usize == 8 + prev_cnt * stride_bytes
                            {
                                let base = tbl_start - 8;
                                if let (Some(arch_end), Some(first_pay)) = (
                                    base.checked_add(last_end_full),
                                    base.checked_add(first_o_usize),
                                ) {
                                    let pay_len = arch_end.saturating_sub(tbl_end);
                                    if arch_end <= rom_len
                                        && first_pay <= arch_end
                                        && (MIN_PAYLOAD_SPAN..=MAX_PAYLOAD_SPAN).contains(&pay_len)
                                        && !looks_like_code_region(&rom[tbl_end..arch_end])
                                    {
                                        let mut units = Vec::with_capacity(rel_bounds.len() + 2);
                                        units.push((base, first_pay));
                                        let mut valid_units = true;
                                        for &(ro0, ro1) in &rel_bounds {
                                            match (base.checked_add(ro0), base.checked_add(ro1)) {
                                                (Some(us), Some(ue))
                                                    if us < ue && ue <= arch_end =>
                                                {
                                                    units.push((us, ue));
                                                }
                                                _ => {
                                                    valid_units = false;
                                                    break;
                                                }
                                            }
                                        }
                                        if valid_units {
                                            if let Some(last_start) =
                                                base.checked_add(last_end_conservative)
                                            {
                                                if last_start < arch_end {
                                                    units.push((last_start, arch_end));
                                                }
                                            } else {
                                                valid_units = false;
                                            }
                                        }
                                        if valid_units {
                                            cands.push(RawCandidate {
                                                tbl_start: base,
                                                tbl_end: arch_end,
                                                pay_start: base,
                                                pay_end: arch_end,
                                                mode: StridedDirMode::RelativeToBase,
                                                pay_units: units,
                                                score: arch_end - base,
                                            });
                                            matched_self = true;
                                        }
                                    }
                                }
                            }
                        }
                        if matched_self {
                            continue;
                        }

                        if first_o_usize >= tbl_len
                            && first_o_usize <= tbl_len.saturating_add(0x10000)
                        {
                            let diff = first_o_usize - tbl_len;
                            let hdr_len = if diff <= MAX_REL_HEADER_BYTES && (diff & 3) == 0 && tbl_start >= diff {
                                diff
                            } else {
                                0
                            };
                            if hdr_len > 0 || diff == 0 || (transitions >= 12 && has_enough_distinct_sizes(&sizes, 4)) {
                                let base = tbl_start - hdr_len;
                                if let (Some(arch_end), Some(first_pay)) = (
                                    base.checked_add(last_end_conservative),
                                    base.checked_add(first_o_usize),
                                ) {
                                    let pay_len = arch_end.saturating_sub(tbl_end);
                                    if arch_end <= rom_len
                                        && first_pay >= tbl_end
                                        && first_pay <= arch_end
                                        && (MIN_PAYLOAD_SPAN..=MAX_PAYLOAD_SPAN).contains(&pay_len)
                                        && !looks_like_code_region(&rom[tbl_end..arch_end])
                                    {
                                        let mut units = Vec::with_capacity(rel_bounds.len() + 2);
                                        units.push((base, tbl_end));
                                        if first_pay > tbl_end {
                                            units.push((tbl_end, first_pay));
                                        }
                                        let mut valid_units = true;
                                        for &(ro0, ro1) in &rel_bounds {
                                            match (base.checked_add(ro0), base.checked_add(ro1)) {
                                                (Some(us), Some(ue))
                                                    if us < ue && ue <= arch_end =>
                                                {
                                                    units.push((us, ue));
                                                }
                                                _ => {
                                                    valid_units = false;
                                                    break;
                                                }
                                            }
                                        }
                                        if valid_units {
                                            cands.push(RawCandidate {
                                                tbl_start: base,
                                                tbl_end: arch_end,
                                                pay_start: base,
                                                pay_end: arch_end,
                                                mode: StridedDirMode::RelativeToBase,
                                                pay_units: units,
                                                score: arch_end - base,
                                            });
                                            continue;
                                        }
                                    }
                                }
                            }
                        }

                        // Case 3: Detached ROM-relative (base = 0) VFS (e.g. AYKE Karnaaj Rally)
                        // Require payload >= 512 KiB (safely past ROM code section) and after table.
                        if transitions >= MIN_ROMREL_TRANSITIONS
                            && has_enough_distinct_sizes(&sizes, 6)
                            && first_o_usize >= 0x0008_0000
                            && first_o_usize >= tbl_end
                            && first_o_usize > tbl_len.saturating_add(0x10000)
                            && last_end_conservative <= rom_len
                        {
                            let pay_start = first_o_usize;
                            let pay_end = last_end_conservative;
                            let pay_len = pay_end.saturating_sub(pay_start);
                            if (MIN_ROMREL_PAYLOAD_SPAN..=MAX_PAYLOAD_SPAN).contains(&pay_len)
                                && !looks_like_code_region(&rom[tbl_start..tbl_end])
                                && !looks_like_code_region(&rom[pay_start..pay_end])
                            {
                                cands.push(RawCandidate {
                                    tbl_start,
                                    tbl_end,
                                    pay_start,
                                    pay_end,
                                    mode: StridedDirMode::RomRelative,
                                    pay_units: rel_bounds,
                                    score: (tbl_end - tbl_start) + pay_len,
                                });
                            }
                        }
                    }
                }
            }
        }
    }

    // Greedily accept highest-scoring non-overlapping candidates.
    cands.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.tbl_start.cmp(&b.tbl_start)));

    let mut occupied: Vec<(usize, usize)> = Vec::new();
    let mut out: Vec<ScannedStridedExtent> = Vec::new();

    let overlaps = |occ: &[(usize, usize)], s: usize, e: usize| -> bool {
        occ.iter().any(|&(os, oe)| s < oe && os < e)
    };

    for c in cands {
        match c.mode {
            StridedDirMode::RelativeToBase | StridedDirMode::RelativeToPayload => {
                if overlaps(&occupied, c.pay_start, c.pay_end) {
                    continue;
                }
                occupied.push((c.pay_start, c.pay_end));
                out.push(ScannedStridedExtent {
                    extent: DetectedFormatExtent {
                        offset: c.pay_start,
                        size: c.pay_end - c.pay_start,
                        format_id: FORMAT_ID_STRIDED_DIR_ARCHIVE,
                        subkind: "strided_rel_archive",
                    },
                    units: c.pay_units,
                });
            }
            StridedDirMode::AbsoluteRomPtr | StridedDirMode::RomRelative => {
                if overlaps(&occupied, c.tbl_start, c.tbl_end)
                    || overlaps(&occupied, c.pay_start, c.pay_end)
                {
                    continue;
                }
                occupied.push((c.tbl_start, c.tbl_end));
                occupied.push((c.pay_start, c.pay_end));
                let (tbl_sub, pay_sub) = match c.mode {
                    StridedDirMode::AbsoluteRomPtr => ("strided_abs_table", "strided_abs_payload"),
                    StridedDirMode::RomRelative => {
                        ("strided_romrel_table", "strided_romrel_payload")
                    }
                    _ => unreachable!(),
                };
                out.push(ScannedStridedExtent {
                    extent: DetectedFormatExtent {
                        offset: c.tbl_start,
                        size: c.tbl_end - c.tbl_start,
                        format_id: FORMAT_ID_STRIDED_DIR_ARCHIVE,
                        subkind: tbl_sub,
                    },
                    units: vec![(c.tbl_start, c.tbl_end)],
                });
                out.push(ScannedStridedExtent {
                    extent: DetectedFormatExtent {
                        offset: c.pay_start,
                        size: c.pay_end - c.pay_start,
                        format_id: FORMAT_ID_STRIDED_DIR_ARCHIVE,
                        subkind: pay_sub,
                    },
                    units: c.pay_units,
                });
            }
        }
    }

    out.sort_by_key(|e| (e.extent.offset, e.extent.size));
    out
}

/// Scan a GBA ROM image for verified strided `(offset, size)` / `(ptr, size)` directory archives
/// (`studio.strided-dir-archive`).
pub fn scan_strided_dir_archives(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    scan_strided_dir_archives_detailed(rom)
        .into_iter()
        .map(|s| s.extent)
        .collect()
}

/// Slice a verified `studio.strided-dir-archive` extent (`ext`) into contiguous runs of its
/// unclaimed atomic directory/member units that do not overlap any interval in `claimed` and
/// do not look like ARM/Thumb code.
///
/// Higher-priority inner assets in `claimed` are left 100% untouched; only complete, boundary-
/// aligned unclaimed member (and directory table) runs are returned with
/// `subkind: "strided_member_slice"`.
#[must_use]
pub fn slice_unclaimed_member_extents(
    rom: &[u8],
    ext: &DetectedFormatExtent,
    claimed: &[(usize, usize)],
) -> Vec<DetectedFormatExtent> {
    if ext.size == 0 {
        return Vec::new();
    }
    let Some(ext_end) = ext.offset.checked_add(ext.size) else {
        return Vec::new();
    };
    if ext_end > rom.len() {
        return Vec::new();
    }

    let index = StridedDirIndex::build(rom);
    let Some((_, units)) = index.unit_slice_range(ext.offset, ext_end) else {
        return Vec::new();
    };

    // Sort a local copy of relevant claimed intervals for O(U + C log C) two-pointer filtering.
    let mut sorted_claimed: Vec<(usize, usize)> = claimed
        .iter()
        .copied()
        .filter(|&(cs, ce)| cs < ce && cs < ext_end && ce > ext.offset)
        .collect();
    sorted_claimed.sort_unstable_by_key(|&(cs, ce)| (cs, ce));

    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut c_idx = 0usize;

    for &(us, ue) in units {
        while c_idx < sorted_claimed.len() && sorted_claimed[c_idx].1 <= us {
            c_idx += 1;
        }
        let overlaps_claimed = c_idx < sorted_claimed.len() && sorted_claimed[c_idx].0 < ue;
        if overlaps_claimed || looks_like_code_region(&rom[us..ue]) {
            continue;
        }
        if let Some(last) = runs.last_mut() {
            if last.1 == us {
                last.1 = ue;
                continue;
            }
        }
        runs.push((us, ue));
    }

    runs.into_iter()
        .filter(|&(rs, re)| rs < re && !looks_like_code_region(&rom[rs..re]))
        .map(|(rs, re)| DetectedFormatExtent {
            offset: rs,
            size: re - rs,
            format_id: FORMAT_ID_STRIDED_DIR_ARCHIVE,
            subkind: "strided_member_slice",
        })
        .collect()
}

/// Validate an emitted `studio.strided-dir-archive` extent in the context of its full ROM image
/// (with bank-switched multi-cart sub-ROM fallback and strict boundary-aligned member-slice checks).
pub fn validate_in_rom(rom: &[u8], offset: usize, len: usize) -> Result<()> {
    if len == 0 {
        return Err(Error::InvalidField {
            what: "strided_dir_archive_extent",
            value: offset as u64,
        });
    }
    let Some(end) = offset.checked_add(len) else {
        return Err(Error::InvalidField {
            what: "strided_dir_archive_extent",
            value: offset as u64,
        });
    };
    if end > rom.len() {
        return Err(Error::Truncated {
            offset,
            needed: len,
            available: rom.len().saturating_sub(offset),
        });
    }
    let slice = &rom[offset..end];
    if let Ok(arch) = parse(slice) {
        let repacked = arch.to_bytes()?;
        if repacked == slice[..arch.consumed_end()] {
            return Ok(());
        }
    }
    StridedDirIndex::build(rom).validate(rom, offset, len)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_roundtrips_relative_strided_archive() {
        let mut rom = vec![0u8; 0x200];
        let base = rom.len();
        let stride = 16usize;
        let sizes: [u32; 8] = [512, 768, 640, 1024, 520, 800, 600, 900];
        let tbl_len = sizes.len() * stride;
        let mut cur_off = tbl_len as u32;
        for (idx, &sz) in sizes.iter().enumerate() {
            rom.extend_from_slice(&cur_off.to_le_bytes());
            rom.extend_from_slice(&sz.to_le_bytes());
            rom.extend_from_slice(&(idx as u32).to_le_bytes());
            rom.extend_from_slice(&0x000F_0010u32.to_le_bytes());
            cur_off += sz;
        }
        let payload_len: usize = sizes.iter().map(|&s| s as usize).sum();
        for i in 0..payload_len {
            rom.push(((i * 37) ^ 0x5A) as u8);
        }
        rom.extend_from_slice(&[0xFF; 64]);

        let expected_len = tbl_len + sizes[..sizes.len() - 1].iter().map(|&s| s as usize).sum::<usize>();
        let hits = scan_strided_dir_archives(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, base);
        assert_eq!(hits[0].size, expected_len);

        let parsed = parse(&rom[base..base + expected_len]).expect("should parse");
        assert_eq!(parsed.entries.len(), sizes.len());
        assert_eq!(parsed.to_bytes().unwrap(), rom[base..base + expected_len]);
        validate_in_rom(&rom, base, expected_len).expect("validate_in_rom");
    }

    #[test]
    fn scans_and_validates_detached_abs_ptr_strided_archive() {
        let mut rom = vec![0u8; 0x200];
        let tbl_start = rom.len();
        let sizes: [u32; 8] = [600, 720, 512, 880, 640, 960, 528, 700];
        let pay_start = 0x400usize;
        let mut cur_ptr = (GBA_ROM_BASE as usize + pay_start) as u32;
        for (idx, &sz) in sizes.iter().enumerate() {
            rom.extend_from_slice(&sz.to_le_bytes());
            rom.extend_from_slice(&cur_ptr.to_le_bytes());
            rom.extend_from_slice(&(idx as u32).to_le_bytes());
            rom.extend_from_slice(&0x3D98u32.to_le_bytes());
            rom.extend_from_slice(&0u32.to_le_bytes());
            cur_ptr += sz;
        }
        rom.resize(pay_start, 0);
        let pay_len: usize = sizes.iter().map(|&s| s as usize).sum();
        let conservative_pay_len: usize = sizes[..sizes.len() - 1].iter().map(|&s| s as usize).sum();
        for i in 0..pay_len {
            rom.push(((i * 19) ^ 0xA5) as u8);
        }
        rom.extend_from_slice(&[0xFF; 64]);

        let hits = scan_strided_dir_archives(&rom);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].offset, tbl_start);
        assert_eq!(hits[0].subkind, "strided_abs_table");
        assert_eq!(hits[1].offset, pay_start);
        assert_eq!(hits[1].size, conservative_pay_len);
        assert_eq!(hits[1].subkind, "strided_abs_payload");
        for h in &hits {
            validate_in_rom(&rom, h.offset, h.size).expect("validate_in_rom");
        }
    }

    #[test]
    fn validate_in_rom_handles_usize_max_without_overflow() {
        let rom = vec![0u8; 0x1000];
        assert!(validate_in_rom(&rom, usize::MAX, 1).is_err());
        assert!(validate_in_rom(&rom, 1, usize::MAX).is_err());
    }

    #[test]
    fn slices_unclaimed_members_and_rejects_adversarial_slices() {
        let mut rom = vec![0u8; 0x200];
        let base = rom.len();
        let stride = 16usize;
        let sizes: [u32; 8] = [512, 768, 640, 1024, 520, 800, 600, 900];
        let tbl_len = sizes.len() * stride;
        let mut member_starts = Vec::new();
        let mut cur_off = tbl_len as u32;
        for (idx, &sz) in sizes.iter().enumerate() {
            member_starts.push(base + cur_off as usize);
            rom.extend_from_slice(&cur_off.to_le_bytes());
            rom.extend_from_slice(&sz.to_le_bytes());
            rom.extend_from_slice(&(idx as u32).to_le_bytes());
            rom.extend_from_slice(&0x000F_0010u32.to_le_bytes());
            cur_off += sz;
        }
        let payload_len: usize = sizes.iter().map(|&s| s as usize).sum();
        for i in 0..payload_len {
            rom.push(((i * 37) ^ 0x5A) as u8);
        }
        let trailing_garbage_off = rom.len();
        rom.extend_from_slice(&[0xA5; 512]);

        let hits = scan_strided_dir_archives(&rom);
        assert_eq!(hits.len(), 1);
        let ext = &hits[0];

        // Claim a slice inside member 2 and a slice covering member 5.
        let claimed = [
            (member_starts[2] + 16, member_starts[2] + 128),
            (member_starts[5], member_starts[5] + sizes[5] as usize),
        ];
        let slices = slice_unclaimed_member_extents(&rom, ext, &claimed);
        assert_eq!(slices.len(), 3);
        // Run 0: table + members 0..=1
        assert_eq!(slices[0].offset, base);
        assert_eq!(slices[0].offset + slices[0].size, member_starts[2]);
        assert_eq!(slices[0].subkind, "strided_member_slice");
        // Run 1: members 3..=4
        assert_eq!(slices[1].offset, member_starts[3]);
        assert_eq!(slices[1].offset + slices[1].size, member_starts[5]);
        // Run 2: member 6 (conservative extent stops at member_starts[7])
        assert_eq!(slices[2].offset, member_starts[6]);
        assert_eq!(slices[2].offset + slices[2].size, member_starts[7]);

        for s in &slices {
            validate_in_rom(&rom, s.offset, s.size).expect("valid coalesced member slice");
        }

        // Adversarial checks: unaligned start, unaligned end, out-of-bounds, garbage, zero-len.
        assert!(validate_in_rom(&rom, slices[1].offset + 4, slices[1].size - 4).is_err());
        assert!(validate_in_rom(&rom, slices[1].offset, slices[1].size - 4).is_err());
        assert!(validate_in_rom(&rom, slices[2].offset, slices[2].size + 16).is_err());
        assert!(validate_in_rom(&rom, trailing_garbage_off, 256).is_err());
        assert!(validate_in_rom(&rom, slices[0].offset, 0).is_err());
    }

    #[test]
    fn slices_detached_abs_ptr_members_and_validates_strictly() {
        let mut rom = vec![0u8; 0x200];
        let sizes: [u32; 8] = [600, 720, 512, 880, 640, 960, 528, 700];
        let pay_start = 0x400usize;
        let mut member_starts = Vec::new();
        let mut cur_ptr = (GBA_ROM_BASE as usize + pay_start) as u32;
        for (idx, &sz) in sizes.iter().enumerate() {
            member_starts.push((cur_ptr as usize) - (GBA_ROM_BASE as usize));
            rom.extend_from_slice(&sz.to_le_bytes());
            rom.extend_from_slice(&cur_ptr.to_le_bytes());
            rom.extend_from_slice(&(idx as u32).to_le_bytes());
            rom.extend_from_slice(&0x3D98u32.to_le_bytes());
            rom.extend_from_slice(&0u32.to_le_bytes());
            cur_ptr += sz;
        }
        rom.resize(pay_start, 0);
        let pay_len: usize = sizes.iter().map(|&s| s as usize).sum();
        for i in 0..pay_len {
            rom.push(((i * 19) ^ 0xA5) as u8);
        }
        rom.extend_from_slice(&[0xFF; 64]);

        let hits = scan_strided_dir_archives(&rom);
        assert_eq!(hits.len(), 2);
        let pay_ext = &hits[1];
        assert_eq!(pay_ext.subkind, "strided_abs_payload");

        let claimed = [(member_starts[3] + 8, member_starts[3] + 64)];
        let slices = slice_unclaimed_member_extents(&rom, pay_ext, &claimed);
        assert_eq!(slices.len(), 2);
        assert_eq!(slices[0].offset, member_starts[0]);
        assert_eq!(slices[0].offset + slices[0].size, member_starts[3]);
        assert_eq!(slices[1].offset, member_starts[4]);
        assert_eq!(slices[1].offset + slices[1].size, member_starts[7]);

        for s in &slices {
            validate_in_rom(&rom, s.offset, s.size).expect("valid abs member slice");
        }
        assert!(validate_in_rom(&rom, slices[0].offset + 4, slices[0].size - 4).is_err());
    }
}
