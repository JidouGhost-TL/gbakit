//! Context-aware sandwiched & palette-anchored raw graphics / tilemap / font extender
//! for unclaimed GBA ROM gaps (Goal-95 Wave V1, Lever 1).
//!
//! Operates strictly over remaining unclaimed ROM gaps after `contiguous_gfx_banks` (G2)
//! and `low_entropy_struct` (I2), and before padding (`priority = 41`). Reuses only
//! canonical existing format IDs (`gfx.gba-tiles-4bpp`, `gfx.gba-tiles-8bpp`,
//! `gfx.gba-tilemap`, `gfx.gba-palette`, `gfx.gba-font-1bpp`, `gfx.gba-bitmap-rgb555`)
//! so capabilities drift is strictly zero.
//!
//! Three precision-validated recovery pillars:
//! 1. **Same-type sandwiched graphics bridging** (`64 B ..= 32 KiB`): when an unclaimed gap
//!    sits directly between two already-accepted entries of the *same* graphics format
//!    (`gfx.gba-tiles-4bpp`, `gfx.gba-tiles-8bpp`, `gfx.gba-tilemap`, or `gfx.gba-font-1bpp`),
//!    validates exact tile/entry alignment, entropy (`H < 7.0`), structural coherence, and
//!    strict ARM/Thumb code + text + pointer rejection.
//! 2. **Palette-sandwiched & palette-adjacent graphics recovery** (`32 B ..= 16 KiB`): when
//!    an unclaimed gap sits between two verified `gfx.gba-palette` entries or adjacent to a
//!    `gfx.gba-palette` and another verified graphics asset, probes cleanly for 4bpp tiles,
//!    8bpp tiles, 16-bit tilemaps, 1bpp fonts (`>= 256 B`), RGB555 bitmaps (`>= 256 B`),
//!    or BGR555 palettes (`32..=512 B`, 100% bit-15 clear, `>= 6` distinct colors).
//! 3. **Neighbor/pointer-anchored small (`64..255 B`) sparse 4bpp tiles, `u16` tilemaps,
//!    BGR555 palettes, and single-neighbor graphics extensions** (`64 B ..= 8 KiB`).

#![forbid(unsafe_code)]

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::formats::contiguous_gfx_banks::validate_bitmap_rgb555_slice;
use crate::formats::contiguous_typed_banks::{region_has_code_signature, window_has_code_signature};
use crate::formats::sorted_ptr_slicer::{validate_font_1bpp_slice, MIN_FONT_1BPP_BYTES};
use crate::{HEADER_SIZE, MAX_ROM_SIZE, ROM_BUS_BASE};

/// Minimum ROM offset scanned (skips GBA header, CRT0, and boot vectors).
pub const MIN_SANDWICHED_SCAN_OFFSET: usize = 0x1000;

/// Minimum gap size considered by the sandwiched graphics scanner (32 B for palettes, 64 B for tiles/tilemaps).
pub const MIN_SANDWICHED_GAP_BYTES: usize = 32;

/// Maximum gap size for same-type sandwiched graphics bridging (64 KiB).
pub const MAX_SAME_TYPE_BRIDGE_BYTES: usize = 64 * 1024;

/// Maximum gap size for palette-sandwiched / palette-adjacent graphics probing (32 KiB).
pub const MAX_PALETTE_SANDWICH_BYTES: usize = 32 * 1024;

/// Maximum gap size for single-neighbor graphics extension (16 KiB).
pub const MAX_SINGLE_NEIGHBOR_BYTES: usize = 16 * 1024;

/// Canonical format kinds emitted by the sandwiched graphics extender.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SandwichedGfxKind {
    Tiles4bpp,
    Tiles8bpp,
    Tilemap,
    Palette,
    Font1bpp,
    BitmapRgb555,
}

impl SandwichedGfxKind {
    /// Canonical `format_id` string for `formatkit.asset-map.v1`.
    pub fn format_id(self) -> &'static str {
        match self {
            Self::Tiles4bpp => "gfx.gba-tiles-4bpp",
            Self::Tiles8bpp => "gfx.gba-tiles-8bpp",
            Self::Tilemap => "gfx.gba-tilemap",
            Self::Palette => "gfx.gba-palette",
            Self::Font1bpp => "gfx.gba-font-1bpp",
            Self::BitmapRgb555 => "gfx.gba-bitmap-rgb555",
        }
    }

    /// Short entry ID prefix for deterministic asset map IDs.
    pub fn id_prefix(self) -> &'static str {
        match self {
            Self::Tiles4bpp => "sw_tiles4",
            Self::Tiles8bpp => "sw_tiles8",
            Self::Tilemap => "sw_tm",
            Self::Palette => "sw_pal",
            Self::Font1bpp => "sw_font1",
            Self::BitmapRgb555 => "sw_rgb555",
        }
    }

    /// Parse from a canonical graphics `format_id`.
    pub fn from_format_id(fmt: &str) -> Option<Self> {
        match fmt {
            "gfx.gba-tiles-4bpp" => Some(Self::Tiles4bpp),
            "gfx.gba-tiles-8bpp" => Some(Self::Tiles8bpp),
            "gfx.gba-tilemap" => Some(Self::Tilemap),
            "gfx.gba-palette" => Some(Self::Palette),
            "gfx.gba-font-1bpp" => Some(Self::Font1bpp),
            "gfx.gba-bitmap-rgb555" => Some(Self::BitmapRgb555),
            _ => None,
        }
    }
}

/// A verified graphics extent recovered inside an unclaimed gap.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SandwichedGfxExtent {
    /// Exact ROM file offset.
    pub offset: usize,
    /// Exact byte length (strictly aligned to the format's unit stride).
    pub size: usize,
    /// Verified graphics format kind.
    pub kind: SandwichedGfxKind,
}

// ---------------------------------------------------------------------------
// Shared Statistics & Strict Firewalls (Code, Text, Padding, Pointers)
// ---------------------------------------------------------------------------

/// Compute Shannon entropy (bits/byte).
fn shannon_entropy(bytes: &[u8]) -> f64 {
    if bytes.is_empty() {
        return 0.0;
    }
    let mut counts = [0u32; 256];
    for &b in bytes {
        counts[b as usize] += 1;
    }
    let n = bytes.len() as f64;
    let mut h = 0.0f64;
    for &c in &counts {
        if c > 0 {
            let p = f64::from(c) / n;
            h -= p * p.log2();
        }
    }
    h
}

/// Returns `true` if `blk` is pure `0x00`/`0xFF` padding or a repeating multi-byte
/// build-tool fill (e.g. `"budcat01"`, `0xDEADBEEF`, `0xAA55AA55`).
///
/// When `allow_solid_nonzero` is `true` (same-type sandwiched 4bpp/8bpp tiles), a solid
/// non-zero color fill like `0x01, 0x01, ...` is NOT rejected as padding.
fn is_padding_or_fill(blk: &[u8], allow_solid_nonzero: bool) -> bool {
    if blk.is_empty() {
        return true;
    }
    let zeros = blk.iter().filter(|&&b| b == 0x00).count();
    let ffs = blk.iter().filter(|&&b| b == 0xFF).count();
    if zeros * 100 >= blk.len() * 96 || ffs * 100 >= blk.len() * 96 {
        return true;
    }
    let first = blk[0];
    if blk.iter().all(|&b| b == first) {
        return !allow_solid_nonzero;
    }
    // Reject repeating 2B/4B/8B/16B multi-byte build-tool fills (e.g. "budcat01", 0xDEADBEEF)
    // Only reject when the repeating period itself has >= 2 distinct bytes (so solid-color
    // non-zero tile interiors with tiny sprite edges are not rejected when sandwiched).
    if blk.len() >= 32 {
        for &period in &[2usize, 4, 8, 16] {
            if blk.len() >= period * 4 {
                let first_chunk = &blk[..period];
                let chunk_uniform = first_chunk.iter().all(|&b| b == first_chunk[0]);
                if chunk_uniform && allow_solid_nonzero {
                    continue;
                }
                let matches = blk
                    .windows(period + 1)
                    .filter(|w| w[0] == w[period])
                    .count();
                let denom = blk.len() - period;
                if matches * 100 >= denom * 92 {
                    return true;
                }
            }
        }
    }
    false
}

/// Strict ARM32 & Thumb16 anti-code firewall for a single block (`<= 512 B`).
///
/// Designed to guarantee `0 B` overlap with real ARM/Thumb functions even on small
/// `32..255 B` gaps.
fn block_has_code_signature(blk: &[u8]) -> bool {
    if window_has_code_signature(blk) {
        return true;
    }
    if blk.len() < 16 {
        return false;
    }

    // --- ARM32 checks ---
    let words = blk.as_chunks::<4>().0;
    let mut al_cond = 0usize;
    let mut arm_strong = 0usize;
    let mut arm_pro_epi = 0usize;
    let mut arm_bx_any = 0usize;
    for &wb in words {
        if wb[0] == wb[1] && wb[1] == wb[2] && wb[2] == wb[3] {
            continue;
        }
        let w = u32::from_le_bytes(wb);
        // STMFD sp!, {..., lr} | LDMFD sp!, {..., pc} | BX lr | MOV pc, lr | LDR pc, [pc, ...]
        if (w & 0xFFFF_4000) == 0xE92D_4000
            || (w & 0xFFFF_8000) == 0xE8BD_8000
            || w == 0xE12F_FF1E
            || w == 0xE1A0_F00E
            || (w & 0x0FFF_FF00) == 0x079F_F100
        {
            arm_pro_epi += 1;
        }
        if (w & 0xFFFF_FFF0) == 0xE12F_FF10 {
            arm_bx_any += 1;
        }
        if (w & 0xF000_0000) == 0xE000_0000
            && w != 0xE000_0000
            && w != 0xEEEE_EEEE
            && !(wb[0] >= 0xE0 && wb[1] >= 0xE0 && wb[2] >= 0xE0)
        {
            al_cond += 1;
            let top8 = w >> 24;
            let top16 = w >> 16;
            if top8 == 0xEA
                || top8 == 0xEB
                || (w & 0xFF7F_0000) == 0xE51F_0000
                || top16 == 0xE3A0
                || top16 == 0xE1A0
                || top16 == 0xE590
                || top16 == 0xE580
                || top16 == 0xE28D
                || top16 == 0xE24D
            {
                arm_strong += 1;
            }
        }
    }
    if arm_pro_epi >= 2
        || (arm_pro_epi >= 1 && (arm_strong >= 2 || (words.len() >= 8 && al_cond * 100 >= words.len() * 20)))
        || (arm_bx_any >= 2 && arm_strong >= 1)
        || (words.len() >= 8 && al_cond * 100 >= words.len() * 32 && arm_strong >= 2)
    {
        return true;
    }

    // --- Thumb16 checks ---
    let hws = blk.as_chunks::<2>().0;
    let mut push_lr = 0usize;
    let mut pop_pc = 0usize;
    let mut mov_pc_reg = 0usize;
    let mut interwork_epi = 0usize;
    let mut bx_lr = 0usize;
    let mut bl_pairs = 0usize;
    let mut pc_ldr = 0usize;
    let mut mov_reg = 0usize;
    let mut cond_br = 0usize;
    let mut uncond_br = 0usize;
    let mut add_sub_reg = 0usize;
    let mut ldr_str_imm = 0usize;
    let mut mov_cmp_imm = 0usize;
    let mut alu_op = 0usize;
    let mut hi_reg_op = 0usize;
    let mut shift_imm = 0usize;
    let mut core_thumb = 0usize;
    let mut same_hw = 0usize;
    let mut prev_hw: Option<u16> = None;

    for i in 0..hws.len() {
        let hw = u16::from_le_bytes(hws[i]);
        if prev_hw == Some(hw) {
            same_hw += 1;
        }
        prev_hw = Some(hw);

        let lo = (hw & 0xFF) as u8;
        let is_valid_rlist = matches!(
            lo,
            0x00 | 0x01 | 0x02 | 0x03 | 0x04 | 0x06 | 0x07 | 0x08 | 0x0C | 0x0E | 0x0F
                | 0x10 | 0x18 | 0x1C | 0x1E | 0x1F | 0x30 | 0x38 | 0x3C | 0x3E | 0x3F
                | 0x70 | 0x78 | 0x7C | 0x7E | 0x7F | 0xF0 | 0xF8 | 0xFC | 0xFE | 0xFF
        );
        if (hw & 0xFF00) == 0xB500 && is_valid_rlist {
            push_lr += 1;
        } else if (hw & 0xFF00) == 0xBD00 && is_valid_rlist {
            pop_pc += 1;
        } else if (hw & 0xFFC7) == 0x4687 {
            mov_pc_reg += 1;
        }
        if hw == 0x4770 {
            bx_lr += 1;
        }

        if (hw & 0xF800) == 0x4800 {
            pc_ldr += 1;
            core_thumb += 1;
        } else if (hw & 0xFFC0) == 0x1C00 {
            mov_reg += 1;
            core_thumb += 1;
        } else if (hw & 0xFC00) == 0x1800 {
            add_sub_reg += 1;
            core_thumb += 1;
        } else if (hw & 0xE000) == 0x6000 || (hw & 0xF000) == 0x8000 {
            ldr_str_imm += 1;
            core_thumb += 1;
        } else if (hw & 0xF000) == 0x2000 {
            mov_cmp_imm += 1;
            core_thumb += 1;
        } else if (hw & 0xFC00) == 0x4000 {
            alu_op += 1;
            core_thumb += 1;
        } else if (hw & 0xFC00) == 0x4400 {
            hi_reg_op += 1;
            core_thumb += 1;
        } else if (hw & 0xE000) == 0x0000 && hw != 0x0000 && (hw & 0x07C0) != 0 {
            shift_imm += 1;
            core_thumb += 1;
        } else if (hw & 0xF000) == 0xD000 && (hw & 0x0F00) < 0x0E00 {
            cond_br += 1;
            core_thumb += 1;
        } else if (hw & 0xF800) == 0xE000 {
            uncond_br += 1;
            core_thumb += 1;
        }

        if i + 1 < hws.len() {
            let next = u16::from_le_bytes(hws[i + 1]);
            // Thumb interworking epilogue: POP {r0..r3}; BX r0..r3
            if matches!(
                (hw, next),
                (0xBC01, 0x4700) | (0xBC02, 0x4708) | (0xBC04, 0x4710) | (0xBC08, 0x4718)
            ) {
                interwork_epi += 1;
            }
            let hi_off = hw & 0x07FF;
            if (hw & 0xF800) == 0xF000
                && (hi_off <= 0x01FF || hi_off >= 0x0600)
                && (next & 0xF800) == 0xF800
                && next != 0xFFFF
                && !(hw == 0xF000 && next == 0xF800)
            {
                bl_pairs += 1;
            }
        }
    }

    let thumb_families = usize::from(mov_reg >= 2)
        + usize::from(pc_ldr >= 2)
        + usize::from(cond_br + uncond_br >= 2)
        + usize::from(ldr_str_imm >= 4)
        + usize::from(add_sub_reg >= 2)
        + usize::from(mov_cmp_imm >= 3)
        + usize::from(alu_op >= 2)
        + usize::from(hi_reg_op >= 3);

    // Require genuine Thumb instruction context alongside PUSH/POP/BX/BL so accidental
    // 0xB5xx/0xBDxx pixel pairs in 4bpp/8bpp tile banks are never falsely rejected as code.
    let has_thumb_body = core_thumb * 100 >= hws.len() * 35
        && (thumb_families >= 3 || (mov_reg + pc_ldr + cond_br + bl_pairs >= 3));
    if interwork_epi >= 1
        || (push_lr >= 1 && pop_pc >= 1 && (has_thumb_body || bx_lr >= 1 || mov_reg >= 1 || pc_ldr >= 1))
        || ((push_lr >= 1 || pop_pc >= 1 || mov_pc_reg >= 1) && has_thumb_body)
        || (bx_lr >= 2 && has_thumb_body)
        || (bl_pairs >= 2 && has_thumb_body)
        || (bx_lr >= 1 && pc_ldr >= 2 && core_thumb * 100 >= hws.len() * 30)
    {
        return true;
    }

    if hws.len() >= 32
        && same_hw * 100 < hws.len() * 12
        && (cond_br + uncond_br >= 2 || pc_ldr >= 2)
        && (mov_reg >= 2 || (hi_reg_op >= 3 && add_sub_reg >= 3 && shift_imm >= 4))
        && ldr_str_imm >= 4
        && thumb_families >= 4
        && core_thumb * 100 >= hws.len() * 52
    {
        return true;
    }

    false
}

/// Sliding-window strict code firewall over a full candidate region.
pub fn region_has_strict_code_signature(slice: &[u8]) -> bool {
    if region_has_code_signature(slice) {
        return true;
    }
    const WIN: usize = 512;
    if slice.len() <= WIN {
        return block_has_code_signature(slice);
    }
    let mut pos = 0usize;
    while pos < slice.len() {
        let end = (pos + WIN).min(slice.len());
        if block_has_code_signature(&slice[pos..end]) {
            return true;
        }
        if end == slice.len() {
            break;
        }
        pos += WIN / 2;
    }
    false
}

/// Returns `true` if `blk` looks like printable ASCII, UTF-16LE ASCII, or Shift-JIS text.
fn is_text_like(blk: &[u8]) -> bool {
    // Strip trailing NUL padding before checking text statistics so NUL-padded strings are caught.
    let trimmed_end = blk
        .iter()
        .rposition(|&b| b != 0x00)
        .map_or(0, |idx| idx + 1);
    let blk = if trimmed_end >= 16 {
        &blk[..trimmed_end]
    } else {
        blk
    };
    if blk.len() < 16 {
        return false;
    }
    let mut printable = 0usize;
    let mut alnum_space = 0usize;
    let mut alpha = 0usize;
    let mut word_sep = 0usize;
    let mut same_adj = 0usize;
    let mut odd_counts = [0usize; 256];
    let mut max_odd = 0usize;
    let odd_total = blk.len() / 2;

    for (i, &b) in blk.iter().enumerate() {
        if i > 0 && b == blk[i - 1] {
            same_adj += 1;
        }
        if (0x20..=0x7E).contains(&b) || matches!(b, 0x00 | 0x09 | 0x0A | 0x0D) {
            printable += 1;
        }
        if matches!(b, b' ' | 0x00 | b'\n' | b'\r' | b'\t') {
            word_sep += 1;
        }
        if b.is_ascii_alphanumeric() || b == b' ' {
            alnum_space += 1;
        }
        if b.is_ascii_alphabetic() {
            alpha += 1;
        }
        if i % 2 == 1 {
            let c = &mut odd_counts[b as usize];
            *c += 1;
            if *c > max_odd {
                max_odd = *c;
            }
        }
    }

    // Standard ASCII text check (skip when odd bytes are concentrated, e.g. Palette-2 0x20xx tilemaps)
    if max_odd * 100 < odd_total * 65
        && same_adj * 100 < blk.len() * 25
        && printable * 100 >= blk.len() * 80
        && alnum_space * 100 >= blk.len() * 52
        && alpha * 100 >= blk.len() * 32
        && word_sep * 100 >= blk.len() * 3
    {
        return true;
    }

    // UTF-16LE ASCII text check (odd bytes == 0x00 and even bytes are printable ASCII letters/spaces)
    if blk.len() >= 32 {
        let hws = blk.as_chunks::<2>().0;
        let mut utf16_print = 0usize;
        let mut utf16_alpha = 0usize;
        for &[lo, hi] in hws {
            if hi == 0x00 && ((0x20..=0x7E).contains(&lo) || matches!(lo, 0x00 | 0x0A | 0x0D)) {
                utf16_print += 1;
                if lo.is_ascii_alphabetic() {
                    utf16_alpha += 1;
                }
            }
        }
        if utf16_print * 100 >= hws.len() * 88 && utf16_alpha * 100 >= hws.len() * 45 {
            return true;
        }
    }

    // Reject any embedded ASCII word / save-library tag (e.g. "EEPROM_V122", "SRAM_V", "FLASH")
    // Require >= 4 distinct letters/underscores in a >= 6-byte run so 2-color 4bpp tiles
    // using nibbles 4..7 (e.g. 0x44, 0x54 = 'D', 'T') are never falsely rejected as text.
    let mut run_start: Option<usize> = None;
    for (idx, &b) in blk.iter().enumerate() {
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = *run_start.get_or_insert(idx);
            let run_len = idx + 1 - start;
            if run_len >= 6 {
                let mut distinct_mask = 0u64;
                for &rb in &blk[start..=idx] {
                    let bit = if rb == b'_' {
                        62
                    } else if rb.is_ascii_uppercase() {
                        (rb - b'A') as u32
                    } else {
                        26 + (rb - b'a') as u32
                    };
                    distinct_mask |= 1u64 << bit;
                }
                if distinct_mask.count_ones() >= 4 {
                    return true;
                }
            }
        } else {
            run_start = None;
        }
    }

    // Shift-JIS text check (dense valid Shift-JIS 2-byte kanji/kana pairs)
    if blk.len() >= 32 {
        let mut i = 0usize;
        let mut sjis_pairs = 0usize;
        let mut sjis_kana = 0usize;
        let mut sjis_bytes = 0usize;
        while i + 1 < blk.len() {
            let b0 = blk[i];
            let b1 = blk[i + 1];
            if ((0x81..=0x9F).contains(&b0) || (0xE0..=0xEA).contains(&b0))
                && ((0x40..=0x7E).contains(&b1) || (0x80..=0xFC).contains(&b1))
                && b0 != b1
            {
                sjis_pairs += 1;
                if (b0 == 0x82 && (0x9F..=0xF1).contains(&b1))
                    || (b0 == 0x83 && (0x40..=0x96).contains(&b1))
                    || (b0 == 0x81 && (0x40..=0x7E).contains(&b1))
                {
                    sjis_kana += 1;
                }
                sjis_bytes += 2;
                i += 2;
            } else if b0 == 0x00 || b0 == 0x0A || (0x20..=0x7E).contains(&b0) {
                sjis_bytes += 1;
                i += 1;
            } else {
                i += 1;
            }
        }
        if (sjis_kana >= 4 && blk.len() <= 256)
            || (sjis_pairs >= 8
                && sjis_bytes * 100 >= blk.len() * 82
                && sjis_pairs * 200 >= blk.len() * 50)
        {
            return true;
        }
    }

    false
}

/// Returns `true` if `blk` contains a cluster of valid `0x08xxxxxx` ROM pointers
/// (indicating a pointer table or script rather than raw graphics).
fn has_rom_pointer_cluster(blk: &[u8], effective_rom_len: usize) -> bool {
    if blk.len() < 16 {
        return false;
    }
    let min_bus = ROM_BUS_BASE + HEADER_SIZE as u32;
    let max_bus = ROM_BUS_BASE + effective_rom_len.min(MAX_ROM_SIZE) as u32;
    let words = blk.as_chunks::<4>().0;
    let mut ptrs = 0usize;
    let mut distinct: HashSet<u32> = HashSet::new();
    for &wb in words {
        let v = u32::from_le_bytes(wb);
        if v >= min_bus && v < max_bus {
            ptrs += 1;
            if distinct.len() < 8 {
                distinct.insert(v);
            }
        }
    }
    if blk.len() < 128 {
        ptrs >= 1
    } else if blk.len() <= 256 {
        ptrs >= 2
    } else {
        ptrs * 100 >= words.len() * 10 && distinct.len() >= 3
    }
}

/// Trim leading and trailing pure `0x00`/`0xFF` padding runs and align the remaining
/// slice length to `unit_stride` (e.g. 32 for 4bpp, 64 for 8bpp, 2 for tilemap).
fn align_gap_slice(
    rom: &[u8],
    gap_start: usize,
    gap_end: usize,
    unit_stride: usize,
    max_lead_trim: usize,
) -> Option<(usize, usize)> {
    if gap_end <= gap_start || gap_end > rom.len() {
        return None;
    }
    let mut s = gap_start;
    let mut e = gap_end;

    // Trim large leading/trailing pure 0x00/0xFF padding runs (>= 64 B) on stride boundaries
    // so a padding cushion at the edge of a tile bank never blocks recovery.
    let stride_trim = unit_stride.max(4);
    while e - s >= stride_trim * 3 {
        let lead = &rom[s..s + stride_trim];
        if lead.iter().all(|&b| b == 0x00) || lead.iter().all(|&b| b == 0xFF) {
            s += stride_trim;
        } else {
            break;
        }
    }
    while e - s >= stride_trim * 3 {
        let trail = &rom[e - stride_trim..e];
        if trail.iter().all(|&b| b == 0x00) || trail.iter().all(|&b| b == 0xFF) {
            e -= stride_trim;
        } else {
            break;
        }
    }

    // Trim trailing 0x00/0xFF alignment slack (up to unit_stride - 1)
    let rem = (e - s) % unit_stride;
    if rem != 0 {
        let trail = &rom[e - rem..e];
        if trail.iter().all(|&b| b == 0x00 || b == 0xFF) {
            e -= rem;
        } else if rem <= max_lead_trim
            && rom[s..s + rem].iter().all(|&b| b == 0x00 || b == 0xFF)
        {
            s += rem;
        } else {
            e -= rem;
        }
    }

    // If still not aligned to 4 bytes when unit_stride >= 32, check if small leading 00/FF pad aligns it
    if unit_stride >= 32 && !s.is_multiple_of(4) {
        let lead = (4 - (s % 4)) % 4;
        if lead <= max_lead_trim
            && s + lead < e
            && rom[s..s + lead].iter().all(|&b| b == 0x00 || b == 0xFF)
        {
            s += lead;
            let new_rem = (e - s) % unit_stride;
            e -= new_rem;
        }
    }

    if e > s && (e - s).is_multiple_of(unit_stride) {
        Some((s, e))
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// Structural Metrics & Validators
// ---------------------------------------------------------------------------

struct Stats4bpp {
    total_tiles: usize,
    non_empty_tiles: usize,
    distinct_bytes: usize,
    horiz_nib_match_nz: f64,
    horiz_nib_near_nz: f64,
    vert_nib_match_nz: f64,
    vert_nib_near_nz: f64,
    vert_byte_s4_nz: f64,
    vert_byte_s8_nz: f64,
    horiz_byte_nz: f64,
    mean_unique_nibbles: f64,
    entropy: f64,
}

fn compute_4bpp_stats(slice: &[u8]) -> Stats4bpp {
    let len32 = slice.len() & !31;
    let sample = &slice[..len32];
    let mut seen = [false; 256];
    let mut distinct_bytes = 0usize;
    for &b in sample {
        if !seen[b as usize] {
            seen[b as usize] = true;
            distinct_bytes += 1;
        }
    }

    let mut total_tiles = 0usize;
    let mut non_empty_tiles = 0usize;
    let mut sum_unique_nibbles = 0usize;
    let mut hn_tot = 0usize;
    let mut hn_match = 0usize;
    let mut hn_near = 0usize;
    let mut vn_tot = 0usize;
    let mut vn_match = 0usize;
    let mut vn_near = 0usize;
    let mut vb4_tot = 0usize;
    let mut vb4_match = 0usize;

    for tile in sample.as_chunks::<32>().0 {
        total_tiles += 1;
        let mut nib_mask = 0u16;
        let mut nz = false;
        for &b in tile {
            if b != 0 {
                nz = true;
            }
            nib_mask |= 1u16 << (b & 0x0F);
            nib_mask |= 1u16 << (b >> 4);
        }
        if nz {
            non_empty_tiles += 1;
            sum_unique_nibbles += nib_mask.count_ones() as usize;
        }
        for r in 0..8 {
            let row = &tile[r * 4..r * 4 + 4];
            let pix = [
                row[0] & 0x0F,
                row[0] >> 4,
                row[1] & 0x0F,
                row[1] >> 4,
                row[2] & 0x0F,
                row[2] >> 4,
                row[3] & 0x0F,
                row[3] >> 4,
            ];
            for c in 0..7 {
                let a = pix[c];
                let b = pix[c + 1];
                if a != 0 || b != 0 {
                    hn_tot += 1;
                    if a == b {
                        hn_match += 1;
                        hn_near += 1;
                    } else if a.abs_diff(b) == 1 || (c + 2 < 8 && a == pix[c + 2]) {
                        hn_near += 1;
                    }
                }
            }
        }
        for r in 0..7 {
            let r0 = &tile[r * 4..r * 4 + 4];
            let r1 = &tile[(r + 1) * 4..(r + 1) * 4 + 4];
            for c in 0..4 {
                let a = r0[c];
                let b = r1[c];
                if a != 0 || b != 0 {
                    vb4_tot += 1;
                    if a == b {
                        vb4_match += 1;
                    }
                    let al = a & 0x0F;
                    let bl = b & 0x0F;
                    if al != 0 || bl != 0 {
                        vn_tot += 1;
                        if al == bl {
                            vn_match += 1;
                            vn_near += 1;
                        } else if al.abs_diff(bl) == 1 {
                            vn_near += 1;
                        }
                    }
                    let ah = a >> 4;
                    let bh = b >> 4;
                    if ah != 0 || bh != 0 {
                        vn_tot += 1;
                        if ah == bh {
                            vn_match += 1;
                            vn_near += 1;
                        } else if ah.abs_diff(bh) == 1 {
                            vn_near += 1;
                        }
                    }
                }
            }
        }
    }

    let len64 = len32 & !63;
    let mut hb8_tot = 0usize;
    let mut hb8_match = 0usize;
    let mut vb8_tot = 0usize;
    let mut vb8_match = 0usize;
    for tile in sample[..len64].as_chunks::<64>().0 {
        for r in 0..8 {
            let row = &tile[r * 8..r * 8 + 8];
            for c in 0..7 {
                if row[c] != 0 || row[c + 1] != 0 {
                    hb8_tot += 1;
                    if row[c] == row[c + 1] {
                        hb8_match += 1;
                    }
                }
            }
            if r < 7 {
                let nr = &tile[(r + 1) * 8..(r + 1) * 8 + 8];
                for c in 0..8 {
                    if row[c] != 0 || nr[c] != 0 {
                        vb8_tot += 1;
                        if row[c] == nr[c] {
                            vb8_match += 1;
                        }
                    }
                }
            }
        }
    }

    Stats4bpp {
        total_tiles,
        non_empty_tiles,
        distinct_bytes,
        horiz_nib_match_nz: if hn_tot > 0 { hn_match as f64 / hn_tot as f64 } else { 0.0 },
        horiz_nib_near_nz: if hn_tot > 0 { hn_near as f64 / hn_tot as f64 } else { 0.0 },
        vert_nib_match_nz: if vn_tot > 0 { vn_match as f64 / vn_tot as f64 } else { 0.0 },
        vert_nib_near_nz: if vn_tot > 0 { vn_near as f64 / vn_tot as f64 } else { 0.0 },
        vert_byte_s4_nz: if vb4_tot > 0 { vb4_match as f64 / vb4_tot as f64 } else { 0.0 },
        vert_byte_s8_nz: if vb8_tot > 0 { vb8_match as f64 / vb8_tot as f64 } else { 0.0 },
        horiz_byte_nz: if hb8_tot > 0 { hb8_match as f64 / hb8_tot as f64 } else { 0.0 },
        mean_unique_nibbles: if non_empty_tiles > 0 {
            sum_unique_nibbles as f64 / non_empty_tiles as f64
        } else {
            16.0
        },
        entropy: shannon_entropy(sample),
    }
}

struct Stats8bpp {
    distinct_bytes: usize,
    horiz_match_nz: f64,
    horiz_near_nz: f64,
    vert_s8_match_nz: f64,
    vert_s8_near_nz: f64,
    vert_s240_match_nz: f64,
    entropy: f64,
}

fn compute_8bpp_stats(slice: &[u8]) -> Stats8bpp {
    let len64 = slice.len() & !63;
    let sample = &slice[..len64];
    let mut seen = [false; 256];
    let mut distinct_bytes = 0usize;
    for &b in sample {
        if !seen[b as usize] {
            seen[b as usize] = true;
            distinct_bytes += 1;
        }
    }

    let mut h_tot = 0usize;
    let mut h_match = 0usize;
    let mut h_near = 0usize;
    let mut v8_tot = 0usize;
    let mut v8_match = 0usize;
    let mut v8_near = 0usize;

    for tile in sample.as_chunks::<64>().0 {
        for r in 0..8 {
            let row = &tile[r * 8..r * 8 + 8];
            for c in 0..7 {
                let a = row[c];
                let b = row[c + 1];
                if a != 0 || b != 0 {
                    h_tot += 1;
                    if a == b {
                        h_match += 1;
                        h_near += 1;
                    } else if a.abs_diff(b) <= 2 {
                        h_near += 1;
                    }
                }
            }
            if r < 7 {
                let nr = &tile[(r + 1) * 8..(r + 1) * 8 + 8];
                for c in 0..8 {
                    let a = row[c];
                    let b = nr[c];
                    if a != 0 || b != 0 {
                        v8_tot += 1;
                        if a == b {
                            v8_match += 1;
                            v8_near += 1;
                        } else if a.abs_diff(b) <= 2 {
                            v8_near += 1;
                        }
                    }
                }
            }
        }
    }

    let mut v240_tot = 0usize;
    let mut v240_match = 0usize;
    if sample.len() >= 480 {
        for i in 0..(sample.len() - 240) {
            let a = sample[i];
            let b = sample[i + 240];
            if a != 0 || b != 0 {
                v240_tot += 1;
                if a == b {
                    v240_match += 1;
                }
            }
        }
    }

    Stats8bpp {
        distinct_bytes,
        horiz_match_nz: if h_tot > 0 { h_match as f64 / h_tot as f64 } else { 0.0 },
        horiz_near_nz: if h_tot > 0 { h_near as f64 / h_tot as f64 } else { 0.0 },
        vert_s8_match_nz: if v8_tot > 0 { v8_match as f64 / v8_tot as f64 } else { 0.0 },
        vert_s8_near_nz: if v8_tot > 0 { v8_near as f64 / v8_tot as f64 } else { 0.0 },
        vert_s240_match_nz: if v240_tot > 0 { v240_match as f64 / v240_tot as f64 } else { 0.0 },
        entropy: shannon_entropy(sample),
    }
}

/// Strictness tier based on neighbor context.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Strictness {
    /// Both immediate neighbors are verified of this exact same graphics format.
    SameTypeSandwiched,
    /// Between two palettes or between palette + verified graphics asset.
    PaletteAnchored,
    /// Single graphics neighbor or ROM-pointer anchored.
    SingleAnchored,
}

fn validate_4bpp_candidate(slice: &[u8], effective_rom_len: usize, mode: Strictness) -> bool {
    if slice.len() < 64 || !slice.len().is_multiple_of(32) {
        return false;
    }
    let allow_solid = mode == Strictness::SameTypeSandwiched;
    if is_padding_or_fill(slice, allow_solid)
        || region_has_strict_code_signature(slice)
        || is_text_like(slice)
        || has_rom_pointer_cluster(slice, effective_rom_len)
    {
        return false;
    }
    // Reject monotonic byte ramps / lookup tables (e.g. 0x22, 0x23, 0x24, 0x25...)
    let mono_inc = slice
        .windows(2)
        .filter(|w| w[1] == w[0].wrapping_add(1) && w[0] != 0x00 && w[0] != 0xFF)
        .count();
    if mono_inc * 100 >= slice.len() * 20 {
        return false;
    }
    // Reject 12-byte struct tables (e.g. `00000000 01000101 xxxxffff`) and 2-byte constant-pair runs (`75007500...`)
    if slice.len() >= 48 {
        let p12 = slice.windows(13).filter(|w| w[0] == w[12]).count();
        if p12 * 100 >= (slice.len() - 12) * 62 {
            let distinct_in_12: HashSet<u8> = slice[..12].iter().copied().collect();
            if distinct_in_12.len() >= 3 {
                return false;
            }
        }
        let p2_alt = slice
            .windows(3)
            .filter(|w| w[0] == w[2] && w[0] != w[1])
            .count();
        if p2_alt * 100 >= (slice.len() - 2) * 50 {
            return false;
        }
    }

    let s = compute_4bpp_stats(slice);
    // Reject 4-byte struct tables where 1..=3 non-zero column bytes (e.g. 0xF8, 0xFF) are
    // constant across >= 85% of all 4-byte rows while the remaining column varies.
    let rows4 = slice.as_chunks::<4>().0;
    if rows4.len() >= 16 && s.distinct_bytes >= 8 {
        let mut const_nz_cols = 0usize;
        for col in 0..4 {
            let mut counts = [0usize; 256];
            let mut max_nz = 0usize;
            for r in rows4 {
                let b = r[col];
                if b != 0 {
                    let c = &mut counts[b as usize];
                    *c += 1;
                    if *c > max_nz {
                        max_nz = *c;
                    }
                }
            }
            if max_nz * 100 >= rows4.len() * 85 {
                const_nz_cols += 1;
            }
        }
        if (1..=3).contains(&const_nz_cols) {
            return false;
        }
    }

    if s.total_tiles < 2 || s.non_empty_tiles == 0 || (!allow_solid && s.distinct_bytes < 3) {
        return false;
    }
    if slice.len() >= 256 && s.non_empty_tiles * 10 < s.total_tiles {
        return false;
    }
    // Reject 4-byte struct tables where stride-4 columns match (0xFF/0x00) but horizontal
    // pixel runs are absent (real 4bpp sprites always have horizontal nibble coherence).
    if s.horiz_nib_match_nz < 0.15 {
        return false;
    }
    match mode {
        Strictness::SameTypeSandwiched => {
            if s.entropy >= 6.95 {
                return false;
            }
            let exact_ok = s.horiz_nib_match_nz >= 0.20 && s.vert_nib_match_nz >= 0.16;
            let dither_ok = s.horiz_nib_near_nz >= 0.30
                && s.vert_nib_near_nz >= 0.25
                && s.horiz_nib_match_nz >= 0.15;
            exact_ok || dither_ok
        }
        Strictness::PaletteAnchored => {
            if s.entropy >= 6.65 || s.mean_unique_nibbles > 11.5 {
                return false;
            }
            let h_ok = s.horiz_nib_match_nz >= 0.26 || s.horiz_nib_near_nz >= 0.38;
            let v_ok = s.vert_nib_match_nz >= 0.22 || s.vert_nib_near_nz >= 0.32;
            let not_8bpp = s.horiz_nib_match_nz + 0.04 >= s.horiz_byte_nz
                || s.vert_byte_s4_nz >= s.vert_byte_s8_nz;
            h_ok && v_ok && not_8bpp
        }
        Strictness::SingleAnchored => {
            if s.entropy >= 6.35 || s.mean_unique_nibbles > 10.5 {
                return false;
            }
            if s.total_tiles >= 3 && s.non_empty_tiles < 2 {
                return false;
            }
            let h_ok = s.horiz_nib_match_nz >= 0.30 || s.horiz_nib_near_nz >= 0.44;
            let v_ok = s.vert_nib_match_nz >= 0.26 || s.vert_nib_near_nz >= 0.38;
            let not_8bpp = s.horiz_nib_match_nz >= s.horiz_byte_nz
                && s.vert_byte_s4_nz + 0.03 >= s.vert_byte_s8_nz;
            h_ok && v_ok && not_8bpp
        }
    }
}

fn validate_8bpp_candidate(slice: &[u8], effective_rom_len: usize, mode: Strictness) -> bool {
    let min_bytes = match mode {
        Strictness::SameTypeSandwiched => 64,
        Strictness::PaletteAnchored | Strictness::SingleAnchored => 128,
    };
    if slice.len() < min_bytes || !slice.len().is_multiple_of(64) {
        return false;
    }
    if is_padding_or_fill(slice, mode == Strictness::SameTypeSandwiched)
        || region_has_strict_code_signature(slice)
        || is_text_like(slice)
        || has_rom_pointer_cluster(slice, effective_rom_len)
    {
        return false;
    }
    // Reject 12-byte struct tables (e.g. `00000000 01000101 xxxxffff`) masquerading as 8bpp
    if slice.len() >= 48 {
        let p12 = slice.windows(13).filter(|w| w[0] == w[12]).count();
        if p12 * 100 >= (slice.len() - 12) * 62 {
            let distinct_in_12: HashSet<u8> = slice[..12].iter().copied().collect();
            if distinct_in_12.len() >= 3 {
                return false;
            }
        }
    }
    let s = compute_8bpp_stats(slice);
    if mode != Strictness::SameTypeSandwiched && s.distinct_bytes < 3 {
        return false;
    }
    match mode {
        Strictness::SameTypeSandwiched => {
            if s.entropy >= 6.95 {
                return false;
            }
            if slice.len() == 64 && s.entropy > 6.0 {
                return false;
            }
            let exact_ok = s.horiz_match_nz >= 0.18 || s.vert_s8_match_nz >= 0.16;
            let near_ok = s.horiz_near_nz >= 0.28 && s.vert_s8_near_nz >= 0.24;
            exact_ok || near_ok || s.vert_s240_match_nz >= 0.26
        }
        Strictness::PaletteAnchored => {
            if s.entropy >= 6.45 || s.entropy < 0.6 {
                return false;
            }
            let tiled_ok = (s.horiz_match_nz >= 0.26 && s.vert_s8_match_nz >= 0.20)
                || (s.horiz_near_nz >= 0.38 && s.vert_s8_near_nz >= 0.30);
            let mode4_ok = s.horiz_match_nz >= 0.28 && s.vert_s240_match_nz >= 0.26;
            tiled_ok || mode4_ok
        }
        Strictness::SingleAnchored => {
            if s.entropy >= 6.25 || s.entropy < 0.7 {
                return false;
            }
            let tiled_ok = s.horiz_match_nz >= 0.32 && s.vert_s8_match_nz >= 0.24;
            let mode4_ok = s.horiz_match_nz >= 0.32 && s.vert_s240_match_nz >= 0.30;
            tiled_ok || mode4_ok
        }
    }
}

fn validate_tilemap_candidate(slice: &[u8], effective_rom_len: usize, mode: Strictness) -> bool {
    if slice.len() < 64 || !slice.len().is_multiple_of(2) {
        return false;
    }
    if is_padding_or_fill(slice, false)
        || region_has_strict_code_signature(slice)
        || is_text_like(slice)
        || has_rom_pointer_cluster(slice, effective_rom_len)
    {
        return false;
    }
    let h = shannon_entropy(slice);
    let max_h = match mode {
        Strictness::SameTypeSandwiched => 6.80,
        Strictness::PaletteAnchored => 6.45,
        Strictness::SingleAnchored => 6.20,
    };
    if h >= max_h {
        return false;
    }

    let entries = slice.as_chunks::<2>().0;
    let count = entries.len();
    if count < 32 {
        return false;
    }

    let mut pal_counts = [0usize; 16];
    let mut flip_count = 0usize;
    let mut ffff_count = 0usize;
    let mut non_trivial = 0usize;
    let mut nt_pairs = 0usize;
    let mut coh_pairs2 = 0usize;
    let mut coh_pairs4 = 0usize;
    let mut small_both = 0usize;
    let mut neg_wrap = 0usize;
    let mut hi_small = 0usize;
    let mut distinct: HashSet<u16> = HashSet::new();
    let mut prev_w: Option<u16> = None;

    for &pair in entries {
        let w = u16::from_le_bytes(pair);
        if pair[0] <= 0x0F && pair[1] <= 0x0F {
            small_both += 1;
        }
        if pair[1] <= 0x03 {
            hi_small += 1;
        }
        if w >= 0xF800 {
            neg_wrap += 1;
        }
        let is_triv = w == 0x0000 || w == 0xFFFF;
        if w == 0xFFFF {
            ffff_count += 1;
        } else if !is_triv {
            non_trivial += 1;
            if distinct.len() < 128 {
                distinct.insert(w);
            }
        }
        if (w & 0x0C00) != 0 {
            flip_count += 1;
        }
        pal_counts[(w >> 12) as usize] += 1;

        if let Some(pw) = prev_w {
            let prev_triv = pw == 0x0000 || pw == 0xFFFF;
            if !(is_triv && prev_triv) {
                nt_pairs += 1;
                let diff = (w & 0x03FF).abs_diff(pw & 0x03FF);
                if diff <= 2 {
                    coh_pairs2 += 1;
                }
                if diff <= 4 {
                    coh_pairs4 += 1;
                }
            }
        }
        prev_w = Some(w);
    }

    // Reject 8-bit small-index pairs (0x00..0x0F in both bytes) and signed audio/LUT wrap
    if small_both * 100 >= count * 85
        || ffff_count * 100 >= count * 8
        || neg_wrap * 100 >= count * 20
        || non_trivial < 4
        || distinct.len() < 3
    {
        return false;
    }

    // Reject 32-bit u32 integer tables masquerading as 16-bit tilemaps
    // (where >= 82% of odd-indexed u16s are 0x0000 while even-indexed u16s are non-zero).
    let half_entries = count / 2;
    if half_entries >= 8 {
        let mut even_zero = 0usize;
        let mut odd_zero = 0usize;
        for (idx, &pair) in entries.iter().enumerate() {
            if pair == [0, 0] {
                if idx % 2 == 0 {
                    even_zero += 1;
                } else {
                    odd_zero += 1;
                }
            }
        }
        if odd_zero * 100 >= half_entries * 82 && even_zero * 100 < half_entries * 55 {
            return false;
        }
    }

    // Reject linear arithmetic-progression / fixed-point LUTs (e.g. 0, 6, 12, 18, 25, 31...)
    let mut step_lut = 0usize;
    let mut nz_step_tot = 0usize;
    for pair2 in entries.windows(2) {
        let a = u16::from_le_bytes(pair2[0]);
        let b = u16::from_le_bytes(pair2[1]);
        if a != 0 || b != 0 {
            nz_step_tot += 1;
            let d = b.wrapping_sub(a);
            if (3..=16).contains(&d) {
                step_lut += 1;
            }
        }
    }
    if nz_step_tot >= 12 && step_lut * 100 >= nz_step_tot * 40 {
        return false;
    }

    pal_counts.sort_unstable();
    let top2 = pal_counts[15] + pal_counts[14];
    let top3 = top2 + pal_counts[13];
    let top4 = top3 + pal_counts[12];

    // Check 2x2 metatile pair coherence
    let mut mt_tot = 0usize;
    let mut mt_coh = 0usize;
    for pair2 in entries.as_chunks::<2>().0 {
        let a = u16::from_le_bytes(pair2[0]);
        let b = u16::from_le_bytes(pair2[1]);
        if !((a == 0x0000 || a == 0xFFFF) && (b == 0x0000 || b == 0xFFFF)) {
            mt_tot += 1;
            if (a & 0x03FF).abs_diff(b & 0x03FF) <= 2 && (a >> 12) == (b >> 12) {
                mt_coh += 1;
            }
        }
    }

    // Check vertical row-stride 16 or 32 coherence
    let mut vert_ok = false;
    for &row_stride in &[32usize, 16] {
        if count >= row_stride * 2 {
            let mut v_tot = 0usize;
            let mut v_coh = 0usize;
            for i in 0..(count - row_stride) {
                let a = u16::from_le_bytes(entries[i]);
                let b = u16::from_le_bytes(entries[i + row_stride]);
                if !((a == 0x0000 || a == 0xFFFF) && (b == 0x0000 || b == 0xFFFF)) {
                    v_tot += 1;
                    if (a & 0x03FF).abs_diff(b & 0x03FF) <= 32 && (a >> 12) == (b >> 12) {
                        v_coh += 1;
                    }
                }
            }
            if v_tot >= 16 && v_coh * 100 >= v_tot * 48 {
                vert_ok = true;
                break;
            }
        }
    }

    match mode {
        Strictness::SameTypeSandwiched => {
            if flip_count * 100 > count * 55 || top4 * 100 < count * 68 {
                return false;
            }
            let horiz_ok = nt_pairs >= 8 && coh_pairs4 * 100 >= nt_pairs * 24;
            let mt_ok = mt_tot >= 8 && mt_coh * 100 >= mt_tot * 45;
            let compact_vocab = distinct.len() * 2 <= count;
            horiz_ok || mt_ok || vert_ok || compact_vocab
        }
        Strictness::PaletteAnchored => {
            if flip_count * 100 > count * 45
                || top3 * 100 < count * 75
                || distinct.len() < 4
                || non_trivial * 100 < count * 15
            {
                return false;
            }
            let horiz_ok = nt_pairs >= 12 && coh_pairs2 * 100 >= nt_pairs * 36;
            let mt_ok = mt_tot >= 12 && mt_coh * 100 >= mt_tot * 56;
            horiz_ok || mt_ok || vert_ok
        }
        Strictness::SingleAnchored => {
            if flip_count * 100 > count * 40
                || distinct.len() < 4
                || non_trivial * 100 < count * 20
            {
                return false;
            }
            let pal_ok = top2 * 100 >= count * 80 || hi_small * 100 >= count * 95;
            if !pal_ok {
                return false;
            }
            let horiz_ok = nt_pairs >= 12 && coh_pairs2 * 100 >= nt_pairs * 40;
            let mt_ok = mt_tot >= 12 && mt_coh * 100 >= mt_tot * 60;
            horiz_ok || mt_ok || vert_ok
        }
    }
}

/// Strict BGR555 GBA palette validator (`32` or `512` B — or `64/128/256 B` when sandwiched
/// between two palettes — 100% bit-15 clear, genuine 3-channel RGB distribution, rejecting
/// small-integer byte tables and code/text).
fn validate_palette_candidate(
    slice: &[u8],
    effective_rom_len: usize,
    allow_multi_subpal: bool,
) -> bool {
    let valid_len = if allow_multi_subpal {
        matches!(slice.len(), 32 | 64 | 128 | 256 | 512)
    } else {
        matches!(slice.len(), 32 | 512)
    };
    if !valid_len {
        return false;
    }
    if is_padding_or_fill(slice, false)
        || region_has_strict_code_signature(slice)
        || is_text_like(slice)
        || has_rom_pointer_cluster(slice, effective_rom_len)
    {
        return false;
    }
    let h = shannon_entropy(slice);
    if !(2.0..6.7).contains(&h) {
        return false;
    }
    let entries = slice.as_chunks::<2>().0;
    let mut distinct: HashSet<u16> = HashSet::new();
    let mut r_mask = 0u32;
    let mut g_mask = 0u32;
    let mut b_mask = 0u32;
    let mut mono_inc = 0usize;
    let mut zero_entries = 0usize;
    let mut hi_bright = 0usize;
    let mut lo_bright = 0usize;
    let mut prev: Option<u16> = None;

    for &pair in entries {
        let w = u16::from_le_bytes(pair);
        // GBA BGR555 palettes have bit 15 strictly clear
        if (w & 0x8000) != 0 {
            return false;
        }
        if w == 0x0000 {
            zero_entries += 1;
        }
        if pair[1] >= 0x10 {
            hi_bright += 1;
        }
        if pair[0] >= 0x40 {
            lo_bright += 1;
        }
        distinct.insert(w);
        r_mask |= 1u32 << (w & 0x1F);
        g_mask |= 1u32 << ((w >> 5) & 0x1F);
        b_mask |= 1u32 << ((w >> 10) & 0x1F);
        if let Some(pw) = prev {
            if w > pw && w - pw <= 4 {
                mono_inc += 1;
            }
        }
        prev = Some(w);
    }

    // Reject sparse zero-heavy buffers and small-byte integer tables (where bytes stay < 0x40)
    if zero_entries * 100 >= entries.len() * 35
        || hi_bright * 100 < entries.len() * 35
        || lo_bright * 100 < entries.len() * 30
    {
        return false;
    }
    let min_distinct = if slice.len() == 32 { 8 } else { 14 };
    // Reject 4bpp tiles masquerading as 32B palettes (e.g. all nibbles <= 5 like 0x14, 0x42, 0x24)
    let high_nibble_ge6 = slice
        .iter()
        .any(|&b| (b & 0x0F) >= 6 || (b >> 4) >= 6);
    if !high_nibble_ge6
        || distinct.len() < min_distinct
        || r_mask.count_ones() < 5
        || g_mask.count_ones() < 5
        || b_mask.count_ones() < 5
    {
        return false;
    }
    if mono_inc * 100 >= entries.len() * 65 {
        return false;
    }
    // Reject periodic unrolled-code / table patterns inside palette candidates
    for &period in &[4usize, 6, 8, 10, 12, 16] {
        if slice.len() >= period * 3 {
            let matches = slice
                .windows(period + 1)
                .filter(|w| w[0] == w[period])
                .count();
            if matches * 100 >= (slice.len() - period) * 65 {
                return false;
            }
        }
    }
    true
}

/// Strict 1bpp bitmap font validator (`>= 256 B`, multiple of 8 B, passes `validate_font_1bpp_slice`).
fn validate_font_1bpp_candidate(slice: &[u8], effective_rom_len: usize) -> bool {
    if slice.len() < MIN_FONT_1BPP_BYTES || !slice.len().is_multiple_of(8) {
        return false;
    }
    if is_padding_or_fill(slice, false)
        || region_has_strict_code_signature(slice)
        || is_text_like(slice)
        || has_rom_pointer_cluster(slice, effective_rom_len)
    {
        return false;
    }
    if validate_font_1bpp_slice(slice).is_err() {
        return false;
    }
    // Reject 32-bit small-integer tables where bytes 2 and 3 of every u32 are >= 80% 0x00
    let words = slice.as_chunks::<4>().0;
    if words.len() >= 16 {
        let hi_zero = words.iter().filter(|&&w| w[2] == 0 && w[3] == 0).count();
        if hi_zero * 100 >= words.len() * 80 {
            return false;
        }
    }
    // Require a consistent blank baseline/top row across 8-byte glyphs (>= 60% zero on one row mod 8)
    let num_glyphs = slice.len() / 8;
    let mut max_blank_row = 0usize;
    for r in 0..8 {
        let zeros = (0..num_glyphs).filter(|&g| slice[g * 8 + r] == 0).count();
        if zeros > max_blank_row {
            max_blank_row = zeros;
        }
    }
    max_blank_row * 100 >= num_glyphs * 60
}

/// Strict 15-bit RGB555 bitmap validator (`>= 256 B`, even, passes `validate_bitmap_rgb555_slice`).
fn validate_bitmap_rgb555_candidate(slice: &[u8], effective_rom_len: usize) -> bool {
    if slice.len() < 256 || !slice.len().is_multiple_of(2) {
        return false;
    }
    if is_padding_or_fill(slice, false)
        || region_has_strict_code_signature(slice)
        || is_text_like(slice)
        || has_rom_pointer_cluster(slice, effective_rom_len)
    {
        return false;
    }
    if validate_bitmap_rgb555_slice(slice).is_err() {
        return false;
    }
    let pixels = slice.as_chunks::<2>().0;
    let mut b_nonzero = 0usize;
    let mut smooth_pairs = 0usize;
    for i in 0..pixels.len() {
        let p = u16::from_le_bytes(pixels[i]);
        if ((p >> 10) & 0x1F) != 0 {
            b_nonzero += 1;
        }
        if i > 0 {
            let prev = u16::from_le_bytes(pixels[i - 1]);
            let dr = (p & 0x1F).abs_diff(prev & 0x1F);
            let dg = ((p >> 5) & 0x1F).abs_diff((prev >> 5) & 0x1F);
            let db = ((p >> 10) & 0x1F).abs_diff((prev >> 10) & 0x1F);
            if dr + dg + db <= 8 {
                smooth_pairs += 1;
            }
        }
    }
    b_nonzero * 100 >= pixels.len() * 20 && smooth_pairs * 100 >= pixels.len() * 58
}

// ---------------------------------------------------------------------------
// Public Gap Classification Entry Point
// ---------------------------------------------------------------------------

/// Probe a single unclaimed ROM gap `[gap_start, gap_end)` using its immediate
/// accepted neighbors (`prev_fmt`, `next_fmt`) and pointer-target status.
///
/// Returns `Some(SandwichedGfxExtent)` if a strictly verified graphics extent is found.
pub fn probe_sandwiched_gfx_gap(
    rom: &[u8],
    gap_start: usize,
    gap_end: usize,
    prev_fmt: Option<&str>,
    next_fmt: Option<&str>,
    ptr_targeted: bool,
) -> Option<SandwichedGfxExtent> {
    if gap_start < MIN_SANDWICHED_SCAN_OFFSET || gap_end > rom.len() || gap_end <= gap_start {
        return None;
    }
    let gap_len = gap_end - gap_start;
    if !(MIN_SANDWICHED_GAP_BYTES..=MAX_SAME_TYPE_BRIDGE_BYTES).contains(&gap_len) {
        return None;
    }

    let effective_rom_len = rom.len().min(MAX_ROM_SIZE);
    let prev_kind = prev_fmt.and_then(SandwichedGfxKind::from_format_id);
    let next_kind = next_fmt.and_then(SandwichedGfxKind::from_format_id);

    // -----------------------------------------------------------------------
    // Pillar 1: Same-Type Sandwiched Graphics Bridging (64 B ..= 32 KiB)
    // -----------------------------------------------------------------------
    if let (Some(pk), Some(nk)) = (prev_kind, next_kind) {
        if pk == nk && pk != SandwichedGfxKind::Palette {
            match pk {
                SandwichedGfxKind::Tiles4bpp => {
                    if let Some((s, e)) = align_gap_slice(rom, gap_start, gap_end, 32, 16) {
                        if validate_4bpp_candidate(
                            &rom[s..e],
                            effective_rom_len,
                            Strictness::SameTypeSandwiched,
                        ) {
                            return Some(SandwichedGfxExtent {
                                offset: s,
                                size: e - s,
                                kind: SandwichedGfxKind::Tiles4bpp,
                            });
                        }
                    }
                }
                SandwichedGfxKind::Tiles8bpp => {
                    if let Some((s, e)) = align_gap_slice(rom, gap_start, gap_end, 64, 16) {
                        if validate_8bpp_candidate(
                            &rom[s..e],
                            effective_rom_len,
                            Strictness::SameTypeSandwiched,
                        ) {
                            return Some(SandwichedGfxExtent {
                                offset: s,
                                size: e - s,
                                kind: SandwichedGfxKind::Tiles8bpp,
                            });
                        }
                    }
                }
                SandwichedGfxKind::Tilemap => {
                    if let Some((s, e)) = align_gap_slice(rom, gap_start, gap_end, 2, 2) {
                        if validate_tilemap_candidate(
                            &rom[s..e],
                            effective_rom_len,
                            Strictness::SameTypeSandwiched,
                        ) {
                            return Some(SandwichedGfxExtent {
                                offset: s,
                                size: e - s,
                                kind: SandwichedGfxKind::Tilemap,
                            });
                        }
                    }
                }
                SandwichedGfxKind::Font1bpp => {
                    if gap_len <= MAX_PALETTE_SANDWICH_BYTES {
                        if let Some((s, e)) = align_gap_slice(rom, gap_start, gap_end, 8, 8) {
                            if validate_font_1bpp_candidate(&rom[s..e], effective_rom_len) {
                                return Some(SandwichedGfxExtent {
                                    offset: s,
                                    size: e - s,
                                    kind: SandwichedGfxKind::Font1bpp,
                                });
                            }
                        }
                    }
                }
                SandwichedGfxKind::BitmapRgb555 => {
                    if gap_len <= MAX_PALETTE_SANDWICH_BYTES {
                        if let Some((s, e)) = align_gap_slice(rom, gap_start, gap_end, 2, 2) {
                            if validate_bitmap_rgb555_candidate(&rom[s..e], effective_rom_len) {
                                return Some(SandwichedGfxExtent {
                                    offset: s,
                                    size: e - s,
                                    kind: SandwichedGfxKind::BitmapRgb555,
                                });
                            }
                        }
                    }
                }
                SandwichedGfxKind::Palette => {}
            }
        }
    }

    // -----------------------------------------------------------------------
    // Pillar 2: Palette-Sandwiched & Palette-Adjacent Graphics Recovery
    // -----------------------------------------------------------------------
    let is_pal_sandwiched = matches!(
        (prev_kind, next_kind),
        (Some(SandwichedGfxKind::Palette), Some(_)) | (Some(_), Some(SandwichedGfxKind::Palette))
    );
    if is_pal_sandwiched && gap_len <= MAX_PALETTE_SANDWICH_BYTES {
        // 2a. BGR555 palette (32/64/128/256/512 B when sandwiched between palettes)
        let both_pal = prev_kind == Some(SandwichedGfxKind::Palette)
            && next_kind == Some(SandwichedGfxKind::Palette);
        if gap_len <= 544 {
            if let Some((s, e)) = align_gap_slice(rom, gap_start, gap_end, 32, 8) {
                if validate_palette_candidate(&rom[s..e], effective_rom_len, both_pal) {
                    return Some(SandwichedGfxExtent {
                        offset: s,
                        size: e - s,
                        kind: SandwichedGfxKind::Palette,
                    });
                }
            }
        }
        // 2b. 16-bit GBA tilemap (>= 64 B)
        if let Some((s, e)) = align_gap_slice(rom, gap_start, gap_end, 2, 2) {
            if validate_tilemap_candidate(
                &rom[s..e],
                effective_rom_len,
                Strictness::PaletteAnchored,
            ) {
                return Some(SandwichedGfxExtent {
                    offset: s,
                    size: e - s,
                    kind: SandwichedGfxKind::Tilemap,
                });
            }
        }
        // 2c. 4bpp tiles (>= 64 B)
        if let Some((s, e)) = align_gap_slice(rom, gap_start, gap_end, 32, 16) {
            if validate_4bpp_candidate(
                &rom[s..e],
                effective_rom_len,
                Strictness::PaletteAnchored,
            ) {
                return Some(SandwichedGfxExtent {
                    offset: s,
                    size: e - s,
                    kind: SandwichedGfxKind::Tiles4bpp,
                });
            }
        }
        // 2d. 8bpp tiles (>= 128 B)
        if let Some((s, e)) = align_gap_slice(rom, gap_start, gap_end, 64, 16) {
            if validate_8bpp_candidate(
                &rom[s..e],
                effective_rom_len,
                Strictness::PaletteAnchored,
            ) {
                return Some(SandwichedGfxExtent {
                    offset: s,
                    size: e - s,
                    kind: SandwichedGfxKind::Tiles8bpp,
                });
            }
        }
        // 2e. 1bpp font (>= 256 B)
        if let Some((s, e)) = align_gap_slice(rom, gap_start, gap_end, 8, 8) {
            if validate_font_1bpp_candidate(&rom[s..e], effective_rom_len) {
                return Some(SandwichedGfxExtent {
                    offset: s,
                    size: e - s,
                    kind: SandwichedGfxKind::Font1bpp,
                });
            }
        }
        // 2f. RGB555 bitmap (>= 256 B)
        if let Some((s, e)) = align_gap_slice(rom, gap_start, gap_end, 2, 2) {
            if validate_bitmap_rgb555_candidate(&rom[s..e], effective_rom_len) {
                return Some(SandwichedGfxExtent {
                    offset: s,
                    size: e - s,
                    kind: SandwichedGfxKind::BitmapRgb555,
                });
            }
        }
    }

    // -----------------------------------------------------------------------
    // Pillar 3: Small (32..255 B) & Single-Neighbor / Pointer-Anchored Graphics
    // -----------------------------------------------------------------------
    let has_gfx_neighbor = prev_kind.is_some() || next_kind.is_some();
    if !has_gfx_neighbor && !ptr_targeted {
        return None;
    }

    // 3a. Small (64..255 B) sparse 4bpp tiles & u16 tilemaps (b4 90+ MiB pool)
    if (64..=255).contains(&gap_len) {
        if let Some((s, e)) = align_gap_slice(rom, gap_start, gap_end, 2, 2) {
            if validate_tilemap_candidate(
                &rom[s..e],
                effective_rom_len,
                Strictness::SingleAnchored,
            ) {
                return Some(SandwichedGfxExtent {
                    offset: s,
                    size: e - s,
                    kind: SandwichedGfxKind::Tilemap,
                });
            }
        }
        if let Some((s, e)) = align_gap_slice(rom, gap_start, gap_end, 32, 8) {
            if validate_4bpp_candidate(
                &rom[s..e],
                effective_rom_len,
                Strictness::SingleAnchored,
            ) {
                return Some(SandwichedGfxExtent {
                    offset: s,
                    size: e - s,
                    kind: SandwichedGfxKind::Tiles4bpp,
                });
            }
        }
    }

    // 3b. Neighbor-anchored exact BGR555 palette (32 B or 512 B only, anchored by a graphics neighbor)
    if has_gfx_neighbor && (gap_len <= 40 || (512..=528).contains(&gap_len)) {
        if let Some((s, e)) = align_gap_slice(rom, gap_start, gap_end, 32, 4) {
            if validate_palette_candidate(&rom[s..e], effective_rom_len, false) {
                return Some(SandwichedGfxExtent {
                    offset: s,
                    size: e - s,
                    kind: SandwichedGfxKind::Palette,
                });
            }
        }
    }

    if gap_len < 256 {
        return None;
    }

    // 3c. Single-neighbor graphics extension (256 B ..= 8 KiB) when directly adjacent
    // to a verified tiles/tilemap asset of the matching type
    if has_gfx_neighbor && gap_len <= MAX_SINGLE_NEIGHBOR_BYTES {
        let adj_4bpp = prev_kind == Some(SandwichedGfxKind::Tiles4bpp)
            || next_kind == Some(SandwichedGfxKind::Tiles4bpp);
        let adj_8bpp = prev_kind == Some(SandwichedGfxKind::Tiles8bpp)
            || next_kind == Some(SandwichedGfxKind::Tiles8bpp);
        let adj_tm = prev_kind == Some(SandwichedGfxKind::Tilemap)
            || next_kind == Some(SandwichedGfxKind::Tilemap);

        if adj_tm {
            if let Some((s, e)) = align_gap_slice(rom, gap_start, gap_end, 2, 2) {
                if validate_tilemap_candidate(
                    &rom[s..e],
                    effective_rom_len,
                    Strictness::SingleAnchored,
                ) {
                    return Some(SandwichedGfxExtent {
                        offset: s,
                        size: e - s,
                        kind: SandwichedGfxKind::Tilemap,
                    });
                }
            }
        }
        if adj_4bpp {
            if let Some((s, e)) = align_gap_slice(rom, gap_start, gap_end, 32, 16) {
                if validate_4bpp_candidate(
                    &rom[s..e],
                    effective_rom_len,
                    Strictness::SingleAnchored,
                ) {
                    return Some(SandwichedGfxExtent {
                        offset: s,
                        size: e - s,
                        kind: SandwichedGfxKind::Tiles4bpp,
                    });
                }
            }
        }
        if adj_8bpp {
            if let Some((s, e)) = align_gap_slice(rom, gap_start, gap_end, 64, 16) {
                if validate_8bpp_candidate(
                    &rom[s..e],
                    effective_rom_len,
                    Strictness::SingleAnchored,
                ) {
                    return Some(SandwichedGfxExtent {
                        offset: s,
                        size: e - s,
                        kind: SandwichedGfxKind::Tiles8bpp,
                    });
                }
            }
        }
    }

    None
}

/// Scan an unclaimed ROM gap `[gap_start, gap_end)` for one or more verified graphics extents.
///
/// First attempts whole-gap recovery via [`probe_sandwiched_gfx_gap`]. If the gap is
/// `>= 512 B` and has a graphics neighbor context but fails whole-gap validation (e.g., due
/// to an interior header, palette, or padding break), scans in 256-byte aligned blocks to
/// recover maximal verified sub-runs without claiming any non-graphics separator bytes.
pub fn scan_sandwiched_gfx_gap(
    rom: &[u8],
    gap_start: usize,
    gap_end: usize,
    prev_fmt: Option<&str>,
    next_fmt: Option<&str>,
    ptr_targeted: bool,
) -> Vec<SandwichedGfxExtent> {
    if let Some(ext) =
        probe_sandwiched_gfx_gap(rom, gap_start, gap_end, prev_fmt, next_fmt, ptr_targeted)
    {
        return vec![ext];
    }

    if gap_start < MIN_SANDWICHED_SCAN_OFFSET || gap_end > rom.len() || gap_end <= gap_start {
        return Vec::new();
    }
    let gap_len = gap_end - gap_start;
    if !(512..=MAX_SAME_TYPE_BRIDGE_BYTES).contains(&gap_len) {
        return Vec::new();
    }

    let prev_kind = prev_fmt.and_then(SandwichedGfxKind::from_format_id);
    let next_kind = next_fmt.and_then(SandwichedGfxKind::from_format_id);
    if prev_kind.is_none() && next_kind.is_none() {
        return Vec::new();
    }

    let effective_rom_len = rom.len().min(MAX_ROM_SIZE);
    let is_same = prev_kind.is_some()
        && prev_kind == next_kind
        && prev_kind != Some(SandwichedGfxKind::Palette);
    let is_pal_sandwich = matches!(
        (prev_kind, next_kind),
        (Some(SandwichedGfxKind::Palette), Some(_)) | (Some(_), Some(SandwichedGfxKind::Palette))
    );

    // Determine which candidate (kind, stride, strictness) probes to run on sub-blocks
    let mut probes: Vec<(SandwichedGfxKind, usize, Strictness)> = Vec::new();
    if is_same {
        match prev_kind.unwrap() {
            SandwichedGfxKind::Tiles4bpp => {
                probes.push((SandwichedGfxKind::Tiles4bpp, 32, Strictness::SameTypeSandwiched));
            }
            SandwichedGfxKind::Tiles8bpp => {
                probes.push((SandwichedGfxKind::Tiles8bpp, 64, Strictness::SameTypeSandwiched));
            }
            SandwichedGfxKind::Tilemap => {
                probes.push((SandwichedGfxKind::Tilemap, 4, Strictness::SameTypeSandwiched));
            }
            _ => {}
        }
    } else if is_pal_sandwich && gap_len <= MAX_PALETTE_SANDWICH_BYTES {
        probes.push((SandwichedGfxKind::Tilemap, 4, Strictness::SingleAnchored));
        probes.push((SandwichedGfxKind::Tiles4bpp, 32, Strictness::SingleAnchored));
        probes.push((SandwichedGfxKind::Tiles8bpp, 64, Strictness::SingleAnchored));
    } else if gap_len <= MAX_SINGLE_NEIGHBOR_BYTES {
        if prev_kind == Some(SandwichedGfxKind::Tilemap)
            || next_kind == Some(SandwichedGfxKind::Tilemap)
        {
            probes.push((SandwichedGfxKind::Tilemap, 4, Strictness::SingleAnchored));
        }
        if prev_kind == Some(SandwichedGfxKind::Tiles4bpp)
            || next_kind == Some(SandwichedGfxKind::Tiles4bpp)
        {
            probes.push((SandwichedGfxKind::Tiles4bpp, 32, Strictness::SingleAnchored));
        }
        if prev_kind == Some(SandwichedGfxKind::Tiles8bpp)
            || next_kind == Some(SandwichedGfxKind::Tiles8bpp)
        {
            probes.push((SandwichedGfxKind::Tiles8bpp, 64, Strictness::SingleAnchored));
        }
    }

    if probes.is_empty() {
        return Vec::new();
    }

    let mut out: Vec<SandwichedGfxExtent> = Vec::new();
    let mut claimed: Vec<(usize, usize)> = Vec::new();
    const BLK: usize = 256;

    for (kind, stride, mode) in probes {
        let mut pos = (gap_start + 3) & !3;
        while pos + BLK <= gap_end {
            // Skip already-claimed sub-ranges
            if let Some(&(_, ce)) = claimed.iter().find(|&&(cs, ce)| pos < ce && pos + BLK > cs) {
                pos = (ce + 3) & !3;
                continue;
            }
            let ok = match kind {
                SandwichedGfxKind::Tiles4bpp => {
                    validate_4bpp_candidate(&rom[pos..pos + BLK], effective_rom_len, mode)
                }
                SandwichedGfxKind::Tiles8bpp => {
                    validate_8bpp_candidate(&rom[pos..pos + BLK], effective_rom_len, mode)
                }
                SandwichedGfxKind::Tilemap => {
                    validate_tilemap_candidate(&rom[pos..pos + BLK], effective_rom_len, mode)
                }
                _ => false,
            };
            if ok {
                let run_start = pos;
                let mut run_end = pos + BLK;
                while run_end + BLK <= gap_end {
                    if claimed
                        .iter()
                        .any(|&(cs, ce)| run_end < ce && run_end + BLK > cs)
                    {
                        break;
                    }
                    let next_ok = match kind {
                        SandwichedGfxKind::Tiles4bpp => validate_4bpp_candidate(
                            &rom[run_end..run_end + BLK],
                            effective_rom_len,
                            mode,
                        ),
                        SandwichedGfxKind::Tiles8bpp => validate_8bpp_candidate(
                            &rom[run_end..run_end + BLK],
                            effective_rom_len,
                            mode,
                        ),
                        SandwichedGfxKind::Tilemap => validate_tilemap_candidate(
                            &rom[run_end..run_end + BLK],
                            effective_rom_len,
                            mode,
                        ),
                        _ => false,
                    };
                    if next_ok {
                        run_end += BLK;
                    } else {
                        break;
                    }
                }
                // Extend trailing remainder if stride-aligned and valid
                let rem = (gap_end - run_end) / stride * stride;
                if (64..BLK).contains(&rem)
                    && !claimed
                        .iter()
                        .any(|&(cs, ce)| run_end < ce && run_end + rem > cs)
                {
                    let tail_ok = match kind {
                        SandwichedGfxKind::Tiles4bpp => validate_4bpp_candidate(
                            &rom[run_end..run_end + rem],
                            effective_rom_len,
                            mode,
                        ),
                        SandwichedGfxKind::Tiles8bpp => validate_8bpp_candidate(
                            &rom[run_end..run_end + rem],
                            effective_rom_len,
                            mode,
                        ),
                        SandwichedGfxKind::Tilemap => validate_tilemap_candidate(
                            &rom[run_end..run_end + rem],
                            effective_rom_len,
                            mode,
                        ),
                        _ => false,
                    };
                    if tail_ok {
                        run_end += rem;
                    }
                }
                let final_ok = match kind {
                    SandwichedGfxKind::Tiles4bpp => {
                        validate_4bpp_candidate(&rom[run_start..run_end], effective_rom_len, mode)
                    }
                    SandwichedGfxKind::Tiles8bpp => {
                        validate_8bpp_candidate(&rom[run_start..run_end], effective_rom_len, mode)
                    }
                    SandwichedGfxKind::Tilemap => {
                        validate_tilemap_candidate(&rom[run_start..run_end], effective_rom_len, mode)
                    }
                    _ => false,
                };
                if final_ok {
                    claimed.push((run_start, run_end));
                    out.push(SandwichedGfxExtent {
                        offset: run_start,
                        size: run_end - run_start,
                        kind,
                    });
                    pos = run_end;
                    continue;
                }
            }
            pos += 128;
        }
    }

    out.sort_by_key(|e| e.offset);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_rom_with_gap(gap_offset: usize, payload: &[u8]) -> Vec<u8> {
        let mut rom = vec![0u8; gap_offset + payload.len() + 256];
        rom[gap_offset..gap_offset + payload.len()].copy_from_slice(payload);
        rom
    }

    fn make_synthetic_4bpp_tiles(num_tiles: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(num_tiles * 32);
        for t in 0..num_tiles {
            let c1 = ((t % 6) + 1) as u8;
            let c2 = ((t % 6) + 2) as u8;
            for r in 0..8 {
                let b0 = if r == 0 || r == 7 { 0x00 } else { (c1 << 4) | c1 };
                let b1 = if r == 0 || r == 7 { 0x00 } else { (c2 << 4) | c1 };
                out.extend_from_slice(&[b0, b1, b1, b0]);
            }
        }
        out
    }

    fn make_synthetic_tilemap(entries: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(entries * 2);
        for i in 0..entries {
            let pal = ((i / 32) % 2) as u16;
            let tile = (10 + (i % 24)) as u16;
            let w = (pal << 12) | tile;
            out.extend_from_slice(&w.to_le_bytes());
        }
        out
    }

    fn make_synthetic_palette(colors: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(colors * 2);
        for i in 0..colors {
            let r = ((i * 3) % 31) as u16;
            let g = ((i * 5 + 2) % 31) as u16;
            let b = ((i * 7 + 4) % 31) as u16;
            let w = (b << 10) | (g << 5) | r;
            out.extend_from_slice(&w.to_le_bytes());
        }
        out
    }

    #[test]
    fn bridges_same_type_sandwiched_4bpp_gap() {
        let tiles = make_synthetic_4bpp_tiles(4); // 128 B
        let rom = make_rom_with_gap(0x2000, &tiles);
        let ext = probe_sandwiched_gfx_gap(
            &rom,
            0x2000,
            0x2000 + tiles.len(),
            Some("gfx.gba-tiles-4bpp"),
            Some("gfx.gba-tiles-4bpp"),
            false,
        )
        .expect("should bridge sandwiched 4bpp tiles");
        assert_eq!(ext.kind, SandwichedGfxKind::Tiles4bpp);
        assert_eq!(ext.offset, 0x2000);
        assert_eq!(ext.size, 128);
    }

    #[test]
    fn bridges_palette_sandwiched_tilemap_and_palette() {
        let tm = make_synthetic_tilemap(64); // 128 B
        let rom = make_rom_with_gap(0x2000, &tm);
        let ext = probe_sandwiched_gfx_gap(
            &rom,
            0x2000,
            0x2000 + tm.len(),
            Some("gfx.gba-palette"),
            Some("gfx.gba-palette"),
            false,
        )
        .expect("should recover palette-sandwiched tilemap");
        assert_eq!(ext.kind, SandwichedGfxKind::Tilemap);
        assert_eq!(ext.size, 128);

        let pal = make_synthetic_palette(16); // 32 B
        let rom2 = make_rom_with_gap(0x2000, &pal);
        let ext2 = probe_sandwiched_gfx_gap(
            &rom2,
            0x2000,
            0x2000 + pal.len(),
            Some("gfx.gba-palette"),
            Some("gfx.gba-palette"),
            false,
        )
        .expect("should recover palette-sandwiched BGR555 palette");
        assert_eq!(ext2.kind, SandwichedGfxKind::Palette);
        assert_eq!(ext2.size, 32);
    }

    #[test]
    fn rejects_thumb_and_arm_code_even_when_sandwiched() {
        // Thumb function: PUSH {r4-r7, lr}; LDR r0, [pc, #8]; MOV r1, r0; POP {r4-r7, pc}
        let mut thumb = vec![0xF0, 0xB5, 0x02, 0x48, 0x01, 0x1C, 0xF0, 0xBD];
        while thumb.len() < 128 {
            thumb.extend_from_slice(&[0x00, 0x20, 0x01, 0x1C, 0x70, 0x47, 0x00, 0x00]);
        }
        let rom = make_rom_with_gap(0x2000, &thumb);
        assert!(
            probe_sandwiched_gfx_gap(
                &rom,
                0x2000,
                0x2000 + thumb.len(),
                Some("gfx.gba-tiles-4bpp"),
                Some("gfx.gba-tiles-4bpp"),
                true,
            )
            .is_none(),
            "Thumb code must NEVER be claimed as sandwiched graphics"
        );

        // ARM32 function: STMFD sp!, {r4, lr}; MOV r0, #1; LDMFD sp!, {r4, pc}
        let mut arm = Vec::new();
        arm.extend_from_slice(&0xE92D_4010u32.to_le_bytes());
        arm.extend_from_slice(&0xE3A0_0001u32.to_le_bytes());
        arm.extend_from_slice(&0xE8BD_8010u32.to_le_bytes());
        while arm.len() < 128 {
            arm.extend_from_slice(&0xE1A0_0000u32.to_le_bytes());
        }
        let rom_arm = make_rom_with_gap(0x2000, &arm);
        assert!(
            probe_sandwiched_gfx_gap(
                &rom_arm,
                0x2000,
                0x2000 + arm.len(),
                Some("gfx.gba-tiles-8bpp"),
                Some("gfx.gba-tiles-8bpp"),
                true,
            )
            .is_none(),
            "ARM32 code must NEVER be claimed as sandwiched graphics"
        );
    }

    #[test]
    fn rejects_ascii_text_and_padding() {
        let text = b"Hello world! This is a normal ASCII dialogue string in a GBA ROM!\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0";
        let rom = make_rom_with_gap(0x2000, text);
        assert!(
            probe_sandwiched_gfx_gap(
                &rom,
                0x2000,
                0x2000 + text.len(),
                Some("gfx.gba-tiles-4bpp"),
                Some("gfx.gba-tiles-4bpp"),
                false,
            )
            .is_none()
        );

        let pad = vec![0xFFu8; 128];
        let rom_pad = make_rom_with_gap(0x2000, &pad);
        assert!(
            probe_sandwiched_gfx_gap(
                &rom_pad,
                0x2000,
                0x2000 + pad.len(),
                Some("gfx.gba-tiles-4bpp"),
                Some("gfx.gba-tiles-4bpp"),
                false,
            )
            .is_none()
        );
    }

    #[test]
    fn recovers_small_pointer_anchored_sparse_4bpp_tiles() {
        let tiles = make_synthetic_4bpp_tiles(3); // 96 B (in 64..255 B pool)
        let rom = make_rom_with_gap(0x2000, &tiles);
        let ext = probe_sandwiched_gfx_gap(
            &rom,
            0x2000,
            0x2000 + tiles.len(),
            None,
            None,
            true,
        )
        .expect("should recover small pointer-anchored 4bpp tiles");
        assert_eq!(ext.kind, SandwichedGfxKind::Tiles4bpp);
        assert_eq!(ext.size, 96);
    }

    #[test]
    fn rejects_eeprom_tag_sjis_ramp_and_struct_table() {
        // 1. EEPROM_V122 save tag (32 B)
        let eeprom = b"EEPROM_V122\0\x00\x02\x00\x00\x40\x00\x00\x03\x06\x00\x00\x00\x00\x20\x00\x00\x00\x04\x00\x03";
        let rom_ee = make_rom_with_gap(0x2000, eeprom);
        assert!(probe_sandwiched_gfx_gap(
            &rom_ee,
            0x2000,
            0x2000 + eeprom.len(),
            Some("gfx.gba-palette"),
            Some("gfx.gba-palette"),
            true,
        )
        .is_none());

        // 2. Monotonic byte ramp (96 B)
        let ramp: Vec<u8> = (0x20u8..0x80u8).collect();
        let rom_ramp = make_rom_with_gap(0x2000, &ramp);
        assert!(probe_sandwiched_gfx_gap(
            &rom_ramp,
            0x2000,
            0x2000 + ramp.len(),
            Some("gfx.gba-tiles-4bpp"),
            Some("gfx.gba-tiles-4bpp"),
            true,
        )
        .is_none());

        // 3. Stride-4 struct table with 0xFFF8 constant column (96 B)
        let mut st = Vec::new();
        for i in 0u16..24 {
            st.extend_from_slice(&0xFFF8u16.to_le_bytes());
            st.extend_from_slice(&(0x0011u16 + i * 4).to_le_bytes());
        }
        let rom_st = make_rom_with_gap(0x2000, &st);
        assert!(probe_sandwiched_gfx_gap(
            &rom_st,
            0x2000,
            0x2000 + st.len(),
            Some("gfx.gba-tiles-4bpp"),
            Some("gfx.gba-tiles-4bpp"),
            true,
        )
        .is_none());
    }
}
