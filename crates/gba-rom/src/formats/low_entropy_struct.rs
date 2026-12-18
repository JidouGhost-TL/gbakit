//! Low-entropy structured data scanners for unclaimed GBA ROM gaps (Goal-95 Wave I2).
//!
//! Targets empirically verified `b4` (`0.5 <= H < 3.5`), `b5` (`0.0 <= H < 0.5`),
//! and low-entropy (`H < 4.5`) structured assets missed by `contiguous_typed_banks`
//! (D3) and `contiguous_gfx_banks` (G2):
//!
//! 1. **Pointer-bearing & low-entropy fixed-stride struct / LUT tables (`rom.data-table`)**:
//!    - Strides `[4, 8, 12, 16, 20, 24, 28, 32, 36, 40, 48, 64]` containing
//!      `0x08xxxxxx` ROM pointers or `0x02xxxxxx`/`0x03xxxxxx` WRAM pointers,
//!      low-entropy multi-column record tables (using relative + coprime entropy
//!      drop so `H < 2.5` tables are recovered), and smooth monotone/bounded
//!      16-bit/32-bit LUTs.
//! 2. **Sparse / low-entropy 16-bit GBA screenblock tilemaps (`gfx.gba-tilemap`)**:
//!    - Screenblocks with heavy `0x0000` empty-tile density (up to ~96%) or few
//!      distinct tile IDs per 512 B block, validated via non-zero palette-bank
//!      concentration, sparse flip bits, and 1D/2D row-stride spatial coherence.
//! 3. **Low-color / sparse 8bpp tile sheets & Mode-4 bitmaps (`gfx.gba-tiles-8bpp`)**:
//!    - 4-byte-aligned scan (emitting exact 64-byte multiples `>= 2 KiB`) for
//!      low-color-count (`>= 4` distinct indices) / sparse 8bpp graphics (`H < 4.5`).
//! 4. **Low-color / sparse 4bpp tile sheets (`gfx.gba-tiles-4bpp`)**:
//!    - 4-byte-aligned scan (emitting exact 32-byte multiples `>= 1 KiB`) for
//!      sparse UI fonts, HUD icons, and thin-stroke sprites (`H < 4.5`) validated
//!      by 4-byte row-stride dominance over stride 3/5/8 and bounded per-tile
//!      nibble cardinality.
//! 5. **Standalone 1bpp bitmap fonts (`gfx.gba-font-1bpp`)**:
//!    - 8×8, 8×12, and 8×16 1bpp bitmap fonts (`>= 512 B`, multiple of 8 bytes)
//!      validated by consistent blank baseline rows, 2D bit connectivity, and
//!      valid foreground bit density (`0.08..=0.58`).

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, HashSet};

use formatkit_layout::RuntimeFixedRecords;
use serde::{Deserialize, Serialize};

use crate::formats::contiguous_typed_banks::{region_has_code_signature, window_has_code_signature};
use crate::{HEADER_SIZE, MAX_ROM_SIZE, ROM_BUS_BASE};

/// Minimum ROM offset scanned by gap-only low-entropy scanners (skips GBA boot/CRT0 `0x00C0..0x1000`).
const MIN_LE_SCAN_OFFSET: usize = 0x1000;

/// Minimum byte size for pointer-bearing low-entropy data tables (256 B).
pub const MIN_LE_PTR_TABLE_BYTES: usize = 256;
/// Minimum byte size for non-pointer low-entropy fixed-stride data tables (512 B).
pub const MIN_LE_STRUCT_TABLE_BYTES: usize = 512;
/// Minimum byte size for sparse / low-entropy 16-bit GBA tilemaps (256 B).
pub const MIN_LE_TILEMAP_BYTES: usize = 256;
/// Minimum byte size for low-color / sparse 8bpp tile banks (512 B = 8 tiles).
pub const MIN_LE_TILES_8BPP_BYTES: usize = 512;
/// Minimum byte size for low-color / sparse 4bpp tile banks (512 B = 16 tiles).
pub const MIN_LE_TILES_4BPP_BYTES: usize = 512;
/// Minimum byte size for standalone 1bpp bitmap fonts (512 B = 64 8×8 glyphs).
pub const MIN_LE_FONT_1BPP_BYTES: usize = 512;
/// Minimum byte size for adjacency-validated uniform 16-bit GBA screenblock tilemaps (256 B).
pub const MIN_UNIFORM_TILEMAP_BYTES: usize = 256;
/// Minimum byte size for adjacency-validated solid-color non-zero 4bpp/8bpp tile blocks (256 B).
pub const MIN_SOLID_TILE_BYTES: usize = 256;
/// Minimum byte size for 2D level metatile / collision grids (512 B).
pub const MIN_METATILE_GRID_2D_BYTES: usize = 512;

/// Candidate 2-byte and 4-byte-aligned strides for low-entropy record / pointer tables.
const LE_TABLE_STRIDES: &[usize] = &[
    4, 6, 8, 10, 12, 14, 16, 18, 20, 24, 28, 32, 36, 40, 44, 48, 56, 64,
];

/// Maximum interior contiguous pure `0x00` or `0xFF` run allowed inside a single bank.
const MAX_INTERIOR_PAD_RUN: usize = 3072;

/// GBA EWRAM bus range `[0x0200_0000, 0x0204_0000)`.
const EWRAM_BUS_START: u32 = 0x0200_0000;
const EWRAM_BUS_END: u32 = 0x0204_0000;
/// GBA IWRAM bus range `[0x0300_0000, 0x0300_8000)`.
const IWRAM_BUS_START: u32 = 0x0300_0000;
const IWRAM_BUS_END: u32 = 0x0300_8000;

/// Kind of low-entropy structured data table detected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LowEntropyTableKind {
    /// Fixed-stride table with at least one ROM (`0x08xxxxxx`) or WRAM (`0x02xxxxxx`/`0x03xxxxxx`) pointer column.
    PointerStruct,
    /// Low-entropy multi-column fixed-stride record table (relative + coprime entropy drop).
    LowEntropyRecords,
    /// Smooth 16-bit or 32-bit lookup / index / heightmap table.
    SmoothLut,
}

/// A discovered low-entropy fixed-stride struct or LUT table (`rom.data-table`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LowEntropyDataTable {
    /// ROM file offset (4-byte aligned).
    pub offset: usize,
    /// Exact byte length (multiple of 4, `>= 512`).
    pub size: usize,
    /// Detected record stride in bytes.
    pub stride: usize,
    /// Number of records (`size / stride`).
    pub row_count: usize,
    /// Sub-kind of table detected.
    pub kind: LowEntropyTableKind,
}

/// A discovered sparse / low-entropy 16-bit GBA screenblock tilemap (`gfx.gba-tilemap`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LowEntropyTilemap {
    /// ROM file offset (4-byte aligned).
    pub offset: usize,
    /// Exact byte length (`>= 1024`, multiple of 2).
    pub size: usize,
    /// Number of 16-bit screenblock entries (`size / 2`).
    pub entry_count: usize,
}

/// A discovered low-color / sparse 8bpp tile sheet or Mode-4 bitmap (`gfx.gba-tiles-8bpp`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LowEntropyTiles8bpp {
    /// ROM file offset (4-byte aligned).
    pub offset: usize,
    /// Exact byte length (`>= 2048`, multiple of 64).
    pub size: usize,
    /// Number of 64-byte tile units (`size / 64`).
    pub tile_count: usize,
}

/// A discovered low-color / sparse 4bpp tile sheet (`gfx.gba-tiles-4bpp`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LowEntropyTiles4bpp {
    /// ROM file offset (4-byte aligned).
    pub offset: usize,
    /// Exact byte length (`>= 1024`, multiple of 32).
    pub size: usize,
    /// Number of 32-byte tiles (`size / 32`).
    pub tile_count: usize,
}

/// A discovered standalone 1bpp bitmap font (`gfx.gba-font-1bpp`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LowEntropyFont1bpp {
    /// ROM file offset (4-byte aligned).
    pub offset: usize,
    /// Exact byte length (`>= 512`, multiple of 8).
    pub size: usize,
    /// Bytes per glyph (`8`, `12`, or `16`).
    pub glyph_bytes: usize,
    /// Number of glyphs (`size / glyph_bytes`).
    pub glyph_count: usize,
}

// ---------------------------------------------------------------------------
// Shared Statistics, Code Rejection & Padding Guards
// ---------------------------------------------------------------------------

/// Compute Shannon entropy (bits/byte) of `bytes`.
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

/// Strict ARM32/Thumb16 code signature detector for a single block (`<= 512 B`).
///
/// Guarantees `0 B` overlap with `wave-b2-code-v2` functions by rejecting any
/// ARM prologue/epilogue/BX, high AL-condition word density, Thumb `PUSH {lr}` /
/// `POP {pc}`, `BX lr`, Thumb BL pairs, or Thumb PC-relative load + `BX` veneers.
pub(crate) fn le_block_has_code_signature(blk: &[u8]) -> bool {
    if window_has_code_signature(blk) {
        return true;
    }
    if blk.len() < 32 {
        return false;
    }

    // ARM32 checks (whole block + 128-byte sliding sub-windows to catch unrolled ARM32 blitters
    // sitting at the boundary of a 512B/1024B tile or table block)
    let words = blk.as_chunks::<4>().0;
    let is_arm_al_word = |wb: [u8; 4]| -> bool {
        let w = u32::from_le_bytes(wb);
        (w & 0xF000_0000) == 0xE000_0000
            && w != 0xEEEE_EEEE
            && w != 0xE000_0000
            && !(wb[0] >= 0xE0 && wb[1] >= 0xE0 && wb[2] >= 0xE0)
    };
    let mut al_cond = 0usize;
    let mut lane_e = [0usize; 4];
    let mut arm_bx_any = 0usize;
    for &wb in words {
        for lane in 0..4 {
            if (wb[lane] & 0xF0) == 0xE0 {
                lane_e[lane] += 1;
            }
        }
        let w = u32::from_le_bytes(wb);
        if is_arm_al_word(wb) {
            al_cond += 1;
        }
        // STMFD sp!, {..., lr} | LDMFD sp!, {..., pc} | BX lr | MOV pc, lr
        if (w & 0xFFFF_4000) == 0xE92D_4000
            || (w & 0xFFFF_8000) == 0xE8BD_8000
            || w == 0xE12F_FF1E
            || w == 0xE1A0_F00E
        {
            return true;
        }
        // ARM BX r0..r15 (e.g. GCC __call_via_rN veneers)
        if (w & 0xFFFF_FFF0) == 0xE12F_FF10 {
            arm_bx_any += 1;
        }
    }
    let avg_other = (lane_e[0] + lane_e[1] + lane_e[2]) / 3;
    let al_asymmetric = lane_e[3] >= avg_other * 2 + 4 && lane_e[3] > lane_e[1] + 2;
    if arm_bx_any >= 2 || (words.len() >= 16 && al_cond * 100 >= words.len() * 32 && al_asymmetric) {
        return true;
    }
    if words.len() >= 32 && al_asymmetric {
        let mut sub_start = 0usize;
        while sub_start + 32 <= words.len() {
            let sub_al = words[sub_start..sub_start + 32]
                .iter()
                .filter(|&&wb| is_arm_al_word(wb))
                .count();
            if sub_al >= 20 {
                return true;
            }
            sub_start += 16;
        }
    }

    // Thumb16 checks (including unrolled Thumb-16 function bodies without PUSH/POP/BX/BL)
    let hws = blk.as_chunks::<2>().0;
    let mut push_any = 0usize;
    let mut bx_lr = 0usize;
    let mut bl_pairs = 0usize;
    let mut pc_ldr = 0usize;
    let mut ldr_r1_pc4 = 0usize;
    let mut mov_pc_reg = 0usize;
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
        if ((hw & 0xFF00) == 0xB500 || (hw & 0xFF00) == 0xBD00) && is_valid_rlist {
            return true;
        }
        if (hw & 0xFF00) == 0xB500 && lo != 0 {
            push_any += 1;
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
        if hw == 0x4901 {
            ldr_r1_pc4 += 1;
        }
        // Thumb MOV pc, r0..r7 (switch jump-table dispatch)
        if (hw & 0xFFC7) == 0x4687 {
            mov_pc_reg += 1;
        }
        if i + 1 < hws.len() {
            let next = u16::from_le_bytes(hws[i + 1]);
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
        + usize::from(ldr_str_imm >= 6)
        + usize::from(add_sub_reg >= 3)
        + usize::from(mov_cmp_imm >= 4)
        + usize::from(alu_op >= 3)
        + usize::from(hi_reg_op >= 4);
    let unrolled_thumb = hws.len() >= 64
        && same_hw * 100 < hws.len() * 10
        && (cond_br + uncond_br >= 2 || pc_ldr >= 3)
        && (mov_reg >= 3 || (hi_reg_op >= 4 && add_sub_reg >= 4 && shift_imm >= 6))
        && ldr_str_imm >= 6
        && thumb_families >= 4
        && core_thumb * 100 >= hws.len() * 55;

    if push_any >= 3
        || bx_lr >= 2
        || bl_pairs >= 3
        || (bx_lr >= 1 && pc_ldr >= 3)
        || mov_pc_reg >= 1
        || ldr_r1_pc4 >= 3
        || unrolled_thumb
    {
        return true;
    }

    // 64-byte sliding sub-window Thumb-16 check so localized Thumb switch-case stubs,
    // literal pools, BL calls, shift-extend pairs, or CMP+Bcc loops inside a 512..1024 B
    // table candidate are never diluted by leading jump-table / data entries.
    if blk.len() >= 64 {
        const SUB_WIN: usize = 64;
        const SUB_STEP: usize = 32;
        let mut pos = 0usize;
        while pos + SUB_WIN <= blk.len() {
            if le_subwindow64_has_thumb_code(&blk[pos..pos + SUB_WIN]) {
                return true;
            }
            pos += SUB_STEP;
        }
        if !blk.len().is_multiple_of(SUB_STEP)
            && le_subwindow64_has_thumb_code(&blk[blk.len() - SUB_WIN..])
        {
            return true;
        }
    }
    false
}

/// High-precision 64-byte sub-window Thumb-16 code detector for `low_entropy_struct`.
fn le_subwindow64_has_thumb_code(sub: &[u8]) -> bool {
    let hws = sub.as_chunks::<2>().0;
    if hws.len() < 32 {
        return false;
    }
    let mut pc_ldr = 0usize;
    let mut ldr_str_imm = 0usize;
    let mut cond_br = 0usize;
    let mut uncond_br = 0usize;
    let mut bl_pairs = 0usize;
    let mut shift_extend_pairs = 0usize;
    let mut cmp_bcc_pairs = 0usize;
    let mut core_thumb = 0usize;
    let mut same_hw = 0usize;
    let mut prev_hw: Option<u16> = None;

    for i in 0..hws.len() {
        let hw = u16::from_le_bytes(hws[i]);
        if prev_hw == Some(hw) {
            same_hw += 1;
        }
        prev_hw = Some(hw);

        if (hw & 0xF800) == 0x4800 {
            pc_ldr += 1;
            core_thumb += 1;
        } else if (hw & 0xE000) == 0x6000 || (hw & 0xF000) == 0x8000 {
            ldr_str_imm += 1;
            core_thumb += 1;
        } else if (hw & 0xF000) == 0xD000 && (hw & 0x0F00) < 0x0E00 {
            cond_br += 1;
            core_thumb += 1;
        } else if (hw & 0xF800) == 0xE000 && hw != 0xE000 && hw != 0xE7FF {
            uncond_br += 1;
            core_thumb += 1;
        } else if (hw & 0xF800) == 0x1800
            || (hw & 0xE000) == 0x2000
            || (hw & 0xF800) == 0x4000
            || (hw & 0xF000) == 0x5000
            || (hw & 0xF000) == 0x9000
            || ((hw & 0xE000) == 0x0000 && hw != 0x0000 && (hw & 0x07C0) != 0)
        {
            core_thumb += 1;
        }

        if i + 1 < hws.len() {
            let next = u16::from_le_bytes(hws[i + 1]);
            let hi_off = hw & 0x07FF;
            if (hw & 0xF800) == 0xF000
                && (hi_off <= 0x01FF || hi_off >= 0x0600)
                && (next & 0xF800) == 0xF800
                && next != 0xFFFF
                && !(hw == 0xF000 && next == 0xF800)
            {
                bl_pairs += 1;
            }
            if (hw & 0xFC00) == 0x0400 {
                let rd = hw & 0x7;
                let next_amt = (next >> 6) & 0x1F;
                if ((next & 0xF800) == 0x0800 || (next & 0xF800) == 0x1000)
                    && next_amt >= 8
                    && ((next >> 3) & 0x7) == rd
                {
                    shift_extend_pairs += 1;
                }
            }
            let is_cmp =
                (hw & 0xF800) == 0x2800 || (hw & 0xFFC0) == 0x4280 || (hw & 0xFF00) == 0x4500;
            if is_cmp && (next & 0xF000) == 0xD000 && (next & 0x0F00) < 0x0E00 {
                cmp_bcc_pairs += 1;
            }
        }
    }

    if same_hw * 100 >= hws.len() * 15 {
        return false;
    }
    (pc_ldr >= 4 && uncond_br >= 2 && ldr_str_imm >= 2)
        || (bl_pairs >= 2 && (pc_ldr + uncond_br + cond_br + ldr_str_imm + shift_extend_pairs >= 4))
        || (shift_extend_pairs >= 2
            && (pc_ldr >= 2 || uncond_br + cond_br >= 2)
            && core_thumb * 100 >= hws.len() * 55)
        || (cmp_bcc_pairs >= 2
            && (pc_ldr >= 2 || uncond_br >= 2 || ldr_str_imm >= 3)
            && core_thumb * 100 >= hws.len() * 55)
}

/// Sliding-window strict code check over an entire candidate region.
pub(crate) fn le_region_has_code_signature(slice: &[u8]) -> bool {
    if region_has_code_signature(slice) {
        return true;
    }
    const WIN: usize = 512;
    if slice.len() <= WIN {
        return le_block_has_code_signature(slice);
    }
    let mut pos = 0usize;
    while pos < slice.len() {
        let end = (pos + WIN).min(slice.len());
        if le_block_has_code_signature(&slice[pos..end]) {
            return true;
        }
        if end == slice.len() {
            break;
        }
        pos += WIN / 2;
    }
    false
}

/// Returns `true` if `blk` is mostly printable ASCII text (with odd-byte diversity
/// so 16-bit tilemaps with palette bank `0x20`..`0x70` are not rejected as text).
pub(crate) fn is_ascii_text_block(blk: &[u8]) -> bool {
    if blk.len() < 16 {
        return false;
    }
    let mut printable = 0usize;
    let mut alnum_space = 0usize;
    let mut alpha = 0usize;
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
    if max_odd * 100 >= odd_total * 65 || same_adj * 100 >= blk.len() * 35 {
        return false;
    }
    printable * 100 >= blk.len() * 82
        && alnum_space * 100 >= blk.len() * 55
        && alpha * 100 >= blk.len() * 35
}

/// Returns `true` if `blk` looks like UTF-16LE / wide-char ASCII text (e.g. `45 00 53 00 ...`),
/// preventing false hits in 16-bit tilemap and smooth-LUT scanners.
fn is_utf16le_ascii_text(blk: &[u8]) -> bool {
    let pairs = blk.as_chunks::<2>().0;
    if pairs.len() < 32 {
        return false;
    }
    let mut hi_zero = 0usize;
    let mut printable_lo = 0usize;
    let mut alpha_lo = 0usize;
    let mut letter_mask = 0u64;
    for &[lo, hi] in pairs {
        if hi == 0x00 {
            hi_zero += 1;
            if (0x20..=0x7E).contains(&lo) || matches!(lo, 0x00 | 0x09 | 0x0A | 0x0D) {
                printable_lo += 1;
            }
            if lo.is_ascii_alphabetic() {
                alpha_lo += 1;
                let idx = (lo.to_ascii_lowercase() - b'a') as u32;
                letter_mask |= 1u64 << idx;
            }
        }
    }
    hi_zero * 100 >= pairs.len() * 70
        && printable_lo * 100 >= hi_zero * 75
        && alpha_lo * 100 >= hi_zero * 42
        && letter_mask.count_ones() >= 8
}

/// Returns `true` if `blk` is pure constant, `>= 98%` a single byte, `>= 75%` `0xFF`,
/// or contains a contiguous `>= 128 B` run of `0xFF` (erased flash / noisy padding).
pub(crate) fn is_pure_padding_block(blk: &[u8]) -> bool {
    if blk.is_empty() {
        return true;
    }
    let mut counts = [0usize; 256];
    let mut max_c = 0usize;
    let mut ff_run = 0usize;
    for &b in blk {
        let c = &mut counts[b as usize];
        *c += 1;
        if *c > max_c {
            max_c = *c;
        }
        if b == 0xFF {
            ff_run += 1;
            if ff_run >= 128 {
                return true;
            }
        } else {
            ff_run = 0;
        }
    }
    max_c * 100 >= blk.len() * 98 || counts[0xFF] * 100 >= blk.len() * 75
}

/// Returns `true` if `blk` is a simple repeating 1, 2, or 4-byte fill pattern (`>= 95%` match
/// with low distinct byte cardinality `<= 8`, so vertically-flat 4bpp tilesets are never rejected).
pub(crate) fn is_repeating_fill_pattern(blk: &[u8]) -> bool {
    if blk.len() < 16 {
        return true;
    }
    let mut seen = [false; 256];
    let mut distinct = 0usize;
    for &b in blk {
        if !seen[b as usize] {
            seen[b as usize] = true;
            distinct += 1;
        }
    }
    if distinct > 8 {
        return false;
    }
    for period in [1usize, 2, 4] {
        let mut matches = 0usize;
        let total = blk.len() - period;
        for i in period..blk.len() {
            if blk[i] == blk[i - period] {
                matches += 1;
            }
        }
        if matches * 100 >= total * 95 {
            return true;
        }
    }
    false
}

/// Returns `true` if `slice` contains an interior contiguous pure `0x00` or `0xFF` run
/// of at least `max_run` bytes.
fn has_large_interior_pad_run(slice: &[u8], max_run: usize) -> bool {
    let mut run_zero = 0usize;
    let mut run_ff = 0usize;
    for &b in slice {
        if b == 0x00 {
            run_zero += 1;
            run_ff = 0;
            if run_zero >= max_run {
                return true;
            }
        } else if b == 0xFF {
            run_ff += 1;
            run_zero = 0;
            if run_ff >= max_run {
                return true;
            }
        } else {
            run_zero = 0;
            run_ff = 0;
        }
    }
    false
}

/// Returns `true` if `blk` contains a significant density of Wait State 0 (`0x08xxxxxx`/`0x09xxxxxx`) ROM pointers
/// at either 4-byte or 2-byte alignment.
pub(crate) fn has_rom_pointer_cluster(blk: &[u8], effective_rom_len: usize) -> bool {
    if blk.len() < 64 {
        return false;
    }
    let min_bus = ROM_BUS_BASE.saturating_add(HEADER_SIZE as u32);
    let max_bus = ROM_BUS_BASE.saturating_add(effective_rom_len as u32);
    for phase in [0usize, 2] {
        let sub = &blk[phase..];
        let words = sub.as_chunks::<4>().0;
        if words.len() < 16 {
            continue;
        }
        let ptrs = words
            .iter()
            .filter(|&&w| {
                let v = u32::from_le_bytes(w);
                v >= min_bus && v < max_bus
            })
            .count();
        if ptrs * 100 >= words.len() * 15 {
            return true;
        }
    }
    false
}

/// Returns `true` if `blk` looks like a smooth signed or unsigned 8-bit PCM audio waveform.
pub(crate) fn looks_like_pcm8_block(blk: &[u8]) -> bool {
    let n = blk.len();
    if n < 256 {
        return false;
    }
    for signed in [true, false] {
        let mut seen = [false; 256];
        let mut distinct = 0usize;
        let mut same_adj = 0usize;
        let mut same_nib = 0usize;
        let mut sum_x = 0.0f64;
        let mut sum_x2 = 0.0f64;
        let mut sum_abs_dx = 0.0f64;
        let mut sum_prev_curr = 0.0f64;
        let mut zcr = 0usize;
        let mut pos_c = 0usize;
        let mut neg_c = 0usize;

        let decode = |b: u8| -> i32 {
            if signed {
                i32::from(b as i8)
            } else {
                i32::from(b) - 128
            }
        };
        let mut prev_b = blk[0];
        let mut prev_x = decode(prev_b);
        for (i, &b) in blk.iter().enumerate() {
            if !seen[b as usize] {
                seen[b as usize] = true;
                distinct += 1;
            }
            if (b & 0x0F) == (b >> 4) {
                same_nib += 1;
            }
            let x = decode(b);
            let xf = f64::from(x);
            sum_x += xf;
            sum_x2 += xf * xf;
            if x > 4 {
                pos_c += 1;
            } else if x < -4 {
                neg_c += 1;
            }
            if i > 0 {
                if b == prev_b {
                    same_adj += 1;
                }
                sum_abs_dx += f64::from((x - prev_x).abs());
                sum_prev_curr += f64::from(prev_x) * xf;
                if (prev_x >= 0 && x < 0) || (prev_x < 0 && x >= 0) {
                    zcr += 1;
                }
            }
            prev_b = b;
            prev_x = x;
        }
        if distinct < 24 || same_adj * 100 > n * 48 || same_nib * 100 > n * 20 {
            continue;
        }
        if pos_c * 100 < n * 15 || neg_c * 100 < n * 15 {
            continue;
        }
        let nf = n as f64;
        let mean = sum_x / nf;
        if mean.abs() > 16.0 {
            continue;
        }
        let var = (sum_x2 / nf) - mean * mean;
        if var <= 144.0 {
            continue;
        }
        let std = var.sqrt();
        let pairs = (n - 1) as f64;
        let mean_dx = sum_abs_dx / pairs;
        let r1 = ((sum_prev_curr / pairs) - mean * mean) / var;
        let zcr_rate = zcr as f64 / pairs;
        if mean_dx <= 28.0 && mean_dx <= 0.78 * std && r1 >= 0.65 && (0.005..=0.32).contains(&zcr_rate)
        {
            return true;
        }
    }
    false
}

/// Trim leading/trailing `0xFF` blocks (`>= align`) and large `0x00` runs (`>= zero_thresh`),
/// preserving `align`-byte boundaries.
fn trim_padding_aligned(
    slice: &[u8],
    base_offset: usize,
    align: usize,
    zero_thresh: usize,
) -> (usize, usize) {
    let mut start = 0usize;
    let mut end = slice.len() - (slice.len() % align);
    let zt = zero_thresh.max(align);

    while start + align <= end && slice[start..start + align].iter().all(|&b| b == 0xFF) {
        start += align;
    }
    while start + zt <= end && slice[start..start + zt].iter().all(|&b| b == 0x00) {
        start += align;
    }
    while end >= start + align && slice[end - align..end].iter().all(|&b| b == 0xFF) {
        end -= align;
    }
    while end >= start + zt && slice[end - zt..end].iter().all(|&b| b == 0x00) {
        end -= align;
    }
    (base_offset + start, base_offset + end)
}

/// Compute per-column Shannon entropies for `records`.
fn column_entropies(records: &RuntimeFixedRecords<'_>) -> Vec<f64> {
    let stride = records.stride();
    let rows = records.len();
    if rows == 0 || stride == 0 {
        return Vec::new();
    }
    let nf = rows as f64;
    let mut out = Vec::with_capacity(stride);
    for col in 0..stride {
        let mut counts = [0u32; 256];
        for row in records.iter() {
            counts[row[col] as usize] += 1;
        }
        let mut h = 0.0f64;
        for &c in &counts {
            if c > 0 {
                let p = f64::from(c) / nf;
                h -= p * p.log2();
            }
        }
        out.push(h);
    }
    out
}

/// Mean per-column Shannon entropy at an arbitrary stride (used for coprime `stride ± 1` checks).
fn mean_col_entropy_at(bytes: &[u8], stride: usize) -> Option<f64> {
    if stride == 0 {
        return None;
    }
    let rows = bytes.len() / stride;
    if rows < 8 {
        return None;
    }
    let aligned = &bytes[..rows * stride];
    let records = RuntimeFixedRecords::new(aligned, stride).ok()?;
    let cols = column_entropies(&records);
    Some(cols.iter().sum::<f64>() / stride as f64)
}

#[inline]
fn is_valid_rom_or_wram_ptr(v: u32, min_rom_bus: u32, max_rom_bus: u32) -> bool {
    (min_rom_bus..max_rom_bus).contains(&v)
        || (EWRAM_BUS_START..EWRAM_BUS_END).contains(&v)
        || (IWRAM_BUS_START..IWRAM_BUS_END).contains(&v)
}

// ---------------------------------------------------------------------------
// Scanner 1: Pointer-Bearing & Low-Entropy Fixed-Stride Tables (`rom.data-table`)
// ---------------------------------------------------------------------------

/// Evaluate whether `window` is a pointer-bearing fixed-stride table at `stride`.
///
/// Checks both 4-byte-aligned and 2-byte-aligned pointer columns within `stride`,
/// and distinguishes real data pointer tables from compiler Thumb/ARM switch jump tables.
fn eval_pointer_struct_stride(
    window: &[u8],
    table_offset: usize,
    stride: usize,
    h_overall: f64,
    effective_rom_len: usize,
) -> Option<f64> {
    let rows = window.len() / stride;
    let min_rows = if stride <= 16 {
        12
    } else if stride <= 32 {
        8
    } else {
        6
    };
    if rows < min_rows || rows * stride < MIN_LE_PTR_TABLE_BYTES {
        return None;
    }
    let aligned = &window[..rows * stride];
    let records = RuntimeFixedRecords::new(aligned, stride).ok()?;

    let min_rom_bus = ROM_BUS_BASE.saturating_add(HEADER_SIZE as u32);
    let max_rom_bus = ROM_BUS_BASE.saturating_add(effective_rom_len as u32);
    let local_switch_lo = ROM_BUS_BASE.saturating_add(table_offset as u32);
    let local_switch_hi = local_switch_lo.saturating_add(0x4000);

    let mut ptr_cols = 0usize;
    let mut max_distinct_ptrs = 0usize;
    let mut ptr_col_mask = vec![false; stride];

    let mut col = 0usize;
    while col + 4 <= stride {
        let mut valid_ptrs = 0usize;
        let mut local_forward_ptrs = 0usize;
        let mut thumb_odd_ptrs = 0usize;
        let mut nulls = 0usize;
        let mut distinct: HashSet<u32> = HashSet::new();
        for row in records.iter() {
            let v = u32::from_le_bytes([row[col], row[col + 1], row[col + 2], row[col + 3]]);
            if is_valid_rom_or_wram_ptr(v, min_rom_bus, max_rom_bus) {
                valid_ptrs += 1;
                if v >= local_switch_lo && v < local_switch_hi {
                    local_forward_ptrs += 1;
                }
                if (v & 1) == 1 && (min_rom_bus..max_rom_bus).contains(&v) {
                    thumb_odd_ptrs += 1;
                }
                if distinct.len() < 64 {
                    distinct.insert(v);
                }
            } else if v == 0 {
                nulls += 1;
            }
        }
        // Reject compiler switch jump tables (stride == 4 with local forward targets)
        // and Thumb function-pointer jump tables (high rate of odd-bit ROM pointers).
        // For stride >= 8 struct tables, byte-aligned data stream pointers naturally have
        // ~50% odd addresses, whereas Thumb function-pointer vtables have ~100% odd.
        let max_odd_pct = if stride <= 4 { 40 } else { 85 };
        if valid_ptrs > 0 && thumb_odd_ptrs * 100 >= valid_ptrs * max_odd_pct {
            return None;
        }
        if stride == 4 && valid_ptrs > 0 && local_forward_ptrs * 100 >= valid_ptrs * 50 {
            return None;
        }
        if valid_ptrs * 100 >= rows * 45
            && (valid_ptrs + nulls) * 100 >= rows * 85
            && distinct.len() >= 3
        {
            ptr_cols += 1;
            max_distinct_ptrs = max_distinct_ptrs.max(distinct.len());
            for m in &mut ptr_col_mask[col..col + 4] {
                *m = true;
            }
            col += 4;
        } else {
            col += 2;
        }
    }

    if ptr_cols == 0 || max_distinct_ptrs < 3 {
        return None;
    }

    // For stride >= 6 with a single pointer column, require non-pointer columns to be structured
    let col_h = column_entropies(&records);
    let mean_col = col_h.iter().sum::<f64>() / stride as f64;
    if stride >= 6 && ptr_cols == 1 {
        let mut structured_non_ptr = 0usize;
        let non_ptr_cols = stride - 4;
        for (c, &h) in col_h.iter().enumerate() {
            if !ptr_col_mask[c] && h <= 2.2 {
                structured_non_ptr += 1;
            }
        }
        if mean_col > h_overall * 0.90 && structured_non_ptr * 4 < non_ptr_cols {
            return None;
        }
    }

    // Score prefers higher pointer-column density (normalized by stride) and stronger entropy drop
    let drop = (h_overall - mean_col).max(0.0);
    let ptr_density = (ptr_cols * 4) as f64 / stride as f64;
    Some(ptr_density * 4.0 + drop)
}

/// Fallback detector for mixed-stride / variable-spacing pointer-rich struct tables
/// (e.g. alternating 10B/12B OAM+pointer descriptors or sparse 32B records).
fn eval_mixed_pointer_struct(
    window: &[u8],
    table_offset: usize,
    h_overall: f64,
    effective_rom_len: usize,
) -> bool {
    if window.len() < 512 || h_overall > 5.80 {
        return false;
    }
    let min_rom_bus = ROM_BUS_BASE.saturating_add(HEADER_SIZE as u32);
    let max_rom_bus = ROM_BUS_BASE.saturating_add(effective_rom_len as u32);
    let local_switch_lo = ROM_BUS_BASE.saturating_add(table_offset as u32);
    let local_switch_hi = local_switch_lo.saturating_add(0x4000);

    let mut valid_ptrs = 0usize;
    let mut local_forward_ptrs = 0usize;
    let mut thumb_odd_ptrs = 0usize;
    let mut distinct: HashSet<u32> = HashSet::new();
    let mut i = 0usize;
    while i + 4 <= window.len() {
        let v = u32::from_le_bytes([window[i], window[i + 1], window[i + 2], window[i + 3]]);
        if is_valid_rom_or_wram_ptr(v, min_rom_bus, max_rom_bus) {
            valid_ptrs += 1;
            if v >= local_switch_lo && v < local_switch_hi {
                local_forward_ptrs += 1;
            }
            if (v & 1) == 1 && (min_rom_bus..max_rom_bus).contains(&v) {
                thumb_odd_ptrs += 1;
            }
            if distinct.len() < 64 {
                distinct.insert(v);
            }
            i += 4;
        } else {
            i += 2;
        }
    }
    let total_words = window.len() / 4;
    if valid_ptrs < 10
        || distinct.len() < 4
        || valid_ptrs * 100 < total_words * 12
        || thumb_odd_ptrs * 100 >= valid_ptrs * 35
        || local_forward_ptrs * 100 >= valid_ptrs * 50
    {
        return false;
    }
    // Require structured non-pointer bytes (high zero/small-int rate or low entropy)
    let zero_or_small = window.iter().filter(|&&b| b <= 0x10 || b == 0xFF).count();
    h_overall <= 4.60 || zero_or_small * 100 >= window.len() * 42
}

/// Evaluate whether `window` is a low-entropy multi-column fixed-stride record table at `stride`.
fn eval_low_entropy_record_stride(
    window: &[u8],
    stride: usize,
    h_overall: f64,
    min_rows: usize,
    min_bytes: usize,
) -> Option<f64> {
    if stride < 4 {
        return None;
    }
    if !(0.25..=5.60).contains(&h_overall) {
        return None;
    }
    let rows = window.len() / stride;
    if rows < min_rows || rows * stride < min_bytes {
        return None;
    }
    let aligned = &window[..rows * stride];
    let records = RuntimeFixedRecords::new(aligned, stride).ok()?;
    let col_h = column_entropies(&records);
    let mean_col = col_h.iter().sum::<f64>() / stride as f64;
    let min_col = col_h.iter().copied().fold(f64::INFINITY, f64::min);
    let max_col = col_h.iter().copied().fold(0.0f64, f64::max);

    let entropy_drop = h_overall - mean_col;
    // Coprime periodicity check: stride must clearly beat both stride+1 and stride-1
    let h_plus = mean_col_entropy_at(aligned, stride + 1)?;
    let h_minus = mean_col_entropy_at(aligned, stride - 1)?;
    let coprime_drop = (h_plus - mean_col).min(h_minus - mean_col);

    // For medium-high entropy (5.20..=6.65), require unmistakable fixed-stride periodicity
    if h_overall > 5.20
        && (rows < 16
            || coprime_drop < 0.55
            || mean_col > h_overall * 0.72
            || max_col - min_col < 1.50)
    {
        return None;
    }
    // For H in 4.80..=5.20, require strong unmistakable periodicity
    if h_overall > 4.80 && (coprime_drop < 0.45 || mean_col > h_overall * 0.75) {
        return None;
    }

    // Relative + absolute drop suitable for low-entropy tables (H in 0.25..5.20)
    let rel_ok = mean_col <= h_overall * 0.74
        || (mean_col <= h_overall * 0.82 && coprime_drop >= 0.30);
    if entropy_drop < 0.25 || !rel_ok || max_col < 0.80 || max_col - min_col < 0.80 {
        return None;
    }
    if coprime_drop < 0.20 || coprime_drop < entropy_drop * 0.55 {
        return None;
    }
    if stride == 4 && (coprime_drop < 0.30 || entropy_drop < 0.35 || max_col - min_col < 1.00) {
        return None;
    }

    // Extra tile-sheet guard for multiples of 32 bytes (32, 64)
    if stride.is_multiple_of(32) && (coprime_drop < 0.45 || max_col - min_col < 1.50) {
        return None;
    }

    let mut constrained_cols = 0usize;
    let mut varying_cols = 0usize;
    for col in 0..stride {
        let mut zero_or_ff = 0usize;
        let mut distinct = [false; 256];
        let mut distinct_c = 0usize;
        for row in records.iter() {
            let b = row[col];
            if b == 0x00 || b == 0xFF {
                zero_or_ff += 1;
            }
            if !distinct[b as usize] {
                distinct[b as usize] = true;
                distinct_c += 1;
            }
        }
        if col_h[col] <= 1.2 || zero_or_ff * 100 >= rows * 88 {
            constrained_cols += 1;
        }
        if col_h[col] >= 0.80 && distinct_c >= 4 {
            varying_cols += 1;
        }
    }
    let strong_periodicity = coprime_drop >= 0.45 && mean_col <= h_overall * 0.72;
    let constr_ok = if strong_periodicity {
        constrained_cols >= 1 || min_col <= 1.50
    } else {
        constrained_cols * 4 >= stride
    };
    if !constr_ok || varying_cols < 1 {
        return None;
    }

    // Distinct rows check (allows sparse tables while rejecting constant/2-row fill)
    let mut row_counts: BTreeMap<&[u8], usize> = BTreeMap::new();
    let mut max_freq = 0usize;
    for row in records.iter() {
        let c = row_counts.entry(row).or_insert(0);
        *c += 1;
        if *c > max_freq {
            max_freq = *c;
        }
    }
    if row_counts.len() < 4 || max_freq * 100 >= rows * 85 {
        return None;
    }

    Some(coprime_drop)
}

/// Evaluate whether `window` is a smooth 32-bit or 16-bit LUT / offset / heightmap / small-int index table.
fn eval_smooth_lut(window: &[u8], h_overall: f64) -> Option<usize> {
    if window.len() < MIN_LE_PTR_TABLE_BYTES
        || !(0.25..=4.80).contains(&h_overall)
        || is_utf16le_ascii_text(window)
    {
        return None;
    }
    // Mode A: 32-bit LE entries where upper 16 bits (or top sign-extension byte) are 0x00/0xFF in >= 95% of entries
    let words = window.as_chunks::<4>().0;
    if words.len() >= 64 {
        let mut hi_ext = 0usize;
        let mut top_ext = 0usize;
        let mut smooth_pairs = 0usize;
        let mut smooth_24 = 0usize;
        let mut non_const_pairs = 0usize;
        let mut non_zero = 0usize;
        let mut distinct: HashSet<i32> = HashSet::new();
        let mut prev: Option<i32> = None;
        for &wb in words {
            let v = i32::from_le_bytes(wb);
            let hi = u16::from_le_bytes([wb[2], wb[3]]);
            if hi == 0x0000 || hi == 0xFFFF {
                hi_ext += 1;
            }
            if wb[3] == 0x00 || wb[3] == 0xFF {
                top_ext += 1;
            }
            if v != 0 {
                non_zero += 1;
            }
            if distinct.len() < 64 {
                distinct.insert(v);
            }
            if let Some(p) = prev {
                let d = (v as i64 - p as i64).abs();
                if d != 0 {
                    non_const_pairs += 1;
                }
                if d <= 16 {
                    smooth_pairs += 1;
                }
                if d <= 0x10000 {
                    smooth_24 += 1;
                }
            }
            prev = Some(v);
        }
        if hi_ext * 100 >= words.len() * 95
            && non_zero * 100 >= words.len() * 20
            && distinct.len() >= 8
            && non_const_pairs * 4 >= words.len()
            && smooth_pairs * 100 >= (words.len() - 1) * 78
        {
            return Some(4);
        }
        // Mode A2: 24-bit / 16.8 signed fixed-point 32-bit LE table (e.g. BFBP `0xbdf8c4`)
        if top_ext * 100 >= words.len() * 95
            && non_zero * 100 >= words.len() * 40
            && distinct.len() >= 12
            && non_const_pairs * 3 >= words.len()
            && smooth_24 * 100 >= (words.len() - 1) * 75
        {
            return Some(4);
        }
    }

    // Mode B: 16-bit LE monotone / piecewise-linear / small-int LUT & index arrays (`>= 256 B`)
    let hws = window.as_chunks::<2>().0;
    if hws.len() >= 128 {
        let mut hi_bounded = 0usize;
        let mut non_zero = 0usize;
        let mut distinct: HashSet<u16> = HashSet::new();
        let mut smooth_u16 = 0usize;
        let mut smooth_i16 = 0usize;
        let mut smooth_d2 = 0usize;
        let mut non_const_pairs = 0usize;
        let mut asc_nz = 0usize;
        let mut desc_nz = 0usize;
        let mut nz_pairs = 0usize;

        let mut prev_u: Option<u16> = None;
        let mut prev_i: Option<i32> = None;
        let mut prev2_i: Option<i32> = None;

        for &pair in hws {
            let u = u16::from_le_bytes(pair);
            let s = i32::from(u as i16);
            let hi = pair[1];
            if hi <= 0x0F || hi == 0xFF {
                hi_bounded += 1;
            }
            if u != 0 {
                non_zero += 1;
            }
            if distinct.len() < 64 {
                distinct.insert(u);
            }
            if let Some(pu) = prev_u {
                if u != pu {
                    non_const_pairs += 1;
                }
                if u.abs_diff(pu) <= 16 {
                    smooth_u16 += 1;
                }
                if u != 0 && pu != 0 {
                    nz_pairs += 1;
                    if u >= pu && u.abs_diff(pu) <= 64 {
                        asc_nz += 1;
                    }
                    if u <= pu && u.abs_diff(pu) <= 64 {
                        desc_nz += 1;
                    }
                }
            }
            if let Some(pi) = prev_i {
                if (s - pi).abs() <= 256 {
                    smooth_i16 += 1;
                }
                if let Some(p2i) = prev2_i {
                    let d2 = s - 2 * pi + p2i;
                    if d2.abs() <= 64 {
                        smooth_d2 += 1;
                    }
                }
                prev2_i = Some(pi);
            }
            prev_u = Some(u);
            prev_i = Some(s);
        }

        let pairs = hws.len() - 1;
        let triples = hws.len() - 2;
        // B1: Bounded 16-bit LE small-int / index / monotone LUT (e.g. ALIE `0c00 0c00 0e00 0e00...`)
        let mono_ok = nz_pairs >= 32
            && (asc_nz * 100 >= nz_pairs * 80 || desc_nz * 100 >= nz_pairs * 80);
        if hi_bounded * 100 >= hws.len() * 88
            && non_zero * 100 >= hws.len() * 20
            && distinct.len() >= 6
            && non_const_pairs * 4 >= hws.len()
            && (smooth_u16 * 100 >= pairs * 72 || mono_ok)
        {
            return Some(4);
        }
        // B2: Smooth signed 16-bit curve / sine / physics LUT
        if non_zero * 100 >= hws.len() * 40
            && distinct.len() >= 12
            && non_const_pairs * 3 >= hws.len()
            && smooth_i16 * 100 >= pairs * 82
            && smooth_d2 * 100 >= triples * 75
        {
            return Some(4);
        }
    }

    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TableScanMode {
    All,
    PointerOnly,
    RecordAndLutOnly,
}

fn detect_low_entropy_table_window(
    window: &[u8],
    table_offset: usize,
    effective_rom_len: usize,
    mode: TableScanMode,
) -> Option<(usize, LowEntropyTableKind)> {
    if window.len() < MIN_LE_PTR_TABLE_BYTES
        || is_pure_padding_block(window)
        || is_repeating_fill_pattern(window)
        || is_ascii_text_block(window)
        || is_utf16le_ascii_text(window)
        || le_region_has_code_signature(window)
        || looks_like_pcm8_block(window)
    {
        return None;
    }
    let h_overall = shannon_entropy(window);
    if h_overall < 0.20 || h_overall > 7.10 {
        return None;
    }

    // 1. Pointer-bearing struct/pointer tables (highest confidence)
    if mode != TableScanMode::RecordAndLutOnly {
        let mut best_ptr: Option<(usize, f64)> = None;
        for &stride in LE_TABLE_STRIDES {
            if let Some(score) =
                eval_pointer_struct_stride(window, table_offset, stride, h_overall, effective_rom_len)
            {
                if best_ptr.is_none_or(|(bs, bsc)| {
                    score > bsc + 0.05 || ((score - bsc).abs() <= 0.05 && stride < bs)
                }) {
                    best_ptr = Some((stride, score));
                }
            }
        }
        if let Some((stride, best_score)) = best_ptr {
            // Prefer a smaller exact divisor if its score is nearly tied
            let mut chosen = stride;
            for &s in LE_TABLE_STRIDES {
                if s < chosen && chosen.is_multiple_of(s) {
                    if let Some(sc) =
                        eval_pointer_struct_stride(window, table_offset, s, h_overall, effective_rom_len)
                    {
                        if sc >= best_score * 0.90 {
                            chosen = s;
                            break;
                        }
                    }
                }
            }
            return Some((chosen, LowEntropyTableKind::PointerStruct));
        }

        // Mixed-stride / variable-spacing pointer-rich struct blocks
        if eval_mixed_pointer_struct(window, table_offset, h_overall, effective_rom_len) {
            return Some((4, LowEntropyTableKind::PointerStruct));
        }
    }

    if mode == TableScanMode::PointerOnly {
        return None;
    }

    // 2. Low-entropy & structured medium-entropy multi-column fixed-stride record tables
    if window.len() >= MIN_LE_STRUCT_TABLE_BYTES && h_overall <= 5.60 {
        let mut best_rec: Option<(usize, f64)> = None;
        for &stride in LE_TABLE_STRIDES {
            let min_rows = if stride <= 16 { 12 } else { 8 };
            if let Some(drop) =
                eval_low_entropy_record_stride(window, stride, h_overall, min_rows, MIN_LE_STRUCT_TABLE_BYTES)
            {
                if best_rec.is_none_or(|(bs, bd)| drop > bd || (drop == bd && stride < bs)) {
                    best_rec = Some((stride, drop));
                }
            }
        }
        if let Some((stride, best_drop)) = best_rec {
            // Prefer a smaller exact divisor if its coprime drop is nearly tied
            let mut chosen = stride;
            for &s in LE_TABLE_STRIDES {
                if s >= 4 && s < chosen && chosen.is_multiple_of(s) {
                    let min_rows = if s <= 16 { 12 } else { 8 };
                    if let Some(d) =
                        eval_low_entropy_record_stride(window, s, h_overall, min_rows, MIN_LE_STRUCT_TABLE_BYTES)
                    {
                        if d >= best_drop * 0.88 {
                            chosen = s;
                            break;
                        }
                    }
                }
            }
            return Some((chosen, LowEntropyTableKind::LowEntropyRecords));
        }
    }

    // 3. Smooth 32-bit or 16-bit LUT / heightmap / offset / small-int index arrays
    if let Some(stride) = eval_smooth_lut(window, h_overall) {
        return Some((stride, LowEntropyTableKind::SmoothLut));
    }

    None
}

fn scan_low_entropy_tables_with_mode(
    rom: &[u8],
    range_start: usize,
    range_end: usize,
    mode: TableScanMode,
) -> Vec<LowEntropyDataTable> {
    let effective_len = rom.len().min(MAX_ROM_SIZE);
    let end = range_end.min(effective_len);
    let start = range_start.max(MIN_LE_SCAN_OFFSET);
    let mut pos = (start.saturating_add(1)) & !1;
    if pos >= end || end - pos < MIN_LE_PTR_TABLE_BYTES {
        return Vec::new();
    }

    const WIN_SIZE: usize = 1024;
    const STEP: usize = 128;

    let mut out = Vec::new();
    while pos + MIN_LE_PTR_TABLE_BYTES <= end {
        if pos + 4 <= end && rom[pos..pos + 4].iter().all(|&b| b == 0xFF) {
            pos += 4;
            continue;
        }
        let wlen = WIN_SIZE.min(end - pos) & !3;
        if wlen < MIN_LE_PTR_TABLE_BYTES {
            break;
        }
        let Some((stride, kind)) =
            detect_low_entropy_table_window(&rom[pos..pos + wlen], pos, effective_len, mode)
        else {
            pos += STEP;
            continue;
        };

        // Ensure emitted size is a multiple of both `stride` and `4` (required by `validate_data_table_slice`)
        let unit = if stride.is_multiple_of(4) {
            stride
        } else {
            stride * 2
        };

        // Extend forward in chunks of `ext_step` (multiple of `unit`, ~512 B)
        let ext_step = ((512 / unit).max(2)) * unit;
        let run_start = pos;
        let mut run_end = pos + (wlen / unit) * unit;
        let mut cursor = run_end;
        while cursor + ext_step <= end {
            let blk = &rom[cursor..cursor + ext_step];
            let ok = if is_pure_padding_block(blk)
                || is_repeating_fill_pattern(blk)
                || is_ascii_text_block(blk)
                || is_utf16le_ascii_text(blk)
                || le_block_has_code_signature(blk)
                || looks_like_pcm8_block(blk)
            {
                false
            } else {
                let h = shannon_entropy(blk);
                match kind {
                    LowEntropyTableKind::PointerStruct => {
                        eval_pointer_struct_stride(blk, cursor, stride, h, effective_len).is_some()
                            || (stride == 4
                                && eval_mixed_pointer_struct(blk, cursor, h, effective_len))
                    }
                    LowEntropyTableKind::LowEntropyRecords => {
                        eval_low_entropy_record_stride(blk, stride, h, 8, ext_step).is_some()
                    }
                    LowEntropyTableKind::SmoothLut => eval_smooth_lut(blk, h).is_some(),
                }
            };
            if ok {
                run_end = cursor + ext_step;
                cursor = run_end;
            } else {
                break;
            }
        }

        // Trim leading/trailing padding on `unit` boundaries (preserves both stride and 4-byte multiple)
        let (trim_start, trim_end) =
            trim_padding_aligned(&rom[run_start..run_end], run_start, unit.max(4), 128);
        let run_len = (trim_end.saturating_sub(trim_start) / unit) * unit;
        let min_bytes = match kind {
            LowEntropyTableKind::PointerStruct | LowEntropyTableKind::SmoothLut => {
                MIN_LE_PTR_TABLE_BYTES
            }
            LowEntropyTableKind::LowEntropyRecords => MIN_LE_STRUCT_TABLE_BYTES,
        };
        if run_len >= min_bytes {
            let slice = &rom[trim_start..trim_start + run_len];
            if !is_pure_padding_block(slice)
                && !is_repeating_fill_pattern(slice)
                && !has_large_interior_pad_run(slice, MAX_INTERIOR_PAD_RUN)
                && !le_region_has_code_signature(slice)
            {
                out.push(LowEntropyDataTable {
                    offset: trim_start,
                    size: run_len,
                    stride,
                    row_count: run_len / stride,
                    kind,
                });
                pos = (trim_start + run_len + 1) & !1;
                continue;
            }
        }
        pos = run_end.max(run_start + STEP);
    }

    out
}

/// Scan an unclaimed byte range `[range_start, range_end)` for pointer-bearing
/// and low-entropy fixed-stride record/LUT tables (`rom.data-table`).
#[must_use]
pub fn scan_low_entropy_data_tables_in_range(
    rom: &[u8],
    range_start: usize,
    range_end: usize,
) -> Vec<LowEntropyDataTable> {
    scan_low_entropy_tables_with_mode(rom, range_start, range_end, TableScanMode::All)
}

/// Scan an unclaimed byte range `[range_start, range_end)` for pointer-bearing
/// fixed-stride and mixed-stride struct tables (`rom.data-table`) only.
#[must_use]
pub fn scan_low_entropy_pointer_tables_in_range(
    rom: &[u8],
    range_start: usize,
    range_end: usize,
) -> Vec<LowEntropyDataTable> {
    scan_low_entropy_tables_with_mode(rom, range_start, range_end, TableScanMode::PointerOnly)
}

/// Scan an unclaimed byte range `[range_start, range_end)` for non-pointer
/// low-entropy fixed-stride record tables and 16-bit/32-bit smooth LUTs (`rom.data-table`).
#[must_use]
pub fn scan_low_entropy_record_and_lut_tables_in_range(
    rom: &[u8],
    range_start: usize,
    range_end: usize,
) -> Vec<LowEntropyDataTable> {
    scan_low_entropy_tables_with_mode(rom, range_start, range_end, TableScanMode::RecordAndLutOnly)
}

// ---------------------------------------------------------------------------
// Scanner 2: Sparse / Low-Entropy 16-bit GBA Tilemaps (`gfx.gba-tilemap`)
// ---------------------------------------------------------------------------

const LE_TM_BLOCK_BYTES: usize = 256;
const LE_TM_SCAN_STEP: usize = 128;

fn block_passes_le_tilemap(blk: &[u8], effective_rom_len: usize) -> bool {
    if blk.len() < LE_TM_BLOCK_BYTES || !blk.len().is_multiple_of(2) {
        return false;
    }
    if is_pure_padding_block(blk)
        || le_block_has_code_signature(blk)
        || is_ascii_text_block(blk)
        || is_utf16le_ascii_text(blk)
        || has_rom_pointer_cluster(blk, effective_rom_len)
        || looks_like_pcm8_block(blk)
    {
        return false;
    }

    let h = shannon_entropy(blk);
    if !(0.10..4.85).contains(&h) {
        return false;
    }

    let entries = blk.as_chunks::<2>().0;
    let count = entries.len();
    if count < 128 {
        return false;
    }

    let mut pal_nz = [0usize; 16];
    let mut flip_pat = [0usize; 4];
    let mut nz_count = 0usize;
    let mut ffff_count = 0usize;
    let mut flip_nz = 0usize;
    let mut neg_wrap_nz = 0usize;
    let mut hi_le_0f = 0usize;
    let mut identity_count = 0usize;
    let mut distinct_nz: HashSet<u16> = HashSet::new();

    let mut nz_pairs_h = 0usize;
    let mut coherent_h = 0usize;

    let mut prev_w: Option<u16> = None;
    for (i, &pair) in entries.iter().enumerate() {
        let w = u16::from_le_bytes(pair);
        if w == i as u16 {
            identity_count += 1;
        }
        if (w >> 8) <= 0x0F {
            hi_le_0f += 1;
        }
        if w == 0xFFFF {
            ffff_count += 1;
        } else if w != 0x0000 {
            nz_count += 1;
            pal_nz[(w >> 12) as usize] += 1;
            let fp = ((w >> 10) & 0x03) as usize;
            flip_pat[fp] += 1;
            if fp != 0 {
                flip_nz += 1;
            }
            if w >= 0xF800 {
                neg_wrap_nz += 1;
            }
            if distinct_nz.len() < 64 {
                distinct_nz.insert(w);
            }
        }

        if let Some(pw) = prev_w {
            if w != 0x0000 || pw != 0x0000 {
                nz_pairs_h += 1;
                if w == pw || (w & 0x03FF).abs_diff(pw & 0x03FF) <= 2 {
                    coherent_h += 1;
                }
            }
        }
        prev_w = Some(w);
    }

    // Must have meaningful non-zero tile entries and not be FFFF/identity ramp
    if nz_count < 8
        || distinct_nz.len() < 2
        || ffff_count * 100 >= count * 5
        || identity_count * 100 >= count * 90
        || neg_wrap_nz * 100 >= nz_count * 12
    {
        return false;
    }

    // Sparse flip bits on non-zero entries, OR uniform consistent flip-bit pattern
    // (e.g. horizontally-flipped / descending GBA screenblock where 100% of tiles have 0x0400).
    let max_flip_pat = flip_pat.into_iter().max().unwrap_or(0);
    let uniform_flip = max_flip_pat * 100 >= nz_count * 85;
    if flip_nz * 100 > nz_count * 45 && !uniform_flip {
        return false;
    }

    // Strong palette-bank concentration on non-zero entries (top 2 banks >= 90%)
    pal_nz.sort_unstable();
    let top2 = pal_nz[15] + pal_nz[14];
    if top2 * 100 < nz_count * 90 && hi_le_0f * 100 < count * 92 {
        return false;
    }

    // 1D horizontal coherence (handles both ascending & descending tile indices) OR 2D row-stride coherence
    let min_h_pct = if uniform_flip && flip_nz * 100 > nz_count * 45 {
        60
    } else {
        45
    };
    let h_ok = nz_pairs_h >= 8 && coherent_h * 100 >= nz_pairs_h * min_h_pct;
    if h_ok {
        return true;
    }

    for row_stride in [32usize, 16, 64] {
        if count <= row_stride {
            continue;
        }
        let mut r_pairs = 0usize;
        let mut r_coh = 0usize;
        for i in row_stride..count {
            let a = u16::from_le_bytes(entries[i - row_stride]);
            let b = u16::from_le_bytes(entries[i]);
            if a != 0x0000 || b != 0x0000 {
                r_pairs += 1;
                if a == b || (a & 0x03FF).abs_diff(b & 0x03FF) <= 2 {
                    r_coh += 1;
                }
            }
        }
        if r_pairs >= 8 && r_coh * 100 >= r_pairs * 38 {
            return true;
        }
    }

    false
}

fn validate_le_tilemap_slice(slice: &[u8], effective_rom_len: usize) -> bool {
    if slice.len() < MIN_LE_TILEMAP_BYTES || !slice.len().is_multiple_of(2) {
        return false;
    }
    if is_pure_padding_block(slice)
        || has_large_interior_pad_run(slice, MAX_INTERIOR_PAD_RUN)
        || le_region_has_code_signature(slice)
    {
        return false;
    }
    let mut distinct_nz: HashSet<u16> = HashSet::new();
    let mut nz_count = 0usize;
    let entries = slice.as_chunks::<2>().0;
    for &p in entries {
        let w = u16::from_le_bytes(p);
        if w != 0x0000 && w != 0xFFFF {
            nz_count += 1;
            if distinct_nz.len() < 16 {
                distinct_nz.insert(w);
            }
        }
    }
    if distinct_nz.len() < 3 || nz_count * 100 < entries.len() * 2 {
        return false;
    }

    let mut total_blocks = 0usize;
    let mut valid_blocks = 0usize;
    let mut pos = 0usize;
    while pos + LE_TM_BLOCK_BYTES <= slice.len() {
        total_blocks += 1;
        if block_passes_le_tilemap(&slice[pos..pos + LE_TM_BLOCK_BYTES], effective_rom_len) {
            valid_blocks += 1;
        }
        pos += LE_TM_BLOCK_BYTES;
    }
    if total_blocks == 1 {
        // For short 256..511 B tilemaps, require strong hi<=0x0F concentration, >= 37.5% non-zero
        // entries (rejecting sparse noisy-0x00 padding pages), and >= 6 distinct tiles.
        let hi_le_0f = entries
            .iter()
            .filter(|&&p| p[1] <= 0x0F)
            .count();
        let has_ffff = entries.contains(&[0xFF, 0xFF]);
        return valid_blocks == 1
            && !has_ffff
            && distinct_nz.len() >= 6
            && nz_count >= 48
            && hi_le_0f * 100 >= entries.len() * 92;
    }
    total_blocks >= 2 && valid_blocks * 100 >= total_blocks * 60
}

/// Scan an unclaimed byte range `[range_start, range_end)` for sparse / low-entropy
/// 16-bit GBA screenblock tilemaps (`gfx.gba-tilemap`).
#[must_use]
pub fn scan_low_entropy_tilemaps_in_range(
    rom: &[u8],
    range_start: usize,
    range_end: usize,
) -> Vec<LowEntropyTilemap> {
    let effective_len = rom.len().min(MAX_ROM_SIZE);
    let end = range_end.min(effective_len);
    let start = range_start.max(MIN_LE_SCAN_OFFSET);
    let mut pos = (start.saturating_add(3)) & !3;
    if pos >= end || end - pos < MIN_LE_TILEMAP_BYTES {
        return Vec::new();
    }

    let mut out = Vec::new();
    while pos + MIN_LE_TILEMAP_BYTES <= end {
        if rom[pos..pos + 4].iter().all(|&b| b == 0xFF) {
            pos += 4;
            continue;
        }
        if !block_passes_le_tilemap(&rom[pos..pos + LE_TM_BLOCK_BYTES], effective_len) {
            pos += LE_TM_SCAN_STEP;
            continue;
        }

        let (snapped_start, _) =
            trim_padding_aligned(&rom[pos..pos + LE_TM_BLOCK_BYTES], pos, 4, 256);
        let run_start = if snapped_start > pos
            && snapped_start + LE_TM_BLOCK_BYTES <= end
            && block_passes_le_tilemap(
                &rom[snapped_start..snapped_start + LE_TM_BLOCK_BYTES],
                effective_len,
            ) {
            snapped_start
        } else {
            pos
        };

        let mut run_end = run_start + LE_TM_BLOCK_BYTES;
        let mut cursor = run_end;
        let mut bridged_empty = 0usize;
        while cursor + LE_TM_BLOCK_BYTES <= end {
            let blk = &rom[cursor..cursor + LE_TM_BLOCK_BYTES];
            if block_passes_le_tilemap(blk, effective_len) {
                run_end = cursor + LE_TM_BLOCK_BYTES;
                cursor = run_end;
                bridged_empty = 0;
            } else if bridged_empty < 3
                && !le_block_has_code_signature(blk)
                && !is_ascii_text_block(blk)
                && blk.iter().filter(|&&b| b == 0x00).count() * 100 >= blk.len() * 90
                && cursor + 2 * LE_TM_BLOCK_BYTES <= end
            {
                // Allow bridging up to 3 sparse/empty 512 B screenblock bands (<= 1.5 KiB)
                // only if a valid tilemap block follows
                let mut found_next = false;
                for ahead in 1..=(3 - bridged_empty) {
                    let next_off = cursor + ahead * LE_TM_BLOCK_BYTES;
                    if next_off + LE_TM_BLOCK_BYTES <= end
                        && block_passes_le_tilemap(
                            &rom[next_off..next_off + LE_TM_BLOCK_BYTES],
                            effective_len,
                        )
                    {
                        run_end = next_off + LE_TM_BLOCK_BYTES;
                        cursor = run_end;
                        bridged_empty = 0;
                        found_next = true;
                        break;
                    }
                }
                if !found_next {
                    break;
                }
            } else {
                break;
            }
        }

        let (trim_start, trim_end) =
            trim_padding_aligned(&rom[run_start..run_end], run_start, 4, 256);
        let run_len = trim_end.saturating_sub(trim_start) & !1;
        if run_len >= MIN_LE_TILEMAP_BYTES
            && validate_le_tilemap_slice(&rom[trim_start..trim_start + run_len], effective_len)
        {
            out.push(LowEntropyTilemap {
                offset: trim_start,
                size: run_len,
                entry_count: run_len / 2,
            });
            pos = (trim_start + run_len + 3) & !3;
            continue;
        }
        pos = run_end.max(run_start + LE_TM_SCAN_STEP);
    }

    out
}

// ---------------------------------------------------------------------------
// Scanner 3: Low-Color / Sparse 8bpp Tile Sheets & Mode-4 (`gfx.gba-tiles-8bpp`)
// ---------------------------------------------------------------------------

const LE_T8_BLOCK_BYTES: usize = 512;
const LE_T8_SCAN_STEP: usize = 128;

fn block_passes_le_8bpp(blk: &[u8], effective_rom_len: usize) -> bool {
    if blk.len() < LE_T8_BLOCK_BYTES || !blk.len().is_multiple_of(64) {
        return false;
    }
    if is_pure_padding_block(blk)
        || is_repeating_fill_pattern(blk)
        || le_block_has_code_signature(blk)
        || is_ascii_text_block(blk)
        || is_utf16le_ascii_text(blk)
        || has_rom_pointer_cluster(blk, effective_rom_len)
        || looks_like_pcm8_block(blk)
    {
        return false;
    }

    let h = shannon_entropy(blk);
    if !(0.35..4.85).contains(&h) {
        return false;
    }

    // Reject 16-bit screenblock tilemaps (odd bytes heavily 0x00)
    let odd_zero = blk.iter().skip(1).step_by(2).filter(|&&b| b == 0x00).count();
    let even_zero = blk.iter().step_by(2).filter(|&&b| b == 0x00).count();
    if odd_zero * 100 >= (blk.len() / 2) * 85 && odd_zero > even_zero + blk.len() / 8 {
        return false;
    }

    // Identify dominant background byte (supports both 0x00 and non-zero solid backgrounds)
    let mut byte_counts = [0usize; 256];
    let mut distinct_bytes = 0usize;
    let mut bg_byte = 0u8;
    let mut bg_count = 0usize;
    for &b in blk {
        let c = &mut byte_counts[b as usize];
        if *c == 0 {
            distinct_bytes += 1;
        }
        *c += 1;
        if *c > bg_count {
            bg_count = *c;
            bg_byte = b;
        }
    }
    let mut non_bg_bytes = 0usize;
    let mut same_nib_nbg = 0usize;
    for &b in blk {
        if b != bg_byte {
            non_bg_bytes += 1;
            if (b & 0x0F) == (b >> 4) {
                same_nib_nbg += 1;
            }
        }
    }
    if distinct_bytes < 3 || non_bg_bytes * 100 < blk.len() * 6 || bg_byte == 0xFF {
        return false;
    }

    let mut hb8_t = 0usize;
    let mut hb8_m = 0usize;
    let mut vb8_t = 0usize;
    let mut vb8_m = 0usize;
    for tile in blk.as_chunks::<64>().0 {
        for r in 0..8 {
            let row = &tile[r * 8..r * 8 + 8];
            for c in 0..7 {
                let a = row[c];
                let b = row[c + 1];
                if a != bg_byte || b != bg_byte {
                    hb8_t += 1;
                    if a == b {
                        hb8_m += 1;
                    }
                }
            }
            if r < 7 {
                let nr = &tile[(r + 1) * 8..(r + 1) * 8 + 8];
                for c in 0..8 {
                    let a = row[c];
                    let b = nr[c];
                    if a != bg_byte || b != bg_byte {
                        vb8_t += 1;
                        if a == b {
                            vb8_m += 1;
                        }
                    }
                }
            }
        }
    }

    let mut vb4_t = 0usize;
    let mut vb4_m = 0usize;
    for tile in blk.as_chunks::<32>().0 {
        for r in 0..7 {
            let r0 = &tile[r * 4..r * 4 + 4];
            let r1 = &tile[(r + 1) * 4..(r + 1) * 4 + 4];
            for c in 0..4 {
                if r0[c] != bg_byte || r1[c] != bg_byte {
                    vb4_t += 1;
                    if r0[c] == r1[c] {
                        vb4_m += 1;
                    }
                }
            }
        }
    }

    let hb8 = if hb8_t > 0 { hb8_m as f64 / hb8_t as f64 } else { 0.0 };
    let vb8 = if vb8_t > 0 { vb8_m as f64 / vb8_t as f64 } else { 0.0 };
    let vb4 = if vb4_t > 0 { vb4_m as f64 / vb4_t as f64 } else { 0.0 };
    let hn = if non_bg_bytes > 0 {
        same_nib_nbg as f64 / non_bg_bytes as f64
    } else {
        0.0
    };

    // Estimate 4bpp per-32B unique-nibble count (8bpp uses palette indices spread across nibbles)
    let mut sum_nib32 = 0usize;
    let mut nbg_t32 = 0usize;
    for tile in blk.as_chunks::<32>().0 {
        let mut mask = 0u16;
        let mut nbg = false;
        for &b in tile {
            if b != bg_byte {
                nbg = true;
            }
            mask |= 1u16 << (b & 0x0F);
            mask |= 1u16 << (b >> 4);
        }
        if nbg {
            nbg_t32 += 1;
            sum_nib32 += mask.count_ones() as usize;
        }
    }
    let mean_nib32 = if nbg_t32 > 0 {
        sum_nib32 as f64 / nbg_t32 as f64
    } else {
        0.0
    };

    // Case A: Tiled 8x8 8bpp (strong horizontal byte runs + 8B vertical correlation, beats 4bpp
    // or clearly uses byte-level palette indices rather than packed nibbles)
    if hb8 >= 0.30
        && vb8 >= 0.24
        && (hb8 > hn + 0.08
            || vb8 > vb4 + 0.05
            || (distinct_bytes >= 6 && hb8 >= 0.42 && vb8 >= 0.34 && mean_nib32 >= 9.5))
    {
        return true;
    }

    // Case B: Linear Mode-4 / arbitrary-width 8bpp bitmap texture
    if hb8 >= 0.34 && (hb8 > hn + 0.06 || distinct_bytes >= 8) {
        for row_stride in [256usize, 240, 160, 128, 120, 96, 80, 64, 48, 32, 24, 16] {
            if blk.len() <= row_stride * 2 {
                continue;
            }
            let mut vr_t = 0usize;
            let mut vr_m = 0usize;
            for i in 0..(blk.len() - row_stride) {
                let a = blk[i];
                let b = blk[i + row_stride];
                if a != bg_byte || b != bg_byte {
                    vr_t += 1;
                    if a == b {
                        vr_m += 1;
                    }
                }
            }
            if vr_t >= 32 && (vr_m as f64 / vr_t as f64) >= 0.28 {
                return true;
            }
        }
    }

    false
}

/// Scan an unclaimed byte range `[range_start, range_end)` for low-color / sparse
/// 8bpp tile sheets and Mode-4 bitmaps (`gfx.gba-tiles-8bpp`, 4B-aligned scan, 64B-multiple size).
#[must_use]
pub fn scan_low_entropy_tiles_8bpp_in_range(
    rom: &[u8],
    range_start: usize,
    range_end: usize,
) -> Vec<LowEntropyTiles8bpp> {
    let effective_len = rom.len().min(MAX_ROM_SIZE);
    let end = range_end.min(effective_len);
    let start = range_start.max(MIN_LE_SCAN_OFFSET);
    let mut pos = (start.saturating_add(3)) & !3;
    if pos >= end || end - pos < MIN_LE_TILES_8BPP_BYTES {
        return Vec::new();
    }

    let mut out = Vec::new();
    while pos + MIN_LE_TILES_8BPP_BYTES <= end {
        if rom[pos..pos + 4].iter().all(|&b| b == 0xFF) {
            pos += 4;
            continue;
        }
        if !block_passes_le_8bpp(&rom[pos..pos + LE_T8_BLOCK_BYTES], effective_len) {
            pos += LE_T8_SCAN_STEP;
            continue;
        }

        let (snapped_start, _) =
            trim_padding_aligned(&rom[pos..pos + LE_T8_BLOCK_BYTES], pos, 64, 256);
        let run_start = if snapped_start > pos
            && snapped_start + LE_T8_BLOCK_BYTES <= end
            && block_passes_le_8bpp(
                &rom[snapped_start..snapped_start + LE_T8_BLOCK_BYTES],
                effective_len,
            ) {
            snapped_start
        } else {
            pos
        };

        let mut run_end = run_start + LE_T8_BLOCK_BYTES;
        let mut cursor = run_end;
        while cursor + LE_T8_BLOCK_BYTES <= end {
            let blk = &rom[cursor..cursor + LE_T8_BLOCK_BYTES];
            if block_passes_le_8bpp(blk, effective_len) {
                run_end = cursor + LE_T8_BLOCK_BYTES;
                cursor = run_end;
            } else if !le_block_has_code_signature(blk)
                && !is_ascii_text_block(blk)
                && cursor + 2 * LE_T8_BLOCK_BYTES <= end
                && block_passes_le_8bpp(
                    &rom[cursor + LE_T8_BLOCK_BYTES..cursor + 2 * LE_T8_BLOCK_BYTES],
                    effective_len,
                )
            {
                run_end = cursor + 2 * LE_T8_BLOCK_BYTES;
                cursor = run_end;
            } else {
                break;
            }
        }

        let (trim_start, trim_end) =
            trim_padding_aligned(&rom[run_start..run_end], run_start, 64, 256);
        let run_len = (trim_end.saturating_sub(trim_start)) & !63;
        if run_len >= MIN_LE_TILES_8BPP_BYTES {
            let slice = &rom[trim_start..trim_start + run_len];
            if !is_pure_padding_block(slice)
                && !is_repeating_fill_pattern(slice)
                && !has_large_interior_pad_run(slice, MAX_INTERIOR_PAD_RUN)
                && !le_region_has_code_signature(slice)
            {
                out.push(LowEntropyTiles8bpp {
                    offset: trim_start,
                    size: run_len,
                    tile_count: run_len / 64,
                });
                pos = (trim_start + run_len + 3) & !3;
                continue;
            }
        }
        pos = run_end.max(run_start + LE_T8_SCAN_STEP);
    }

    out
}

// ---------------------------------------------------------------------------
// Scanner 4: Low-Color / Sparse 4bpp Tile Sheets (`gfx.gba-tiles-4bpp`)
// ---------------------------------------------------------------------------

const LE_T4_BLOCK_BYTES: usize = 512;
const LE_T4_SCAN_STEP: usize = 256;

fn block_passes_le_4bpp(blk: &[u8], effective_rom_len: usize) -> bool {
    if blk.len() < LE_T4_BLOCK_BYTES || !blk.len().is_multiple_of(32) {
        return false;
    }
    if is_pure_padding_block(blk)
        || is_repeating_fill_pattern(blk)
        || le_block_has_code_signature(blk)
        || is_ascii_text_block(blk)
        || is_utf16le_ascii_text(blk)
        || has_rom_pointer_cluster(blk, effective_rom_len)
        || looks_like_pcm8_block(blk)
    {
        return false;
    }

    let h = shannon_entropy(blk);
    if !(0.30..4.85).contains(&h) {
        return false;
    }

    // Reject 16-bit screenblock tilemaps (odd bytes heavily 0x00)
    let odd_zero = blk.iter().skip(1).step_by(2).filter(|&&b| b == 0x00).count();
    let even_zero = blk.iter().step_by(2).filter(|&&b| b == 0x00).count();
    if odd_zero * 100 >= (blk.len() / 2) * 85 && odd_zero > even_zero + blk.len() / 8 {
        return false;
    }

    // Reject binary 0x00/0xFF-only bitmasks
    let zero_or_ff = blk.iter().filter(|&&b| b == 0x00 || b == 0xFF).count();
    if zero_or_ff * 100 >= blk.len() * 94 {
        return false;
    }

    let mut seen = [false; 256];
    let mut distinct_bytes = 0usize;
    let mut block_nib_mask = 0u16;
    let mut nib_counts = [0usize; 16];
    for &b in blk {
        if !seen[b as usize] {
            seen[b as usize] = true;
            distinct_bytes += 1;
        }
        let lo = (b & 0x0F) as usize;
        let hi = (b >> 4) as usize;
        nib_counts[lo] += 1;
        nib_counts[hi] += 1;
        block_nib_mask |= 1u16 << lo;
        block_nib_mask |= 1u16 << hi;
    }
    let distinct_nibbles = block_nib_mask.count_ones();
    // Allow 2-color 4bpp fonts & sparse tiles (`distinct_nibbles >= 2`, `distinct_bytes >= 3`),
    // e.g. `{0, 1}` in AOGE and `{0, 0xF}` in BW6P.
    if distinct_bytes < 3 || distinct_nibbles < 2 {
        return false;
    }

    // Dominant background nibble (supports both 0x00 and non-zero solid backgrounds like 0x77/0xEE)
    let mut bg_nib = 0u8;
    let mut bg_nib_count = 0usize;
    for (n, &c) in nib_counts.iter().enumerate() {
        if c > bg_nib_count {
            bg_nib_count = c;
            bg_nib = n as u8;
        }
    }
    let bg_byte = (bg_nib << 4) | bg_nib;
    if bg_byte == 0xFF {
        return false;
    }

    let mut total_tiles = 0usize;
    let mut non_empty_tiles = 0usize;
    let mut sum_unique_nibbles = 0usize;
    let mut hn_t = 0usize;
    let mut hn_m = 0usize;
    let mut vn_t = 0usize;
    let mut vn_m = 0usize;
    let mut vb4_t = 0usize;
    let mut vb4_m = 0usize;

    for tile in blk.as_chunks::<32>().0 {
        total_tiles += 1;
        let mut nib_mask = 0u16;
        let mut non_bg = false;
        for &b in tile {
            if b != bg_byte {
                non_bg = true;
            }
            nib_mask |= 1u16 << (b & 0x0F);
            nib_mask |= 1u16 << (b >> 4);
        }
        if non_bg {
            non_empty_tiles += 1;
            sum_unique_nibbles += nib_mask.count_ones() as usize;
        }

        for r in 0..8 {
            let row = &tile[r * 4..r * 4 + 4];
            for c in 0..4 {
                let b = row[c];
                let lo = b & 0x0F;
                let hi = b >> 4;
                if lo != bg_nib || hi != bg_nib {
                    hn_t += 1;
                    if lo == hi {
                        hn_m += 1;
                    }
                }
                if c < 3 {
                    let nlo = row[c + 1] & 0x0F;
                    if hi != bg_nib || nlo != bg_nib {
                        hn_t += 1;
                        if hi == nlo {
                            hn_m += 1;
                        }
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
                if a != bg_byte || b != bg_byte {
                    vb4_t += 1;
                    if a == b {
                        vb4_m += 1;
                    }
                    let a_lo = a & 0x0F;
                    let b_lo = b & 0x0F;
                    if a_lo != bg_nib || b_lo != bg_nib {
                        vn_t += 1;
                        if a_lo == b_lo {
                            vn_m += 1;
                        }
                    }
                    let a_hi = a >> 4;
                    let b_hi = b >> 4;
                    if a_hi != bg_nib || b_hi != bg_nib {
                        vn_t += 1;
                        if a_hi == b_hi {
                            vn_m += 1;
                        }
                    }
                }
            }
        }
    }

    if total_tiles < 16 || non_empty_tiles < 2 {
        return false;
    }
    let mean_unique_nibs = sum_unique_nibbles as f64 / non_empty_tiles as f64;
    if mean_unique_nibs > 10.5 {
        return false;
    }

    let hn = if hn_t > 0 { hn_m as f64 / hn_t as f64 } else { 0.0 };
    let vn = if vn_t > 0 { vn_m as f64 / vn_t as f64 } else { 0.0 };
    let vb4 = if vb4_t > 0 { vb4_m as f64 / vb4_t as f64 } else { 0.0 };

    if hn < 0.14 || vn < 0.18 || vb4 < 0.10 {
        return false;
    }

    // Disambiguate against 8bpp and non-4B-stride data by checking stride 3, 5, and 8
    let stride_match_nbg = |stride: usize| -> f64 {
        let mut t = 0usize;
        let mut m = 0usize;
        for i in 0..(blk.len() - stride) {
            let a = blk[i];
            let b = blk[i + stride];
            if a != bg_byte || b != bg_byte {
                t += 1;
                if a == b {
                    m += 1;
                }
            }
        }
        if t > 0 { m as f64 / t as f64 } else { 0.0 }
    };

    let vb3 = stride_match_nbg(3);
    let vb5 = stride_match_nbg(5);
    let vb8 = stride_match_nbg(8);
    let hb1 = stride_match_nbg(1);

    // Reject if 8bpp dominates
    if hb1 > hn + 0.08 && vb8 > vb4 + 0.08 {
        return false;
    }

    // Strict gate for 2-color 4bpp fonts (`distinct_nibbles == 2`): require clear 4B row-stride
    // dominance OR solid-background 2-color 4bpp tiles with strong 2D nibble coherence.
    let stride4_dominant = vb4 >= vb3 * 1.25 + 0.03 && vb4 >= vb5 * 1.25 + 0.03;
    if distinct_nibbles == 2 {
        let font_2col_ok = stride4_dominant && vb4 >= 0.12 && non_empty_tiles >= 4;
        let solid_bg_2col_ok = bg_nib != 0
            && hn >= 0.45
            && vn >= 0.45
            && vb4 >= 0.35
            && vb4 >= vb3 * 0.92
            && vb4 >= vb5 * 0.92
            && hb1 <= hn + 0.08;
        return font_2col_ok || solid_bg_2col_ok;
    }

    // 4-byte row stride must beat off-stride 3 & 5 (or flat non-zero-background 4bpp tiles)
    let off_stride_max = vb3.max(vb5);
    let non_zero_bg_flat = bg_nib != 0
        && mean_unique_nibs <= 6.5
        && hn >= 0.42
        && vn >= 0.42
        && vb4 >= 0.32
        && vb4 >= vb3 * 0.92
        && vb4 >= vb5 * 0.92
        && hb1 <= hn + 0.08;
    if vb4 < off_stride_max * 1.05 && !non_zero_bg_flat {
        return false;
    }

    // Either strong overall 4bpp correlation OR clear 4-byte row-stride dominance over stride 3 & 5
    let strong_4bpp = hn >= 0.26 && vn >= 0.26 && vb4 >= 0.14;
    strong_4bpp || stride4_dominant || non_zero_bg_flat
}

/// Scan an unclaimed byte range `[range_start, range_end)` for low-color / sparse
/// 4bpp tile sheets (`gfx.gba-tiles-4bpp`, 4B-aligned scan, 32B-multiple size).
#[must_use]
pub fn scan_low_entropy_tiles_4bpp_in_range(
    rom: &[u8],
    range_start: usize,
    range_end: usize,
) -> Vec<LowEntropyTiles4bpp> {
    let effective_len = rom.len().min(MAX_ROM_SIZE);
    let end = range_end.min(effective_len);
    let start = range_start.max(MIN_LE_SCAN_OFFSET);
    let mut pos = (start.saturating_add(3)) & !3;
    if pos >= end || end - pos < MIN_LE_TILES_4BPP_BYTES {
        return Vec::new();
    }

    let mut out = Vec::new();
    while pos + MIN_LE_TILES_4BPP_BYTES <= end {
        if rom[pos..pos + 4].iter().all(|&b| b == 0xFF) {
            pos += 4;
            continue;
        }
        if !block_passes_le_4bpp(&rom[pos..pos + LE_T4_BLOCK_BYTES], effective_len) {
            pos += LE_T4_SCAN_STEP;
            continue;
        }

        let (snapped_start, _) =
            trim_padding_aligned(&rom[pos..pos + LE_T4_BLOCK_BYTES], pos, 32, 256);
        let run_start = if snapped_start > pos
            && snapped_start + LE_T4_BLOCK_BYTES <= end
            && block_passes_le_4bpp(
                &rom[snapped_start..snapped_start + LE_T4_BLOCK_BYTES],
                effective_len,
            ) {
            snapped_start
        } else {
            pos
        };

        let mut run_end = run_start + LE_T4_BLOCK_BYTES;
        let mut cursor = run_end;
        while cursor + LE_T4_BLOCK_BYTES <= end {
            let blk = &rom[cursor..cursor + LE_T4_BLOCK_BYTES];
            if block_passes_le_4bpp(blk, effective_len) {
                run_end = cursor + LE_T4_BLOCK_BYTES;
                cursor = run_end;
            } else if !le_block_has_code_signature(blk)
                && !is_ascii_text_block(blk)
                && cursor + 2 * LE_T4_BLOCK_BYTES <= end
                && block_passes_le_4bpp(
                    &rom[cursor + LE_T4_BLOCK_BYTES..cursor + 2 * LE_T4_BLOCK_BYTES],
                    effective_len,
                )
            {
                run_end = cursor + 2 * LE_T4_BLOCK_BYTES;
                cursor = run_end;
            } else {
                break;
            }
        }

        let (trim_start, trim_end) =
            trim_padding_aligned(&rom[run_start..run_end], run_start, 32, 256);
        let run_len = (trim_end.saturating_sub(trim_start)) & !31;
        if run_len >= MIN_LE_TILES_4BPP_BYTES {
            let slice = &rom[trim_start..trim_start + run_len];
            if !is_pure_padding_block(slice)
                && !is_repeating_fill_pattern(slice)
                && !has_large_interior_pad_run(slice, MAX_INTERIOR_PAD_RUN)
                && !le_region_has_code_signature(slice)
            {
                out.push(LowEntropyTiles4bpp {
                    offset: trim_start,
                    size: run_len,
                    tile_count: run_len / 32,
                });
                pos = (trim_start + run_len + 3) & !3;
                continue;
            }
        }
        pos = run_end.max(run_start + LE_T4_SCAN_STEP);
    }

    out
}

// ---------------------------------------------------------------------------
// Scanner 5: Standalone 1bpp Bitmap Fonts (`gfx.gba-font-1bpp`)
// ---------------------------------------------------------------------------

const LE_FONT_BLOCK_BYTES: usize = 512;
const LE_FONT_SCAN_STEP: usize = 256;

fn detect_1bpp_font_glyph_bytes(blk: &[u8], effective_rom_len: usize) -> Option<usize> {
    if blk.len() < LE_FONT_BLOCK_BYTES || !blk.len().is_multiple_of(8) {
        return None;
    }
    if is_pure_padding_block(blk)
        || is_repeating_fill_pattern(blk)
        || le_block_has_code_signature(blk)
        || is_ascii_text_block(blk)
        || has_rom_pointer_cluster(blk, effective_rom_len)
        || looks_like_pcm8_block(blk)
    {
        return None;
    }

    let h = shannon_entropy(blk);
    if !(0.40..4.50).contains(&h) {
        return None;
    }

    // Reject 16-bit screenblock tilemaps and 32-bit sign-extended integer tables (0x0000 / 0xFFFF hi16)
    let odd_zero = blk.iter().skip(1).step_by(2).filter(|&&b| b == 0x00).count();
    if odd_zero * 100 >= (blk.len() / 2) * 80 {
        return None;
    }
    let words = blk.as_chunks::<4>().0;
    let sign_ext_words = words
        .iter()
        .filter(|&&w| (w[2] == 0x00 && w[3] == 0x00) || (w[2] == 0xFF && w[3] == 0xFF))
        .count();
    if sign_ext_words * 100 >= words.len() * 35 {
        return None;
    }
    let non_zero_bytes = blk.iter().filter(|&&b| b != 0x00).count();
    let ff_bytes = blk.iter().filter(|&&b| b == 0xFF).count();
    if non_zero_bytes == 0 || ff_bytes * 100 >= non_zero_bytes * 10 {
        return None;
    }

    // Reject 4-byte-periodic record tables (e.g. 4B/8B structs with repeating columns)
    let mut s4_nz_t = 0usize;
    let mut s4_nz_m = 0usize;
    let mut ramp_inc = 0usize;
    for i in 0..(blk.len() - 4) {
        if blk[i] != 0 || blk[i + 4] != 0 {
            s4_nz_t += 1;
            if blk[i] == blk[i + 4] {
                s4_nz_m += 1;
            }
        }
        if blk[i] != 0 && blk[i + 1] == blk[i].wrapping_add(1) {
            ramp_inc += 1;
        }
    }
    if (s4_nz_t >= 32 && s4_nz_m * 100 >= s4_nz_t * 35) || ramp_inc * 100 >= non_zero_bytes * 25 {
        return None;
    }

    // Bit density must satisfy `validate_font_1bpp_slice` (0.08..=0.58)
    let total_bits = blk.len() * 8;
    let set_bits: usize = blk.iter().map(|&b| b.count_ones() as usize).sum();
    let density = set_bits as f64 / total_bits as f64;
    if !(0.10..=0.52).contains(&density) {
        return None;
    }

    for glyph_bytes in [8usize, 16, 12] {
        let num_glyphs = blk.len() / glyph_bytes;
        if num_glyphs < 24 {
            continue;
        }
        let mut row_zeros = [0usize; 16];
        let mut vert_and = 0usize;
        let mut vert_or = 0usize;
        let mut horiz_and = 0usize;
        let mut horiz_bits = 0usize;
        let mut distinct_glyphs: HashSet<&[u8]> = HashSet::new();
        let mut non_empty_glyphs = 0usize;

        for g in 0..num_glyphs {
            let glyph = &blk[g * glyph_bytes..(g + 1) * glyph_bytes];
            if glyph.iter().any(|&b| b != 0) {
                non_empty_glyphs += 1;
                if distinct_glyphs.len() < 64 {
                    distinct_glyphs.insert(glyph);
                }
            }
            for r in 0..glyph_bytes {
                let b = glyph[r];
                if b == 0 {
                    row_zeros[r] += 1;
                }
                horiz_bits += b.count_ones() as usize;
                horiz_and += (b & (b >> 1)).count_ones() as usize;
                if r + 1 < glyph_bytes {
                    let nb = glyph[r + 1];
                    vert_and += (b & nb).count_ones() as usize;
                    vert_or += (b | nb).count_ones() as usize;
                }
            }
        }

        if non_empty_glyphs * 2 < num_glyphs || distinct_glyphs.len() < 16 {
            continue;
        }
        // Consistent blank margin/baseline row + populated interior row
        let has_blank_margin = (0..glyph_bytes).any(|r| row_zeros[r] * 100 >= num_glyphs * 65);
        let has_body_row = (0..glyph_bytes).any(|r| row_zeros[r] * 100 <= num_glyphs * 40);
        if !has_blank_margin || !has_body_row {
            continue;
        }
        let v_overlap = if vert_or > 0 {
            vert_and as f64 / vert_or as f64
        } else {
            0.0
        };
        let h_cont = if horiz_bits > 0 {
            horiz_and as f64 / horiz_bits as f64
        } else {
            0.0
        };
        if v_overlap >= 0.34 && h_cont >= 0.28 {
            return Some(glyph_bytes);
        }
    }

    None
}

/// Scan an unclaimed byte range `[range_start, range_end)` for standalone 1bpp
/// bitmap fonts (`gfx.gba-font-1bpp`).
#[must_use]
pub fn scan_low_entropy_fonts_1bpp_in_range(
    rom: &[u8],
    range_start: usize,
    range_end: usize,
) -> Vec<LowEntropyFont1bpp> {
    let effective_len = rom.len().min(MAX_ROM_SIZE);
    let end = range_end.min(effective_len);
    let start = range_start.max(MIN_LE_SCAN_OFFSET);
    let mut pos = (start.saturating_add(3)) & !3;
    if pos >= end || end - pos < MIN_LE_FONT_1BPP_BYTES {
        return Vec::new();
    }

    let mut out = Vec::new();
    while pos + MIN_LE_FONT_1BPP_BYTES <= end {
        if rom[pos..pos + 4].iter().all(|&b| b == 0xFF) {
            pos += 4;
            continue;
        }
        let Some(glyph_bytes) =
            detect_1bpp_font_glyph_bytes(&rom[pos..pos + LE_FONT_BLOCK_BYTES], effective_len)
        else {
            pos += LE_FONT_SCAN_STEP;
            continue;
        };

        let run_start = pos;
        let mut run_end = pos + LE_FONT_BLOCK_BYTES;
        let mut cursor = run_end;
        while cursor + LE_FONT_BLOCK_BYTES <= end {
            let blk = &rom[cursor..cursor + LE_FONT_BLOCK_BYTES];
            if detect_1bpp_font_glyph_bytes(blk, effective_len) == Some(glyph_bytes) {
                run_end = cursor + LE_FONT_BLOCK_BYTES;
                cursor = run_end;
            } else {
                break;
            }
        }

        let (trim_start, trim_end) =
            trim_padding_aligned(&rom[run_start..run_end], run_start, 8, 128);
        let run_len = (trim_end.saturating_sub(trim_start)) & !7;
        if run_len >= MIN_LE_FONT_1BPP_BYTES {
            let slice = &rom[trim_start..trim_start + run_len];
            let set_bits: usize = slice.iter().map(|&b| b.count_ones() as usize).sum();
            let density = set_bits as f64 / (slice.len() * 8) as f64;
            if (0.08..=0.58).contains(&density)
                && !is_pure_padding_block(slice)
                && !le_region_has_code_signature(slice)
            {
                out.push(LowEntropyFont1bpp {
                    offset: trim_start,
                    size: run_len,
                    glyph_bytes,
                    glyph_count: run_len / glyph_bytes,
                });
                pos = (trim_start + run_len + 3) & !3;
                continue;
            }
        }
        pos = run_end.max(run_start + LE_FONT_SCAN_STEP);
    }

    out
}

// ---------------------------------------------------------------------------
// Scanner 6: Validated Uniform / Repeating 16-bit Screenblock Tilemaps (`gfx.gba-tilemap`)
// ---------------------------------------------------------------------------

/// A discovered validated uniform / repeating 16-bit GBA BG screenblock tilemap (`gfx.gba-tilemap`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UniformTilemapRun {
    /// ROM file offset (2-byte aligned).
    pub offset: usize,
    /// Exact byte length (`>= 512`, multiple of 2).
    pub size: usize,
    /// Dominant repeating 16-bit screenblock entry.
    pub dominant_entry: u16,
    /// Number of 16-bit screenblock entries (`size / 2`).
    pub entry_count: usize,
}

#[inline]
fn is_valid_uniform_tilemap_entry(w: u16, standalone: bool) -> bool {
    if w == 0x0000 || w == 0xFFFF {
        return false;
    }
    let lo = (w & 0xFF) as u8;
    let hi = (w >> 8) as u8;
    // Reject constant-byte fills (0x5A5A, 0xAAAA, 0x8080, 0x2020) and common debug sentinels
    if lo == hi
        || matches!(
            w,
            0xDEAD | 0xBEEF | 0xCAFE | 0xBABE | 0x55AA | 0xAA55 | 0x0FF0 | 0xF00F | 0xFEFF | 0xFFFE
        )
    {
        return false;
    }
    // GBA screenblock u16: bits 0..9 = tile (0..1023), bit 10 = H-flip, bit 11 = V-flip,
    // bits 12..15 = palette bank (0..15). Reject flip bits combined with non-zero palette bank
    // (`hi > 0x0F && (hi & 0x0C) != 0`), which catches bright RGB555 color fills like `0x7FE0`.
    if hi > 0x0F && (hi & 0x0C) != 0 {
        return false;
    }
    if standalone {
        // Reject two-character printable ASCII repeating fills (e.g. "  ", "AB")
        if (0x20..=0x7E).contains(&lo) && (0x20..=0x7E).contains(&hi) {
            return false;
        }
    }
    true
}

/// Scan an unclaimed byte range `[range_start, range_end)` for validated uniform /
/// repeating 16-bit GBA BG screenblock tilemap runs (`gfx.gba-tilemap`).
///
/// Claims repeating 2-byte patterns (`>= 512 B` when `adjacent_start` or `adjacent_end`
/// is directly adjacent to a verified `gfx.gba-tilemap`/`gfx.gba-tiles-*`, OR exact
/// GBA screenblock multiples `>= 1024 B` with `hi <= 0x0F` when standalone).
#[must_use]
pub fn scan_uniform_tilemaps_in_range(
    rom: &[u8],
    range_start: usize,
    range_end: usize,
    adjacent_start: bool,
    adjacent_end: bool,
) -> Vec<UniformTilemapRun> {
    scan_uniform_tilemaps_with_ptrs_in_range(
        rom,
        range_start,
        range_end,
        adjacent_start,
        adjacent_end,
        None,
    )
}

/// Scan an unclaimed byte range `[range_start, range_end)` for validated uniform /
/// repeating 16-bit GBA BG screenblock tilemap runs (`gfx.gba-tilemap`), additionally
/// accepting `>= 256 B` non-ASCII `hi <= 0x0F` runs when directly pointer-anchored.
#[must_use]
pub fn scan_uniform_tilemaps_with_ptrs_in_range(
    rom: &[u8],
    range_start: usize,
    range_end: usize,
    adjacent_start: bool,
    adjacent_end: bool,
    ptr_targets: Option<&HashSet<usize>>,
) -> Vec<UniformTilemapRun> {
    let effective_len = rom.len().min(MAX_ROM_SIZE);
    let end = range_end.min(effective_len);
    let start = range_start.max(MIN_LE_SCAN_OFFSET);
    let mut pos = (start.saturating_add(1)) & !1;
    let has_ptrs = ptr_targets.is_some_and(|p| !p.is_empty());
    let min_req = if adjacent_start || adjacent_end || has_ptrs {
        MIN_UNIFORM_TILEMAP_BYTES
    } else {
        1024
    };
    if pos >= end || end - pos < min_req {
        return Vec::new();
    }

    let mut out = Vec::new();
    while pos + MIN_UNIFORM_TILEMAP_BYTES <= end {
        let pat = u16::from_le_bytes([rom[pos], rom[pos + 1]]);
        if !is_valid_uniform_tilemap_entry(pat, false) {
            pos += 2;
            continue;
        }
        // Quick seed check: next 15 u16s must mostly match `pat` (>= 14/16)
        if pos + 32 > end {
            break;
        }
        let seed_matches = rom[pos..pos + 32]
            .as_chunks::<2>()
            .0
            .iter()
            .filter(|&&p| u16::from_le_bytes(p) == pat)
            .count();
        if seed_matches < 14 {
            pos += 2;
            continue;
        }

        // Extend forward while rolling 32-byte window stays >= 87.5% `pat` (and no 0xFFFF)
        let run_start = pos;
        let mut run_end = pos + 32;
        let mut match_count = seed_matches;
        let mut total_entries = 16usize;
        let mut has_ffff = rom[pos..pos + 32]
            .as_chunks::<2>()
            .0
            .iter()
            .any(|&p| u16::from_le_bytes(p) == 0xFFFF);

        while run_end + 2 <= end && !has_ffff {
            let w = u16::from_le_bytes([rom[run_end], rom[run_end + 1]]);
            if w == 0xFFFF {
                has_ffff = true;
                break;
            }
            if w == pat {
                match_count += 1;
                total_entries += 1;
                run_end += 2;
            } else {
                // Allow sparse non-`pat` screenblock tiles if `pat` resumes within next 8 u16s
                let look_end = (run_end + 16).min(end & !1);
                let ahead_matches = rom[run_end..look_end]
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .filter(|&&p| u16::from_le_bytes(p) == pat)
                    .count();
                if ahead_matches >= 5 {
                    total_entries += 1;
                    run_end += 2;
                } else {
                    break;
                }
            }
        }
        // Trim any trailing non-`pat` entries
        while run_end > run_start + 2
            && u16::from_le_bytes([rom[run_end - 2], rom[run_end - 1]]) != pat
        {
            run_end -= 2;
            total_entries -= 1;
        }

        let run_len = run_end - run_start;
        let near_adj = (adjacent_start && run_start <= start.saturating_add(64))
            || (adjacent_end && run_end.saturating_add(64) >= end);
        let ptr_anchored = ptr_targets.is_some_and(|pt| pt.contains(&run_start))
            && (pat >> 8) <= 0x0F
            && is_valid_uniform_tilemap_entry(pat, true);
        let standalone_screenblock = run_len >= 1024
            && is_valid_uniform_tilemap_entry(pat, true);

        if (((near_adj || ptr_anchored) && run_len >= MIN_UNIFORM_TILEMAP_BYTES)
            || standalone_screenblock)
            && (run_len.is_multiple_of(32) || run_len.is_multiple_of(60))
            && total_entries > 0
            && match_count * 100 >= total_entries * 92
            && !le_region_has_code_signature(&rom[run_start..run_end])
        {
            out.push(UniformTilemapRun {
                offset: run_start,
                size: run_len,
                dominant_entry: pat,
                entry_count: run_len / 2,
            });
            pos = run_end;
            continue;
        }
        pos = run_end.max(run_start + 32);
    }

    out
}

// ---------------------------------------------------------------------------
// Scanner 6b: Adjacency-Validated Solid-Color 4bpp/8bpp Tile Blocks
// ---------------------------------------------------------------------------

/// Pixel format of an adjacency-validated solid-color tile block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SolidTileKind {
    /// Solid-color 4bpp tiles (nibble-same byte `0x11..=0xEE`, exact 32-byte multiple).
    Tiles4bpp,
    /// Solid-color 8bpp tiles / Mode-4 bitmap fill (non-`0x00`/`0xFF`/`0x80`, exact 64-byte multiple).
    Tiles8bpp,
}

/// A discovered adjacency-validated solid-color 4bpp or 8bpp tile block.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SolidColorTileBlock {
    /// ROM file offset (4-byte aligned).
    pub offset: usize,
    /// Exact byte length (`>= 256`, multiple of 32 for 4bpp or 64 for 8bpp).
    pub size: usize,
    /// Constant fill byte value.
    pub fill_byte: u8,
    /// Detected tile format (`Tiles4bpp` or `Tiles8bpp`).
    pub kind: SolidTileKind,
}

/// Scan an unclaimed byte range `[range_start, range_end)` for non-`00`/`FF`
/// solid-color 4bpp or 8bpp tile blocks (`>= 256 B`), ONLY when directly adjacent
/// (within 32 B) to a verified `gfx.gba-tiles-4bpp` or `gfx.gba-tiles-8bpp` entry.
#[must_use]
pub fn scan_solid_color_tile_blocks_in_range(
    rom: &[u8],
    range_start: usize,
    range_end: usize,
    adj_start_4bpp: bool,
    adj_end_4bpp: bool,
    adj_start_8bpp: bool,
    adj_end_8bpp: bool,
) -> Vec<SolidColorTileBlock> {
    if !(adj_start_4bpp || adj_end_4bpp || adj_start_8bpp || adj_end_8bpp) {
        return Vec::new();
    }
    let effective_len = rom.len().min(MAX_ROM_SIZE);
    let end = range_end.min(effective_len);
    let start = range_start.max(MIN_LE_SCAN_OFFSET);
    if start >= end || end - start < MIN_SOLID_TILE_BYTES {
        return Vec::new();
    }

    let mut out = Vec::new();
    let mut pos = start;
    while pos + MIN_SOLID_TILE_BYTES <= end {
        let b = rom[pos];
        if b == 0x00 || b == 0xFF {
            pos += 1;
            continue;
        }
        let mut run_end = pos + 1;
        while run_end < end && rom[run_end] == b {
            run_end += 1;
        }
        let raw_len = run_end - pos;
        if raw_len >= MIN_SOLID_TILE_BYTES {
            let near_start = pos <= start.saturating_add(32);
            let near_end = run_end.saturating_add(32) >= end;
            let sandwiched_4bpp = adj_start_4bpp && adj_end_4bpp;
            let nibble_same = (b & 0x0F) == (b >> 4);
            let is_4bpp = nibble_same
                && ((near_start && adj_start_4bpp) || (near_end && adj_end_4bpp) || sandwiched_4bpp);
            let is_8bpp = b != 0x80
                && (b != 0x20 || (adj_start_8bpp && adj_end_8bpp))
                && ((near_start && adj_start_8bpp) || (near_end && adj_end_8bpp));

            if let Some((kind, align)) = if is_4bpp {
                Some((SolidTileKind::Tiles4bpp, 32usize))
            } else if is_8bpp {
                Some((SolidTileKind::Tiles8bpp, 64usize))
            } else {
                None
            } {
                let emit_start = (pos.saturating_add(3)) & !3;
                let emit_len = (run_end.saturating_sub(emit_start) / align) * align;
                let emit_end = emit_start + emit_len;
                let emitted_touches_8bpp = (emit_start <= start.saturating_add(16) && adj_start_8bpp)
                    || (emit_end.saturating_add(16) >= end && adj_end_8bpp);
                if emit_len >= MIN_SOLID_TILE_BYTES
                    && (kind != SolidTileKind::Tiles8bpp || emitted_touches_8bpp)
                {
                    out.push(SolidColorTileBlock {
                        offset: emit_start,
                        size: emit_len,
                        fill_byte: b,
                        kind,
                    });
                }
            }
        }
        pos = run_end;
    }

    out
}

/// Scan an unclaimed byte range `[range_start, range_end)` for pointer-anchored
/// solid-color non-`00`/`FF` 4bpp (`>= 256 B`, multiple of 32 B, same-nibble byte)
/// and 8bpp (`>= 512 B`, multiple of 64 B, `b != 0x80`) tile blocks.
#[must_use]
pub fn scan_pointer_anchored_solid_tiles_in_range(
    rom: &[u8],
    range_start: usize,
    range_end: usize,
    ptr_targets: &HashSet<usize>,
) -> Vec<SolidColorTileBlock> {
    if ptr_targets.is_empty() {
        return Vec::new();
    }
    let effective_len = rom.len().min(MAX_ROM_SIZE);
    let end = range_end.min(effective_len);
    let start = range_start.max(MIN_LE_SCAN_OFFSET);
    if start >= end || end - start < MIN_SOLID_TILE_BYTES {
        return Vec::new();
    }

    let mut out = Vec::new();
    let mut pos = start;
    while pos + MIN_SOLID_TILE_BYTES <= end {
        let b = rom[pos];
        if b == 0x00 || b == 0xFF {
            pos += 1;
            continue;
        }
        let mut run_end = pos + 1;
        while run_end < end && rom[run_end] == b {
            run_end += 1;
        }
        let emit_start = (pos.saturating_add(3)) & !3;
        let is_anchored = ptr_targets.contains(&pos)
            || ptr_targets.contains(&emit_start)
            || (pos >= 4 && ptr_targets.contains(&(pos & !3)));
        if is_anchored && run_end > emit_start {
            let nibble_same = (b & 0x0F) == (b >> 4);
            let avail = run_end - emit_start;
            if nibble_same && avail >= MIN_SOLID_TILE_BYTES {
                let emit_len = (avail / 32) * 32;
                if emit_len >= MIN_SOLID_TILE_BYTES {
                    out.push(SolidColorTileBlock {
                        offset: emit_start,
                        size: emit_len,
                        fill_byte: b,
                        kind: SolidTileKind::Tiles4bpp,
                    });
                }
            }
            // Note: solid_tiles8 requires direct `gfx.*` tile/VRAM adjacency (handled by
            // `scan_solid_color_tile_blocks_in_range`), never isolated pointer-anchored runs.
        }
        pos = run_end;
    }

    out
}

/// Kind of validated uniform 4-byte repeating table run (`b1b`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Uniform4ByteRunKind {
    /// Uniform `0x08xxxxxx` Wait State 0 ROM pointer table (`rom.pointer-table`).
    PointerTable,
    /// Uniform 32-bit fixed-stride record / sentinel table (`rom.data-table`).
    DataTable,
}

/// A discovered validated uniform 4-byte repeating table run (`b1b`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Uniform4ByteRun {
    /// ROM file offset (4-byte aligned).
    pub offset: usize,
    /// Exact byte length (`>= 256`, multiple of 4).
    pub size: usize,
    /// Repeating 32-bit LE word.
    pub word: u32,
    /// Classified table kind.
    pub kind: Uniform4ByteRunKind,
}

/// Scan an unclaimed byte range `[range_start, range_end)` for validated uniform
/// 4-byte repeating `rom.pointer-table` (`0x08xxxxxx` valid ROM pointers, `>= 256 B`)
/// and uniform 4-byte `rom.data-table` runs (`>= 256 B` when adjacent `<= 64 B` to a
/// table/gfx neighbor or pointer-anchored, or `>= 1024 B` standalone).
#[must_use]
pub fn scan_uniform_4byte_runs_in_range(
    rom: &[u8],
    range_start: usize,
    range_end: usize,
    allow_ptr_tables: bool,
    adj_start_table_or_gfx: bool,
    adj_end_table_or_gfx: bool,
    ptr_targets: &HashSet<usize>,
) -> Vec<Uniform4ByteRun> {
    const MIN_UNIFORM_4B_BYTES: usize = 256;
    let effective_len = rom.len().min(MAX_ROM_SIZE);
    let end = range_end.min(effective_len) & !3;
    let start = (range_start.max(MIN_LE_SCAN_OFFSET).saturating_add(3)) & !3;
    if start >= end || end - start < MIN_UNIFORM_4B_BYTES {
        return Vec::new();
    }

    let min_bus = ROM_BUS_BASE + HEADER_SIZE as u32;
    let max_bus = ROM_BUS_BASE + effective_len as u32;
    let mut out = Vec::new();
    let mut pos = start;

    while pos + MIN_UNIFORM_4B_BYTES <= end {
        let b = [rom[pos], rom[pos + 1], rom[pos + 2], rom[pos + 3]];
        // Skip constant-byte runs (handled by padding / solid-color tile scanners)
        if b[0] == b[1] && b[1] == b[2] && b[2] == b[3] {
            pos += 4;
            continue;
        }
        let w = u32::from_le_bytes(b);
        // Reject common debug/linker fill sentinels and ARM unconditional instructions (`0xE*`)
        if matches!(
            w,
            0xDEAD_BEEF
                | 0xCAFE_BABE
                | 0xBAAD_F00D
                | 0x55AA_55AA
                | 0xAA55_AA55
                | 0xFEED_FACE
                | 0xCDCD_CDCD
                | 0xDDDD_DDDD
        ) || (b[3] >> 4) == 0xE
        {
            pos += 4;
            continue;
        }

        let mut run_end = pos + 4;
        while run_end + 4 <= end
            && rom[run_end] == b[0]
            && rom[run_end + 1] == b[1]
            && rom[run_end + 2] == b[2]
            && rom[run_end + 3] == b[3]
        {
            run_end += 4;
        }
        let run_len = run_end - pos;
        if run_len >= MIN_UNIFORM_4B_BYTES && !le_region_has_code_signature(&rom[pos..run_end]) {
            let is_rom_ptr = allow_ptr_tables && w >= min_bus && w < max_bus;
            if is_rom_ptr {
                out.push(Uniform4ByteRun {
                    offset: pos,
                    size: run_len,
                    word: w,
                    kind: Uniform4ByteRunKind::PointerTable,
                });
            } else {
                let is_two_same_u16 = (w & 0xFFFF) == (w >> 16);
                let is_ascii4 = b.iter().all(|&c| (0x20..=0x7E).contains(&c));
                let near_adj = (adj_start_table_or_gfx && pos <= start.saturating_add(64))
                    || (adj_end_table_or_gfx && run_end.saturating_add(64) >= end);
                let sandwiched_adj = adj_start_table_or_gfx && adj_end_table_or_gfx;
                let is_anchored = ptr_targets.contains(&pos);
                let u16_ok = if is_two_same_u16 {
                    let h = (w & 0xFFFF) as u16;
                    !matches!(
                        h,
                        0x0000 | 0xFFFF | 0x46C0 | 0xBF00 | 0xDEAD | 0xBEEF | 0xCAFE | 0xBABE
                            | 0x55AA | 0xAA55 | 0x0FF0 | 0xF00F | 0xFEFF | 0xFFFE
                    ) && (near_adj || sandwiched_adj)
                        && run_len >= 512
                } else {
                    near_adj || sandwiched_adj || is_anchored || run_len >= 1024
                };
                if !is_ascii4 && u16_ok {
                    out.push(Uniform4ByteRun {
                        offset: pos,
                        size: run_len,
                        word: w,
                        kind: Uniform4ByteRunKind::DataTable,
                    });
                }
            }
        }
        pos = run_end;
    }

    out
}

/// Validate a uniform 4-byte repeating `rom.data-table` slice (`uniform_tbl4_*`):
/// `>= 256 B`, 4-byte aligned, repeating single non-constant-byte 4-byte word,
/// non-ASCII, non-ARM-unconditional, and passing anti-code firewall.
pub fn validate_uniform_4byte_table_slice(slice: &[u8]) -> Result<(), String> {
    if slice.len() < 256 || !slice.len().is_multiple_of(4) {
        return Err(format!(
            "uniform_tbl4 slice {} bytes is not a >= 256-byte 4-byte-aligned table",
            slice.len()
        ));
    }
    let b = [slice[0], slice[1], slice[2], slice[3]];
    if b[0] == b[1] && b[1] == b[2] && b[2] == b[3] {
        return Err("uniform_tbl4 slice is constant-byte padding".to_string());
    }
    if b.iter().all(|&c| (0x20..=0x7E).contains(&c)) {
        return Err("uniform_tbl4 slice is printable ASCII".to_string());
    }
    if (b[3] >> 4) == 0xE {
        return Err("uniform_tbl4 slice resembles ARM unconditional instruction".to_string());
    }
    if !slice.as_chunks::<4>().0.iter().all(|&c| c == b) {
        return Err("uniform_tbl4 slice is not a uniform 4-byte repeating table".to_string());
    }
    if le_region_has_code_signature(slice) {
        return Err("uniform_tbl4 slice contains code signature".to_string());
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Scanner 7: 8-bit & 16-bit 2D Level Metatile / Collision Grids
// ---------------------------------------------------------------------------

/// Kind of 2D level metatile / collision grid detected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MetatileGridKind {
    /// 8-bit 2D level metatile or collision grid (`rom.data-table`).
    Grid8Bit,
    /// 16-bit 2D GBA screenblock / metatile grid (`gfx.gba-tilemap`).
    Grid16BitTilemap,
    /// 16-bit 2D level metatile / collision index grid (`rom.data-table`).
    Grid16BitTable,
}

/// A discovered 8-bit or 16-bit 2D level metatile / collision grid.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetatileGrid2d {
    /// ROM file offset (4-byte aligned).
    pub offset: usize,
    /// Exact byte length (`>= 512`, multiple of 4).
    pub size: usize,
    /// Detected 2D grid row width in cells (bytes for 8-bit, u16s for 16-bit).
    pub width: usize,
    /// Grid representation kind.
    pub kind: MetatileGridKind,
}

const GRID_8BIT_WIDTHS: &[usize] = &[16, 20, 24, 30, 32, 40, 48, 64, 128];
const GRID_16BIT_WIDTHS: &[usize] = &[16, 20, 24, 30, 32, 40, 48, 64];
const GRID_2D_BLOCK_BYTES: usize = 512;
const GRID_2D_SCAN_STEP: usize = 128;

fn byte_stride_match_nz(blk: &[u8], stride: usize) -> f64 {
    if blk.len() <= stride {
        return 0.0;
    }
    let mut tot = 0usize;
    let mut mat = 0usize;
    for i in 0..(blk.len() - stride) {
        let a = blk[i];
        let b = blk[i + stride];
        if a != 0 || b != 0 {
            tot += 1;
            if a == b {
                mat += 1;
            }
        }
    }
    if tot >= 32 {
        mat as f64 / tot as f64
    } else {
        0.0
    }
}

fn u16_stride_match_nz(entries: &[[u8; 2]], stride: usize) -> f64 {
    if entries.len() <= stride {
        return 0.0;
    }
    let mut tot = 0usize;
    let mut mat = 0usize;
    for i in 0..(entries.len() - stride) {
        let a = entries[i];
        let b = entries[i + stride];
        if a != [0, 0] || b != [0, 0] {
            tot += 1;
            if a == b {
                mat += 1;
            }
        }
    }
    if tot >= 24 {
        mat as f64 / tot as f64
    } else {
        0.0
    }
}

fn detect_2d_metatile_grid_block(
    blk: &[u8],
    effective_rom_len: usize,
) -> Option<(usize, MetatileGridKind)> {
    if blk.len() < GRID_2D_BLOCK_BYTES || !blk.len().is_multiple_of(4) {
        return None;
    }
    if is_pure_padding_block(blk)
        || is_repeating_fill_pattern(blk)
        || le_block_has_code_signature(blk)
        || is_ascii_text_block(blk)
        || is_utf16le_ascii_text(blk)
        || has_rom_pointer_cluster(blk, effective_rom_len)
        || looks_like_pcm8_block(blk)
    {
        return None;
    }
    let h = shannon_entropy(blk);
    if !(1.00..=5.50).contains(&h) {
        return None;
    }
    // Reject blocks straddling a constant non-zero fill boundary (e.g. >= 65% single non-zero byte
    // or a contiguous >= 128 B run of any single non-zero byte like 0x5A).
    let mut nz_counts = [0usize; 256];
    let mut max_nz = 0usize;
    let mut run_byte = 0u8;
    let mut run_len = 0usize;
    for &b in blk {
        if b != 0 {
            let c = &mut nz_counts[b as usize];
            *c += 1;
            if *c > max_nz {
                max_nz = *c;
            }
            if b == run_byte {
                run_len += 1;
                if run_len >= 128 {
                    return None;
                }
            } else {
                run_byte = b;
                run_len = 1;
            }
        } else {
            run_byte = 0;
            run_len = 0;
        }
    }
    if max_nz * 100 >= blk.len() * 65 {
        return None;
    }

    // Check 16-bit 2D metatile grids first (when odd bytes are bounded / structured)
    let entries = blk.as_chunks::<2>().0;
    let mut distinct_u16: HashSet<u16> = HashSet::new();
    let mut nz_u16 = 0usize;
    let mut hi_le_0f = 0usize;
    let mut ffff_u16 = 0usize;
    let mut flip_nz = 0usize;
    let mut pal_nz = [0usize; 16];
    for &p in entries {
        let w = u16::from_le_bytes(p);
        if w == 0xFFFF {
            ffff_u16 += 1;
        }
        if w != 0 {
            nz_u16 += 1;
            pal_nz[(w >> 12) as usize] += 1;
            if (w & 0x0C00) != 0 {
                flip_nz += 1;
            }
        }
        if p[1] <= 0x0F {
            hi_le_0f += 1;
        }
        if distinct_u16.len() < 170 {
            distinct_u16.insert(w);
        }
    }
    if (4..=160).contains(&distinct_u16.len())
        && nz_u16 * 100 >= entries.len() * 15
        && ffff_u16 * 100 < entries.len() * 5
        && u16_stride_match_nz(entries, 1) >= 0.15
    {
        let r_s2 = u16_stride_match_nz(entries, 2);
        let r_s4 = u16_stride_match_nz(entries, 4);
        let mut best16: Option<(usize, f64)> = None;
        for &w in GRID_16BIT_WIDTHS {
            if entries.len() < w * 4 {
                continue;
            }
            let r_w = u16_stride_match_nz(entries, w);
            if r_w < 0.35 {
                continue;
            }
            let r_wm1 = u16_stride_match_nz(entries, w - 1);
            let r_wp1 = u16_stride_match_nz(entries, w + 1);
            if r_w >= r_wm1 + 0.08
                && r_w >= r_wp1 + 0.08
                && r_w >= r_s2 + 0.06
                && r_w >= r_s4 + 0.06
            {
                let peak = r_w - r_wm1.max(r_wp1);
                if best16.is_none_or(|(_, bp)| peak > bp) {
                    best16 = Some((w, peak));
                }
            }
        }
        if let Some((w, _)) = best16 {
            pal_nz.sort_unstable();
            let top2 = pal_nz[15] + pal_nz[14];
            let is_gba_tm = (hi_le_0f * 100 >= entries.len() * 90
                || (top2 * 100 >= nz_u16 * 90 && flip_nz * 100 <= nz_u16 * 40))
                && ffff_u16 == 0;
            let kind = if is_gba_tm {
                MetatileGridKind::Grid16BitTilemap
            } else {
                MetatileGridKind::Grid16BitTable
            };
            return Some((w, kind));
        }
    }

    // Check 8-bit 2D metatile / collision grids
    let odd_zero = blk.iter().skip(1).step_by(2).filter(|&&b| b == 0x00).count();
    let even_zero = blk.iter().step_by(2).filter(|&&b| b == 0x00).count();
    if odd_zero * 100 >= (blk.len() / 2) * 85 && odd_zero > even_zero + blk.len() / 8 {
        return None;
    }
    let mut seen = [false; 256];
    let mut distinct = 0usize;
    let mut nz = 0usize;
    for &b in blk {
        if !seen[b as usize] {
            seen[b as usize] = true;
            distinct += 1;
        }
        if b != 0 {
            nz += 1;
        }
    }
    if !(4..=64).contains(&distinct)
        || nz * 100 < blk.len() * 15
        || byte_stride_match_nz(blk, 1) < 0.15
    {
        return None;
    }

    let r_s4 = byte_stride_match_nz(blk, 4);
    let r_s8 = byte_stride_match_nz(blk, 8);
    let mut best8: Option<(usize, f64)> = None;
    for &w in GRID_8BIT_WIDTHS {
        if blk.len() < w * 4 {
            continue;
        }
        let r_w = byte_stride_match_nz(blk, w);
        if r_w < 0.35 {
            continue;
        }
        let r_wm1 = byte_stride_match_nz(blk, w - 1);
        let r_wp1 = byte_stride_match_nz(blk, w + 1);
        if r_w >= r_wm1 + 0.08
            && r_w >= r_wp1 + 0.08
            && r_w >= r_s4 + 0.06
            && r_w >= r_s8 + 0.06
        {
            let peak = r_w - r_wm1.max(r_wp1);
            if best8.is_none_or(|(_, bp)| peak > bp) {
                best8 = Some((w, peak));
            }
        }
    }
    best8.map(|(w, _)| (w, MetatileGridKind::Grid8Bit))
}

/// Scan an unclaimed byte range `[range_start, range_end)` for 8-bit and 16-bit
/// 2D level metatile / collision grids (`rom.data-table` / `gfx.gba-tilemap`).
#[must_use]
pub fn scan_2d_metatile_grids_in_range(
    rom: &[u8],
    range_start: usize,
    range_end: usize,
) -> Vec<MetatileGrid2d> {
    let effective_len = rom.len().min(MAX_ROM_SIZE);
    let end = range_end.min(effective_len);
    let start = range_start.max(MIN_LE_SCAN_OFFSET);
    let mut pos = (start.saturating_add(3)) & !3;
    if pos >= end || end - pos < MIN_METATILE_GRID_2D_BYTES {
        return Vec::new();
    }

    let mut out = Vec::new();
    while pos + GRID_2D_BLOCK_BYTES <= end {
        if rom[pos..pos + 4].iter().all(|&b| b == 0xFF) {
            pos += 4;
            continue;
        }
        // Use a 1024 B probe when available (so widths 64/128 have >= 4 rows), else 512 B
        let probe_len = if pos + 1024 <= end {
            1024
        } else {
            GRID_2D_BLOCK_BYTES
        };
        let Some((width, kind)) =
            detect_2d_metatile_grid_block(&rom[pos..pos + probe_len], effective_len)
        else {
            pos += GRID_2D_SCAN_STEP;
            continue;
        };

        let run_start = pos;
        let mut run_end = pos + probe_len;
        let mut cursor = run_end;
        let ext_len = probe_len;
        while cursor + ext_len <= end {
            let blk = &rom[cursor..cursor + ext_len];
            if let Some((w2, k2)) = detect_2d_metatile_grid_block(blk, effective_len) {
                if w2 == width && k2 == kind {
                    run_end = cursor + ext_len;
                    cursor = run_end;
                    continue;
                }
            }
            break;
        }

        let (trim_start, trim_end) =
            trim_padding_aligned(&rom[run_start..run_end], run_start, 4, 128);
        let run_len = (trim_end.saturating_sub(trim_start)) & !3;
        if run_len >= MIN_METATILE_GRID_2D_BYTES {
            let slice = &rom[trim_start..trim_start + run_len];
            if !is_pure_padding_block(slice)
                && !is_repeating_fill_pattern(slice)
                && !has_large_interior_pad_run(slice, MAX_INTERIOR_PAD_RUN)
                && !le_region_has_code_signature(slice)
            {
                out.push(MetatileGrid2d {
                    offset: trim_start,
                    size: run_len,
                    width,
                    kind,
                });
                pos = (trim_start + run_len + 3) & !3;
                continue;
            }
        }
        pos = run_end.max(run_start + GRID_2D_SCAN_STEP);
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wrap_in_rom(payload: &[u8]) -> (Vec<u8>, usize) {
        let mut rom = vec![0xFFu8; 0x1000 + payload.len() + 0x1000];
        let off = 0x1000;
        rom[off..off + payload.len()].copy_from_slice(payload);
        (rom, off)
    }

    #[test]
    fn detects_sparse_low_entropy_tilemap() {
        // 32x32 GBA screenblock (2048 B) with ~82% empty 0x0000 tiles and coherent HUD/border columns
        let mut map = vec![0u8; 2048];
        for row in 0..32 {
            for col in 2..8 {
                let idx = row * 32 + col;
                let tile: u16 = 0x1001 + (col % 3) as u16;
                map[idx * 2..idx * 2 + 2].copy_from_slice(&tile.to_le_bytes());
            }
        }
        let (rom, off) = wrap_in_rom(&map);
        let hits = scan_low_entropy_tilemaps_in_range(&rom, off, off + map.len());
        assert!(!hits.is_empty(), "should detect sparse GBA tilemap");
        assert!(hits[0].size >= 1024);
    }

    #[test]
    fn detects_pointer_bearing_struct_table() {
        // 64 records of 16 bytes with a ROM pointer + WRAM pointer + small flags
        let mut tbl = Vec::with_capacity(64 * 16);
        for i in 0u32..64 {
            let rom_ptr = ROM_BUS_BASE + 0x0200 + i * 0x20;
            let wram_ptr = EWRAM_BUS_START + i * 0x10;
            tbl.extend_from_slice(&rom_ptr.to_le_bytes());
            tbl.extend_from_slice(&wram_ptr.to_le_bytes());
            tbl.extend_from_slice(&(i as u16).to_le_bytes());
            tbl.extend_from_slice(&[0x01, 0x00, 0x00, 0x00, 0x04, 0x00]);
        }
        let (rom, off) = wrap_in_rom(&tbl);
        let hits = scan_low_entropy_data_tables_in_range(&rom, off, off + tbl.len());
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].stride, 16);
        assert_eq!(hits[0].kind, LowEntropyTableKind::PointerStruct);
    }

    #[test]
    fn detects_low_entropy_fixed_stride_records() {
        // 128 records of 16 bytes (2048 B) with low entropy (like BSWE)
        let mut tbl = Vec::with_capacity(128 * 16);
        for i in 0u16..128 {
            tbl.extend_from_slice(&i.wrapping_mul(7).to_le_bytes());
            tbl.extend_from_slice(&[0x04, 0x01]);
            tbl.extend_from_slice(&((i % 16) * 8).to_le_bytes());
            tbl.extend_from_slice(&[0x18, 0x00, 0x00, 0x00, 0x00, 0x00, 0x03, 0x10]);
            tbl.extend_from_slice(&(0x40 + (i % 32)).to_le_bytes());
        }
        let (rom, off) = wrap_in_rom(&tbl);
        let hits = scan_low_entropy_data_tables_in_range(&rom, off, off + tbl.len());
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].stride, 16);
        assert_eq!(hits[0].kind, LowEntropyTableKind::LowEntropyRecords);
    }

    #[test]
    fn detects_sparse_4bpp_and_8bpp_tilesets_at_4byte_alignment() {
        // Sparse 4bpp tileset starting at 4-byte-aligned (non-32B-aligned) offset
        let mut t4 = Vec::with_capacity(64 * 32);
        for t in 0..64 {
            if t % 3 == 0 {
                t4.extend_from_slice(&[0u8; 32]);
            } else {
                let c = ((t % 5) + 1) as u8;
                let fill = (c << 4) | c;
                for r in 0..8 {
                    let row = if r == 0 || r == 7 {
                        [0x00, fill, fill, 0x00]
                    } else {
                        [c << 4, fill, fill, c]
                    };
                    t4.extend_from_slice(&row);
                }
            }
        }
        let mut rom = vec![0xFFu8; 0x1004 + t4.len() + 0x1000];
        rom[0x1004..0x1004 + t4.len()].copy_from_slice(&t4);
        let hits4 = scan_low_entropy_tiles_4bpp_in_range(&rom, 0x1004, 0x1004 + t4.len());
        assert!(!hits4.is_empty(), "should detect sparse 4bpp tileset");

        // Low-color 8bpp tileset starting at 16-byte-aligned (non-64B-aligned) offset
        let mut t8 = Vec::with_capacity(64 * 64);
        for t in 0..64 {
            let c1 = 0x80u8 + (t % 5) as u8;
            let c2 = 0x85u8 + (t % 3) as u8;
            for r in 0..8 {
                let row = if r < 4 {
                    [0, c1, c1, c1, c1, c1, c1, 0]
                } else {
                    [0, c2, c2, c2, c2, c2, c2, 0]
                };
                t8.extend_from_slice(&row);
            }
        }
        let mut rom8 = vec![0xFFu8; 0x1010 + t8.len() + 0x1000];
        rom8[0x1010..0x1010 + t8.len()].copy_from_slice(&t8);
        let hits8 = scan_low_entropy_tiles_8bpp_in_range(&rom8, 0x1010, 0x1010 + t8.len());
        assert!(!hits8.is_empty(), "should detect low-color 8bpp tileset");
    }

    #[test]
    fn detects_standalone_1bpp_font() {
        // 128 8x8 1bpp glyphs with blank row 7, high-bit pixels, and connected strokes
        let mut font = Vec::with_capacity(128 * 8);
        for g in 0..128u8 {
            let pat1 = 0b1111_0000u8 ^ ((g & 3) << 1);
            let pat2 = 0b1100_1100u8 ^ ((g & 6) << 1);
            let pat3 = 0b1111_1100u8 ^ (g & 0x18);
            font.extend_from_slice(&[pat1, pat2, pat2, pat3, pat2, pat2, pat1, 0x00]);
        }
        let (rom, off) = wrap_in_rom(&font);
        let hits = scan_low_entropy_fonts_1bpp_in_range(&rom, off, off + font.len());
        assert!(!hits.is_empty(), "should detect 1bpp bitmap font");
        assert_eq!(hits[0].glyph_bytes, 8);
    }

    #[test]
    fn rejects_padding_and_thumb_arm_code() {
        // Pure zero & 0xFF padding
        let zeros = vec![0x00u8; 8192];
        let (rom_z, off_z) = wrap_in_rom(&zeros);
        assert!(scan_low_entropy_data_tables_in_range(&rom_z, off_z, off_z + 8192).is_empty());
        assert!(scan_low_entropy_tilemaps_in_range(&rom_z, off_z, off_z + 8192).is_empty());
        assert!(scan_low_entropy_tiles_8bpp_in_range(&rom_z, off_z, off_z + 8192).is_empty());
        assert!(scan_low_entropy_tiles_4bpp_in_range(&rom_z, off_z, off_z + 8192).is_empty());
        assert!(scan_low_entropy_fonts_1bpp_in_range(&rom_z, off_z, off_z + 8192).is_empty());

        // Thumb16 code block (PUSH {r4-r7, lr} ... POP {r4-r7, pc})
        let mut thumb = Vec::new();
        for _ in 0..128 {
            thumb.extend_from_slice(&0xB5F0u16.to_le_bytes()); // PUSH {r4-r7, lr}
            thumb.extend_from_slice(&0x1C04u16.to_le_bytes()); // MOV r4, r0
            thumb.extend_from_slice(&0x2000u16.to_le_bytes()); // MOV r0, #0
            thumb.extend_from_slice(&0x2100u16.to_le_bytes()); // MOV r1, #0
            thumb.extend_from_slice(&0xBDF0u16.to_le_bytes()); // POP {r4-r7, pc}
            thumb.extend_from_slice(&0x46C0u16.to_le_bytes()); // NOP
            thumb.extend_from_slice(&0x0000u16.to_le_bytes());
            thumb.extend_from_slice(&0x0000u16.to_le_bytes());
        }
        let (rom_c, off_c) = wrap_in_rom(&thumb);
        assert!(scan_low_entropy_data_tables_in_range(&rom_c, off_c, off_c + thumb.len()).is_empty());
        assert!(scan_low_entropy_tilemaps_in_range(&rom_c, off_c, off_c + thumb.len()).is_empty());
        assert!(scan_low_entropy_tiles_8bpp_in_range(&rom_c, off_c, off_c + thumb.len()).is_empty());
        assert!(scan_low_entropy_tiles_4bpp_in_range(&rom_c, off_c, off_c + thumb.len()).is_empty());
        assert!(scan_low_entropy_fonts_1bpp_in_range(&rom_c, off_c, off_c + thumb.len()).is_empty());
    }

    #[test]
    fn detects_two_color_4bpp_font_and_nonzero_bg_4bpp_tiles() {
        // 2-color 4bpp font ({0, 1}, like AOGE bitmap font glyphs)
        let mut font4 = Vec::with_capacity(32 * 32);
        for t in 0..32u8 {
            let col0 = if t % 2 == 0 { 0x10 } else { 0x01 };
            let col2 = if t % 3 == 0 { 0x11 } else { 0x10 };
            for r in 0..8 {
                let row = if r == 0 || r == 5 {
                    [0x11, 0x11, 0x11, 0x01]
                } else if r == 7 {
                    [0x00, 0x00, 0x00, 0x00]
                } else {
                    [col0, 0x10, col2, 0x01]
                };
                font4.extend_from_slice(&row);
            }
        }
        let (rom_f, off_f) = wrap_in_rom(&font4);
        let hits_f = scan_low_entropy_tiles_4bpp_in_range(&rom_f, off_f, off_f + font4.len());
        assert!(!hits_f.is_empty(), "should detect 2-color 4bpp font");

        // Non-zero-background 4bpp tiles (bg nibble = 7 -> 0x77, fg = 0xA, like A84E)
        let mut nz4 = Vec::with_capacity(32 * 32);
        for t in 0..32u8 {
            for r in 0..8 {
                let row = if r == 0 || r == 7 {
                    [0x77, 0x77, 0x77, 0x77]
                } else if t % 2 == 0 {
                    [0x77, 0xA7, 0xAA, 0x77]
                } else {
                    [0x7A, 0xAA, 0xA7, 0x77]
                };
                nz4.extend_from_slice(&row);
            }
        }
        let (rom_nz, off_nz) = wrap_in_rom(&nz4);
        let hits_nz = scan_low_entropy_tiles_4bpp_in_range(&rom_nz, off_nz, off_nz + nz4.len());
        assert!(!hits_nz.is_empty(), "should detect non-zero-background 4bpp tiles");
    }

    #[test]
    fn detects_2byte_aligned_pointer_structs_and_local_forward_dual_ptr() {
        // 10-byte records with a 2-byte-aligned ROM pointer at col +2 (like BFBP)
        let mut tbl2 = Vec::with_capacity(64 * 10);
        for i in 0u32..64 {
            tbl2.extend_from_slice(&0x0818u16.to_le_bytes());
            let ptr = ROM_BUS_BASE + 0x0200 + i * 0x10;
            tbl2.extend_from_slice(&ptr.to_le_bytes());
            tbl2.extend_from_slice(&[0x00, 0x10, 0x01, 0x06]);
        }
        let (rom2, off2) = wrap_in_rom(&tbl2);
        let hits2 = scan_low_entropy_pointer_tables_in_range(&rom2, off2, off2 + tbl2.len());
        assert!(!hits2.is_empty(), "should detect 2-byte-aligned pointer struct table");
        assert_eq!(hits2[0].size % 4, 0, "emitted table size must be 4-byte multiple");

        // 12-byte dual-pointer structs whose targets lie right after the table (within +16 KiB, like AVSE)
        let mut tbl12 = Vec::with_capacity(48 * 12);
        for i in 0u32..48 {
            let p1 = ROM_BUS_BASE + 0x1000 + 0x0400 + i * 16;
            let p2 = ROM_BUS_BASE + 0x1000 + 0x0800 + i * 16;
            tbl12.extend_from_slice(&p1.to_le_bytes());
            tbl12.extend_from_slice(&p2.to_le_bytes());
            tbl12.extend_from_slice(&i.to_le_bytes());
        }
        let (rom12, off12) = wrap_in_rom(&tbl12);
        let hits12 = scan_low_entropy_pointer_tables_in_range(&rom12, off12, off12 + tbl12.len());
        assert!(!hits12.is_empty(), "should detect 12B local-forward dual-ptr struct table");
        assert_eq!(hits12[0].stride, 12);
    }

    #[test]
    fn detects_descending_flipped_tilemap_and_16bit_smooth_lut() {
        // Horizontally-flipped descending GBA screenblock (`f004 ef04 ee04...`, like ALIE)
        let mut tm = Vec::with_capacity(1024);
        for i in 0u16..512 {
            let tile = 0x0400 | (0x02F0u16.wrapping_sub(i) & 0x03FF);
            tm.extend_from_slice(&tile.to_le_bytes());
        }
        let (rom_tm, off_tm) = wrap_in_rom(&tm);
        let hits_tm = scan_low_entropy_tilemaps_in_range(&rom_tm, off_tm, off_tm + tm.len());
        assert!(!hits_tm.is_empty(), "should detect descending H-flipped GBA tilemap");

        // 16-bit LE ascending small-int LUT (`0c00 0c00 0e00 0e00...`, like ALIE)
        let mut lut = Vec::with_capacity(512);
        for i in 0u16..256 {
            let v = 0x000C + (i / 2) * 2;
            lut.extend_from_slice(&v.to_le_bytes());
        }
        let (rom_l, off_l) = wrap_in_rom(&lut);
        let hits_l = scan_low_entropy_record_and_lut_tables_in_range(&rom_l, off_l, off_l + lut.len());
        assert!(!hits_l.is_empty(), "should detect 16-bit LE monotone smooth LUT");
    }

    #[test]
    fn rejects_unrolled_arm32_blitter_at_block_boundary() {
        // 128 B of unrolled ARM32 LDRB/STRB blitter (`0xE4DB9001`, `0xE4CA9002`) followed by 896 B of 8bpp tiles
        let mut mixed = Vec::with_capacity(1024);
        for _ in 0..16 {
            mixed.extend_from_slice(&0xE4DB_9001u32.to_le_bytes());
            mixed.extend_from_slice(&0xE4CA_9002u32.to_le_bytes());
        }
        while mixed.len() < 1024 {
            mixed.extend_from_slice(&[0x00, 0x48, 0x48, 0x48, 0x48, 0x48, 0x48, 0x00]);
        }
        assert!(le_block_has_code_signature(&mixed));
    }

    #[test]
    fn detects_uniform_tilemaps_and_rejects_debug_sentinels() {
        // Adjacency-validated 512 B uniform palette-2 tilemap (0x2001)
        let mut adj_tm = Vec::with_capacity(512);
        for _ in 0..256 {
            adj_tm.extend_from_slice(&0x2001u16.to_le_bytes());
        }
        let (rom_a, off_a) = wrap_in_rom(&adj_tm);
        let hits_adj =
            scan_uniform_tilemaps_in_range(&rom_a, off_a, off_a + adj_tm.len(), true, false);
        assert_eq!(hits_adj.len(), 1);
        assert_eq!(hits_adj[0].dominant_entry, 0x2001);
        assert_eq!(hits_adj[0].size, 512);
        // Without adjacency, 512 B pal-2 run must NOT be claimed
        assert!(
            scan_uniform_tilemaps_in_range(&rom_a, off_a, off_a + adj_tm.len(), false, false)
                .is_empty()
        );

        // Standalone 1200 B (30x20) GBA pal-0 screenblock tilemap (0x001D)
        let mut screen = Vec::with_capacity(1200);
        for _ in 0..600 {
            screen.extend_from_slice(&0x001Du16.to_le_bytes());
        }
        let (rom_s, off_s) = wrap_in_rom(&screen);
        let hits_s =
            scan_uniform_tilemaps_in_range(&rom_s, off_s, off_s + screen.len(), false, false);
        assert_eq!(hits_s.len(), 1);
        assert_eq!(hits_s[0].size, 1200);

        // Debug sentinel 0xDEAD / constant-byte 0x5A5A must always be rejected
        let mut dbg = Vec::with_capacity(2048);
        for _ in 0..1024 {
            dbg.extend_from_slice(&0xDEADu16.to_le_bytes());
        }
        let (rom_d, off_d) = wrap_in_rom(&dbg);
        assert!(
            scan_uniform_tilemaps_in_range(&rom_d, off_d, off_d + dbg.len(), true, true).is_empty()
        );
    }

    #[test]
    fn detects_2d_metatile_grids_and_rejects_unrolled_thumb() {
        // 32x32 8-bit level metatile/collision grid (1024 B) with walls, rooms, and horizontal platforms
        let mut grid = vec![0u8; 32 * 32];
        for r in 0..32 {
            for c in 0..32 {
                grid[r * 32 + c] = if c <= 1 || c >= 30 {
                    1
                } else if r >= 24 {
                    6 + ((c / 4) as u8 % 3)
                } else if (c / 4) % 3 == 1 {
                    2 + ((c / 4) as u8 % 4)
                } else if (c / 3) % 5 == 2 {
                    9
                } else {
                    0
                };
            }
        }
        let (rom_g, off_g) = wrap_in_rom(&grid);
        let hits = scan_2d_metatile_grids_in_range(&rom_g, off_g, off_g + grid.len());
        assert!(!hits.is_empty(), "should detect 32-byte-row 2D metatile grid");
        let row_bytes = if hits[0].kind == MetatileGridKind::Grid8Bit {
            hits[0].width
        } else {
            hits[0].width * 2
        };
        assert_eq!(row_bytes, 32);

        // Unrolled Thumb-16 loop body (no PUSH/POP/BX/BL) must be rejected
        let pattern: [u16; 16] = [
            0x4661, 0x680F, 0x0100, 0x19C0, 0x7980, 0x1C3D, 0x2840, 0xD017,
            0x0E18, 0x0100, 0x1940, 0x7980, 0x0040, 0x4468, 0x4680, 0x8008,
        ];
        let mut thumb = Vec::with_capacity(512);
        for _ in 0..16 {
            for &hw in &pattern {
                thumb.extend_from_slice(&hw.to_le_bytes());
            }
        }
        assert!(le_block_has_code_signature(&thumb));
    }

    #[test]
    fn detects_standalone_pal_n_uniform_tilemaps_and_adjacent_solid_tiles() {
        // Standalone 1200 B uniform screenblock tilemap with palette bank 6 (`0x6102`, flip=0)
        let mut screen = Vec::with_capacity(1200);
        for _ in 0..600 {
            screen.extend_from_slice(&0x6102u16.to_le_bytes());
        }
        let (rom_s, off_s) = wrap_in_rom(&screen);
        let hits_s =
            scan_uniform_tilemaps_in_range(&rom_s, off_s, off_s + screen.len(), false, false);
        assert_eq!(hits_s.len(), 1);
        assert_eq!(hits_s[0].size, 1200);

        // Printable ASCII pair ("AB" = 0x4241) must be rejected on standalone runs
        let mut asc = Vec::with_capacity(1200);
        for _ in 0..600 {
            asc.extend_from_slice(b"AB");
        }
        let (rom_a, off_a) = wrap_in_rom(&asc);
        assert!(
            scan_uniform_tilemaps_in_range(&rom_a, off_a, off_a + asc.len(), false, false)
                .is_empty()
        );

        // Adjacency-validated solid-color 4bpp tile block (512 B of 0xEE)
        let solid4 = vec![0xEEu8; 512];
        let (rom_4, off_4) = wrap_in_rom(&solid4);
        // Rejected when NOT adjacent to a verified tileset
        assert!(
            scan_solid_color_tile_blocks_in_range(
                &rom_4, off_4, off_4 + 512, false, false, false, false
            )
            .is_empty()
        );
        // Accepted when directly adjacent to verified gfx.gba-tiles-4bpp
        let h4 = scan_solid_color_tile_blocks_in_range(
            &rom_4, off_4, off_4 + 512, true, false, false, false,
        );
        assert_eq!(h4.len(), 1);
        assert_eq!(h4[0].kind, SolidTileKind::Tiles4bpp);
        assert_eq!(h4[0].size, 512);

        // Adjacency-validated solid-color 8bpp tile block (512 B of 0x01), while 0x80 is rejected
        let solid8 = vec![0x01u8; 512];
        let (rom_8, off_8) = wrap_in_rom(&solid8);
        let h8 = scan_solid_color_tile_blocks_in_range(
            &rom_8, off_8, off_8 + 512, false, false, false, true,
        );
        assert_eq!(h8.len(), 1);
        assert_eq!(h8[0].kind, SolidTileKind::Tiles8bpp);
        assert_eq!(h8[0].size, 512);

        let sil = vec![0x80u8; 512];
        let (rom_sil, off_sil) = wrap_in_rom(&sil);
        assert!(
            scan_solid_color_tile_blocks_in_range(
                &rom_sil, off_sil, off_sil + 512, true, true, true, true
            )
            .is_empty()
        );
    }

    #[test]
    fn wave_y1_uniform_odd_rom_ptr_and_rgb555_tm_and_isolated_solid_tiles8() {
        // 1. Repeated valid odd Thumb ROM pointer (`0x08018629`, AA2E-like) emits PointerTable
        let mut ptr_blob = Vec::with_capacity(416);
        for _ in 0..104 {
            ptr_blob.extend_from_slice(&0x0800_1201u32.to_le_bytes());
        }
        let (rom_p, off_p) = wrap_in_rom(&ptr_blob);
        let empty_ptrs = HashSet::new();
        let runs = scan_uniform_4byte_runs_in_range(
            &rom_p,
            off_p,
            off_p + ptr_blob.len(),
            true,
            false,
            false,
            &empty_ptrs,
        );
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].kind, Uniform4ByteRunKind::PointerTable);

        // 2. Odd-length 316 B `0x7FE0` RGB555 fill (AA7E-like) rejected as uniform_tm
        let mut rgb555 = Vec::with_capacity(316);
        for _ in 0..158 {
            rgb555.extend_from_slice(&0x7FE0u16.to_le_bytes());
        }
        let (rom_r, off_r) = wrap_in_rom(&rgb555);
        assert!(
            scan_uniform_tilemaps_in_range(&rom_r, off_r, off_r + rgb555.len(), true, false)
                .is_empty()
        );

        // 3. Isolated pointer-anchored solid `0x03` (FNMJ-like) must NOT emit solid_tiles8
        let solid03 = vec![0x03u8; 832];
        let (rom_s, off_s) = wrap_in_rom(&solid03);
        let mut ptrs = HashSet::new();
        ptrs.insert(off_s);
        assert!(
            scan_pointer_anchored_solid_tiles_in_range(&rom_s, off_s, off_s + solid03.len(), &ptrs)
                .is_empty()
        );
    }

    #[test]
    fn codex_c2_rejects_thumb_switch_stubs_and_tail_code_in_le_table() {
        // 1. Switch jump table + inline Thumb ldr[pc]/ldr/b + literal-pool stubs (BF8E-like)
        let mut bf8e = Vec::with_capacity(256);
        for i in 0..16u32 {
            bf8e.extend_from_slice(&(0x0800_6600u32 + i * 16).to_le_bytes());
        }
        let stub: [u16; 8] = [0x4801, 0x6801, 0x4C01, 0xE1B8, 0x51EC, 0x080D, 0xF1AC, 0xFFFF];
        for _ in 0..12 {
            for hw in stub {
                bf8e.extend_from_slice(&hw.to_le_bytes());
            }
        }
        assert!(le_region_has_code_signature(&bf8e));

        // 2. Jump table + tail Thumb lsls/asrs/ldr[pc]/bl/cmp+bcc code (AWOE-like)
        let mut awoe = Vec::with_capacity(1024);
        for _ in 0..221 {
            awoe.extend_from_slice(&0x0800_8E82u32.to_le_bytes());
        }
        let awoe_tail: [u16; 70] = [
            0x0420, 0x1400, 0x0429, 0x1409, 0x041A, 0x4B03, 0x18D2, 0x1412,
            0xF7FE, 0xFAAC, 0xE1EF, 0x0000, 0x0000, 0xFFED, 0x0420, 0x1400,
            0x0429, 0x1409, 0x041A, 0x4B03, 0x18D2, 0x1412, 0xF7FA, 0xFDA6,
            0xE1E1, 0x0000, 0x0000, 0xFFE9, 0x4804, 0x6800, 0x2800, 0xD000,
            0xE1D9, 0x4903, 0x8E88, 0x3001, 0x8688, 0xE1D4, 0x4238, 0x0200,
            0xB0D0, 0x0200, 0x480F, 0x2100, 0x5E40, 0x2802, 0xDC00, 0xE1CA,
            0x0418, 0x4B0D, 0x18C0, 0x0C03, 0x480A, 0x2100, 0x5E40, 0x2801,
            0xDC00, 0xE1C0, 0x0418, 0x4B08, 0x18C0, 0x0C03, 0x0421, 0x1409,
            0x042A, 0x1412, 0x041B, 0x4805, 0x181B, 0x141B,
        ];
        for hw in awoe_tail {
            awoe.extend_from_slice(&hw.to_le_bytes());
        }
        assert_eq!(awoe.len(), 1024);
        assert!(le_region_has_code_signature(&awoe));
    }
}
