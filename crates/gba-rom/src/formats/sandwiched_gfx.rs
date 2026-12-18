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
use crate::formats::sorted_ptr_slicer::{
    target_has_code_prologue, validate_font_1bpp_slice, MIN_FONT_1BPP_BYTES,
};
use crate::{HEADER_SIZE, MAX_ROM_SIZE, ROM_BUS_BASE};

/// Minimum ROM offset scanned (skips GBA header, CRT0, and boot vectors).
pub const MIN_SANDWICHED_SCAN_OFFSET: usize = 0x1000;

/// Minimum gap size considered by the sandwiched graphics scanner (32 B for palettes, 64 B for tiles/tilemaps).
pub const MIN_SANDWICHED_GAP_BYTES: usize = 32;

/// Maximum gap size for same-type sandwiched graphics bridging (64 KiB).
pub const MAX_SAME_TYPE_BRIDGE_BYTES: usize = 64 * 1024;

/// Maximum gap size for double-sided mixed/palette sandwiched graphics probing (32 KiB).
pub const MAX_PALETTE_SANDWICH_BYTES: usize = 32 * 1024;

/// Maximum gap size for single-neighbor same-type graphics extension (16 KiB).
pub const MAX_SINGLE_NEIGHBOR_BYTES: usize = 16 * 1024;

/// Maximum gap size for single-neighbor cross-type graphics extension (8 KiB).
pub const MAX_SINGLE_CROSS_TYPE_BYTES: usize = 8 * 1024;

/// Maximum gap size eligible for bounded edge-anchored contiguous growth (`<= 8 KiB` from the
/// graphics-adjacent edge only, never scanning the interior of large dark gaps).
pub const MAX_EDGE_ANCHORED_GAP_BYTES: usize = 256 * 1024;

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

/// Returns `true` if `fmt` is any canonical verified GBA graphics/palette/VRAM format
/// that can anchor an adjacent graphics gap.
pub fn is_gfx_neighbor_format(fmt: &str) -> bool {
    SandwichedGfxKind::from_format_id(fmt).is_some()
        || matches!(
            fmt,
            "gfx.gba-vram-bg" | "gfx.gba-vram-obj" | "gfx.gba-tiles-palettes"
        )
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
    let pad_pct = if allow_solid_nonzero { 98 } else { 96 };
    if zeros * 100 >= blk.len() * pad_pct || ffs * 100 >= blk.len() * pad_pct {
        return true;
    }
    let first = blk[0];
    if blk.iter().all(|&b| b == first) {
        return !allow_solid_nonzero;
    }
    // Count distinct bytes to distinguish real build-tool fills (e.g. 0xDEADBEEF, "budcat01")
    // from genuine striped 4bpp tiles (period-4 rows) or tilemaps with repeated BG tiles (period-2).
    let mut seen = [false; 256];
    let mut distinct_bytes = 0usize;
    for &b in blk {
        if !seen[b as usize] {
            seen[b as usize] = true;
            distinct_bytes += 1;
        }
    }
    // Reject repeating 2B/4B/8B/16B multi-byte build-tool fills (e.g. "budcat01", 0xDEADBEEF)
    if blk.len() >= 32 {
        for &period in &[2usize, 4, 8, 16] {
            if blk.len() >= period * 4 {
                let first_chunk = &blk[..period];
                let chunk_uniform = first_chunk.iter().all(|&b| b == first_chunk[0]);
                if chunk_uniform && allow_solid_nonzero {
                    continue;
                }
                // For period 2 (tilemap entry size) and period 4 (4bpp tile row size),
                // only treat as build-tool fill when the vocabulary is truly tiny.
                if period == 2 && distinct_bytes > 4 {
                    continue;
                }
                if period == 4 && distinct_bytes > 6 {
                    continue;
                }
                let matches = blk
                    .windows(period + 1)
                    .filter(|w| w[0] == w[period])
                    .count();
                let denom = blk.len() - period;
                let thresh = if period <= 4 { 96 } else { 92 };
                if matches * 100 >= denom * thresh {
                    return true;
                }
            }
        }
    }
    false
}

/// Returns `true` if `blk` looks like a smooth signed 8-bit PCM audio waveform
/// (oscillating smoothly across 0xFE/0xFF/0x00/0x01/0x02), so audio waves are never
/// misclassified as 8bpp tiles or tilemaps.
fn is_smooth_pcm8_waveform(blk: &[u8]) -> bool {
    if blk.len() < 128 {
        return false;
    }
    let mut small_nz_step = 0usize;
    let mut small_any_step = 0usize;
    let mut zero_crossings = 0usize;
    let mut neg_small = 0usize;
    let mut pos_small = 0usize;
    for w in blk.windows(2) {
        let a = w[0] as i8;
        let b = w[1] as i8;
        let d = a.abs_diff(b);
        if (1..=6).contains(&d) {
            small_nz_step += 1;
        }
        if d <= 4 {
            small_any_step += 1;
        }
        if (a < 0 && b >= 0 || a >= 0 && b < 0) && d <= 8 {
            zero_crossings += 1;
        }
        if (-16..=-1).contains(&a) {
            neg_small += 1;
        } else if (1..=16).contains(&a) {
            pos_small += 1;
        }
    }
    (small_nz_step * 100 >= blk.len() * 40
        && zero_crossings >= 4
        && neg_small >= 8
        && pos_small >= 8)
        || (small_any_step * 100 >= blk.len() * 78
            && zero_crossings >= 3
            && neg_small >= 6
            && pos_small >= 6)
}

/// Strict ARM32 & Thumb16 anti-code firewall for a single graphics block (`<= 512 B`).
///
/// Designed to guarantee `0 B` overlap with real ARM/Thumb functions even on small
/// `32..255 B` gaps, while avoiding false ARM32 `AL`-cond rejections on `0xE0..0xEF`
/// 8bpp tilesets and Palette-14 (`0xE0xx`) tilemaps.
pub(crate) fn block_has_code_signature(blk: &[u8]) -> bool {
    if blk.len() < 16 {
        return false;
    }

    // --- ARM32 checks (at both phase 0 and phase 2 for explicit prologues/epilogues/BX) ---
    for phase in [0usize, 2] {
        if blk.len() < phase + 16 {
            continue;
        }
        for &wb in blk[phase..].as_chunks::<4>().0 {
            if wb[0] == wb[1] && wb[1] == wb[2] && wb[2] == wb[3] {
                continue;
            }
            let w = u32::from_le_bytes(wb);
            if (w & 0xFFFF_4000) == 0xE92D_4000
                || (w & 0xFFFF_8000) == 0xE8BD_8000
                || w == 0xE12F_FF1E
                || w == 0xE1A0_F00E
                || (w & 0x0FFF_FF00) == 0x079F_F100
            {
                return true;
            }
        }
    }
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
    let mut add_sub_imm = 0usize;
    let mut alu_op = 0usize;
    let mut hi_reg_op = 0usize;
    let mut add_sp = 0usize;
    let mut shift_imm = 0usize;
    let mut shift_add_pairs = 0usize;
    let mut shift_extend_pairs = 0usize;
    let mut inc_mem_pairs = 0usize;
    let mut seq_store_steps = 0usize;
    let mut core_thumb = 0usize;
    let mut same_hw = 0usize;
    let mut prev_hw: Option<u16> = None;

    for i in 0..hws.len() {
        let hw = u16::from_le_bytes(hws[i]);
        if prev_hw == Some(hw) && hw != 0x0000 {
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
            if (hw & 0xFFF8) == 0x4468 {
                add_sp += 1;
            }
            core_thumb += 1;
        } else if (hw & 0xE000) == 0x0000 && hw != 0x0000 && (hw & 0x07C0) != 0 {
            shift_imm += 1;
            core_thumb += 1;
        } else if (hw & 0xF000) == 0x3000 {
            add_sub_imm += 1;
            core_thumb += 1;
        } else if (hw & 0xF000) == 0x5000 || (hw & 0xF000) == 0x9000 {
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
            // Thumb address/multiply-by-const idiom: `LSL rD, rS, #1..#3; ADD rD, rD/rM, rM/rD`
            let shift_amt = (hw >> 6) & 0x1F;
            if (hw & 0xF800) == 0x0000 && (1..=3).contains(&shift_amt) && (next & 0xFE00) == 0x1800 {
                let rd = hw & 0x7;
                if (next & 0x7) == rd && (((next >> 3) & 0x7) == rd || ((next >> 6) & 0x7) == rd) {
                    shift_add_pairs += 1;
                }
            }
            // Thumb sign/zero-extend idiom: `LSL rD, rS, #16..#31; LSR/ASR rT, rD, #8..#31`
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
            // Unrolled Thumb pointer-increment + load/store idiom: `ADD rN, #1..#64; STR/LDR [rN, #imm]`
            if (hw & 0xF800) == 0x3000 {
                let imm = hw & 0xFF;
                let rn = (hw >> 8) & 0x7;
                if imm > 0
                    && imm <= 0x40
                    && ((next & 0xE000) == 0x6000 || (next & 0xF000) == 0x8000)
                    && ((next >> 3) & 0x7) == rn
                {
                    inc_mem_pairs += 1;
                }
            }
            // Unrolled Thumb sequential store-offset init loop: `STR/STRH rM, [rN, #off]; STR/STRH rM, [rN, #off+step]`
            if ((hw & 0xF800) == 0x6000 || (hw & 0xF800) == 0x8000)
                && next == hw.wrapping_add(0x0040)
                && (next & 0xF800) == (hw & 0xF800)
            {
                seq_store_steps += 1;
            }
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
        || (bx_lr >= 1 && cond_br + uncond_br >= 3 && core_thumb * 100 >= hws.len() * 30)
        || (add_sp >= 2 && pc_ldr >= 2 && ldr_str_imm >= 2)
        || (shift_add_pairs >= 2
            && ldr_str_imm >= 3
            && same_hw * 100 < hws.len() * 15
            && core_thumb * 100 >= hws.len() * 70)
        || (shift_extend_pairs >= 2
            && ldr_str_imm >= 3
            && same_hw * 100 < hws.len() * 15
            && core_thumb * 100 >= hws.len() * 70)
        || (inc_mem_pairs >= 6 && (ldr_str_imm + add_sub_imm) * 100 >= hws.len() * 70)
        || (seq_store_steps >= 6 && ldr_str_imm * 100 >= hws.len() * 40)
    {
        return true;
    }

    if hws.len() >= 32
        && same_hw * 100 < hws.len() * 12
        && (cond_br + uncond_br >= 2 || pc_ldr >= 2)
        && (mov_reg >= 2
            || (hi_reg_op >= 3 && add_sub_reg >= 3 && shift_imm >= 4)
            || (pc_ldr >= 3 && alu_op >= 4 && ldr_str_imm >= 6))
        && ldr_str_imm >= 4
        && thumb_families >= 4
        && core_thumb * 100 >= hws.len() * 52
    {
        return true;
    }

    false
}

/// High-precision 64-byte sliding sub-window Thumb-16 firewall so a localized Thumb function
/// body hiding in the second half of a 256..512 B block is never diluted by leading data.
fn subwindow64_has_thumb_code(sub: &[u8]) -> bool {
    let hws = sub.as_chunks::<2>().0;
    if hws.len() < 32 {
        return false;
    }
    let mut pc_ldr = 0usize;
    let mut mov_reg = 0usize;
    let mut cond_br = 0usize;
    let mut uncond_br = 0usize;
    let mut add_sub_reg = 0usize;
    let mut ldr_str_imm = 0usize;
    let mut mov_cmp_imm = 0usize;
    let mut add_sub_imm = 0usize;
    let mut alu_op = 0usize;
    let mut hi_reg_op = 0usize;
    let mut shift_imm = 0usize;
    let mut bl_pairs = 0usize;
    let mut shift_extend_pairs = 0usize;
    let mut inc_mem_pairs = 0usize;
    let mut seq_store_steps = 0usize;
    let mut core_thumb = 0usize;
    let mut same_hw = 0usize;
    let mut prev_hw: Option<u16> = None;

    for i in 0..hws.len() {
        let hw = u16::from_le_bytes(hws[i]);
        if prev_hw == Some(hw) && hw != 0x0000 {
            same_hw += 1;
        }
        prev_hw = Some(hw);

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
        } else if (hw & 0xF000) == 0x3000 {
            add_sub_imm += 1;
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
        } else if (hw & 0xF000) == 0x5000 || (hw & 0xF000) == 0x9000 {
            core_thumb += 1;
        } else if (hw & 0xF000) == 0xD000 && (hw & 0x0F00) < 0x0E00 {
            cond_br += 1;
            core_thumb += 1;
        } else if (hw & 0xF800) == 0xE000 && hw != 0xE000 && hw != 0xE7FF {
            uncond_br += 1;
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
            if (hw & 0xF800) == 0x3000 {
                let imm = hw & 0xFF;
                let rn = (hw >> 8) & 0x7;
                if imm > 0
                    && imm <= 0x40
                    && ((next & 0xE000) == 0x6000 || (next & 0xF000) == 0x8000)
                    && ((next >> 3) & 0x7) == rn
                {
                    inc_mem_pairs += 1;
                }
            }
            if ((hw & 0xF800) == 0x6000 || (hw & 0xF800) == 0x8000)
                && next == hw.wrapping_add(0x0040)
                && (next & 0xF800) == (hw & 0xF800)
            {
                seq_store_steps += 1;
            }
        }
    }

    if inc_mem_pairs >= 6 && (ldr_str_imm + add_sub_imm) * 100 >= hws.len() * 70 {
        return true;
    }
    if seq_store_steps >= 6 && ldr_str_imm * 100 >= hws.len() * 40 {
        return true;
    }
    if same_hw * 100 >= hws.len() * 12 {
        return false;
    }
    if shift_extend_pairs >= 2 && ldr_str_imm >= 3 && core_thumb * 100 >= hws.len() * 70 {
        return true;
    }
    if bl_pairs >= 2 && core_thumb * 100 >= hws.len() * 55 {
        return true;
    }
    let thumb_families = usize::from(mov_reg >= 2)
        + usize::from(pc_ldr >= 2)
        + usize::from(cond_br + uncond_br >= 2)
        + usize::from(ldr_str_imm >= 4)
        + usize::from(add_sub_reg >= 2)
        + usize::from(mov_cmp_imm >= 3)
        + usize::from(alu_op >= 2)
        + usize::from(hi_reg_op >= 3);
    thumb_families >= 4
        && core_thumb * 100 >= hws.len() * 70
        && (pc_ldr >= 3 && alu_op >= 4 && ldr_str_imm >= 6
            || ((cond_br + uncond_br >= 2 || pc_ldr >= 2)
                && (mov_reg >= 2 || (hi_reg_op >= 3 && add_sub_reg >= 3 && shift_imm >= 4))
                && ldr_str_imm >= 4))
}

/// Sliding-window strict code firewall over a full candidate graphics region.
///
/// Uses `block_has_code_signature` (which handles explicit ARM32 prologues/epilogues/BX,
/// strong ARM32 opcodes, and full Thumb16 instruction-mix detection without false-rejecting
/// `0xE0..0xEF` 8bpp tilesets or Palette-14 tilemaps), plus 64-byte sliding sub-windows
/// so localized Thumb code at the tail of a 256..512 B block is never diluted by leading data.
pub fn region_has_strict_code_signature(slice: &[u8]) -> bool {
    const WIN: usize = 512;
    if slice.len() <= WIN {
        if block_has_code_signature(slice) {
            return true;
        }
    } else {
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
    }
    if slice.len() > 64 {
        const SUB_WIN: usize = 64;
        const SUB_STEP: usize = 32;
        let mut pos = 0usize;
        while pos + SUB_WIN <= slice.len() {
            if subwindow64_has_thumb_code(&slice[pos..pos + SUB_WIN]) {
                return true;
            }
            pos += SUB_STEP;
        }
        if !slice.len().is_multiple_of(SUB_STEP)
            && slice.len() >= SUB_WIN
            && subwindow64_has_thumb_code(&slice[slice.len() - SUB_WIN..])
        {
            return true;
        }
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

/// Returns `true` if `slice` contains a 6-byte-stride RLE/control stream
/// (e.g. `01 80 xx yy 01 00 ...`) where stride-6 periodicity strongly beats
/// 4bpp/8bpp tile row strides (4 and 8).
fn has_periodic_6byte_rle_stream(slice: &[u8]) -> bool {
    if slice.len() < 32 {
        return false;
    }
    let mut total_wins = 0usize;
    let mut p6_wins = 0usize;
    let mut pos = 0usize;
    while pos + 32 <= slice.len() {
        total_wins += 1;
        let w = &slice[pos..pos + 32];
        let p6 = w.windows(7).filter(|x| x[0] == x[6]).count();
        if p6 * 100 >= (w.len() - 6) * 62 {
            let p4 = w.windows(5).filter(|x| x[0] == x[4]).count();
            let p8 = w.windows(9).filter(|x| x[0] == x[8]).count();
            let distinct_w: HashSet<u8> = w.iter().copied().collect();
            if distinct_w.len() >= 4 && p6 > p4 + 4 && p6 > p8 + 4 {
                p6_wins += 1;
                // Immediate reject on explicit 6-byte-spaced RLE control pairs (`01 80` / `01 00`)
                // within small-to-medium candidates (never a fluke diagonal in a large 20 KiB bank).
                let ctrl6 = (0..w.len() - 7)
                    .filter(|&i| {
                        (w[i] == 0x01 && (w[i + 1] == 0x80 || w[i + 1] == 0x00))
                            && w[i] == w[i + 6]
                            && w[i + 1] == w[i + 7]
                    })
                    .count();
                if ctrl6 >= 3 && slice.len() <= 2048 {
                    return true;
                }
            }
        }
        pos += 8;
    }
    total_wins > 0 && p6_wins * 100 >= total_wins * 25
}

fn validate_4bpp_candidate(slice: &[u8], effective_rom_len: usize, mode: Strictness) -> bool {
    if slice.len() < 64 || !slice.len().is_multiple_of(32) {
        return false;
    }
    let allow_solid = mode == Strictness::SameTypeSandwiched;
    if is_padding_or_fill(slice, allow_solid)
        || region_has_strict_code_signature(slice)
        || is_text_like(slice)
        || is_smooth_pcm8_waveform(slice)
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
        if has_periodic_6byte_rle_stream(slice) {
            return false;
        }
    }

    let s = compute_4bpp_stats(slice);
    // Reject 0xFF-heavy sparse bitmasks / LZ-flag tables (GBA 4bpp transparent background is 0x00, not 0xFF)
    let ff_count = slice.iter().filter(|&&b| b == 0xFF).count();
    let max_ff_pct = if mode == Strictness::SameTypeSandwiched { 65 } else { 50 };
    if ff_count * 100 >= slice.len() * max_ff_pct {
        return false;
    }
    // Reject 4-byte struct tables where 1..=3 non-zero column bytes (e.g. 0xF8, 0xFF) are
    // constant across >= 85% of all 4-byte rows while the remaining column varies.
    // Reject 32-bit signed/unsigned integer/fixed-point tables where bytes 2..3 of >= 80%
    // of 4-byte words are both 0x00 or both 0xFF while bytes 0..1 vary.
    let rows4 = slice.as_chunks::<4>().0;
    if rows4.len() >= 16 && s.distinct_bytes >= 8 {
        let sign_ext_u32 = rows4
            .iter()
            .filter(|&&r| (r[2] == 0x00 && r[3] == 0x00) || (r[2] == 0xFF && r[3] == 0xFF))
            .count();
        if sign_ext_u32 * 100 >= rows4.len() * 80 {
            return false;
        }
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
    let min_non_empty_div = if mode == Strictness::SameTypeSandwiched { 20 } else { 10 };
    if slice.len() >= 256 && (s.non_empty_tiles < 2 || s.non_empty_tiles * min_non_empty_div < s.total_tiles) {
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
            if s.entropy >= 6.85 || s.mean_unique_nibbles > 13.0 {
                return false;
            }
            let h_ok = s.horiz_nib_match_nz >= 0.25 || s.horiz_nib_near_nz >= 0.36;
            let v_ok = s.vert_nib_match_nz >= 0.20 || s.vert_nib_near_nz >= 0.30;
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
        || is_smooth_pcm8_waveform(slice)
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
        if has_periodic_6byte_rle_stream(slice) {
            return false;
        }
    }
    let s = compute_8bpp_stats(slice);
    // Reject 0xFF-heavy sparse bitmasks / alpha tables (GBA 8bpp transparent background is 0x00, not 0xFF)
    let ff_count = slice.iter().filter(|&&b| b == 0xFF).count();
    let max_ff_pct = if mode == Strictness::SameTypeSandwiched { 65 } else { 50 };
    if ff_count * 100 >= slice.len() * max_ff_pct {
        return false;
    }
    // Reject 32-bit signed/unsigned integer tables (bytes 2..3 are 0000 or FFFF >= 80%)
    let rows4 = slice.as_chunks::<4>().0;
    if rows4.len() >= 16 && s.distinct_bytes >= 8 {
        let sign_ext_u32 = rows4
            .iter()
            .filter(|&&r| (r[2] == 0x00 && r[3] == 0x00) || (r[2] == 0xFF && r[3] == 0xFF))
            .count();
        if sign_ext_u32 * 100 >= rows4.len() * 80 {
            return false;
        }
    }
    // Reject 16-bit offset/VRAM tables (e.g. 0005 4005 8005 c005 0006 4006...) where odd bytes
    // repeat across >= 60% of adjacent non-zero u16s while even bytes almost never repeat (< 15%).
    let pairs2 = slice.as_chunks::<2>().0;
    if pairs2.len() >= 32 {
        let mut nz_pairs = 0usize;
        let mut odd_same = 0usize;
        let mut even_same = 0usize;
        for w in pairs2.windows(2) {
            if w[0] == [0, 0] && w[1] == [0, 0] {
                continue;
            }
            nz_pairs += 1;
            if w[0][1] == w[1][1] {
                odd_same += 1;
            }
            if w[0][0] == w[1][0] {
                even_same += 1;
            }
        }
        if nz_pairs >= 16 && odd_same * 100 >= nz_pairs * 60 && even_same * 100 < nz_pairs * 15 {
            return false;
        }
    }
    if mode != Strictness::SameTypeSandwiched && s.distinct_bytes < 3 {
        return false;
    }
    // Reject 16-bit offset/VRAM tables (e.g. 0008 4008 8008 c008) that have stride-8 vertical
    // column matches on odd bytes but near-zero horizontal pixel coherence.
    if s.horiz_match_nz < 0.12 && s.horiz_near_nz < 0.22 {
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
            let exact_ok = (s.horiz_match_nz >= 0.18 || s.vert_s8_match_nz >= 0.16)
                && s.horiz_match_nz >= 0.12;
            let near_ok = s.horiz_near_nz >= 0.26 && s.vert_s8_near_nz >= 0.24;
            let textured_ok = s.horiz_near_nz >= 0.22 && s.vert_s8_near_nz >= 0.36;
            exact_ok || near_ok || textured_ok || s.vert_s240_match_nz >= 0.26
        }
        Strictness::PaletteAnchored => {
            if s.entropy >= 6.85 || s.entropy < 0.6 {
                return false;
            }
            let tiled_ok = (s.horiz_match_nz >= 0.24 && s.vert_s8_match_nz >= 0.18)
                || (s.horiz_near_nz >= 0.34 && s.vert_s8_near_nz >= 0.26)
                || (s.horiz_near_nz >= 0.22 && s.vert_s8_near_nz >= 0.36);
            let mode4_ok = s.horiz_match_nz >= 0.26 && s.vert_s240_match_nz >= 0.26;
            tiled_ok || mode4_ok
        }
        Strictness::SingleAnchored => {
            if s.entropy >= 6.75 || s.entropy < 0.7 {
                return false;
            }
            let tiled_ok = (s.horiz_match_nz >= 0.28 && s.vert_s8_match_nz >= 0.22)
                || (s.horiz_near_nz >= 0.26 && s.vert_s8_near_nz >= 0.42);
            let mode4_ok = s.horiz_match_nz >= 0.30 && s.vert_s240_match_nz >= 0.28;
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
        || is_smooth_pcm8_waveform(slice)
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
    let mut bgr555_hi_flip = 0usize;
    let mut ffff_count = 0usize;
    let mut non_trivial = 0usize;
    let mut nt_pairs = 0usize;
    let mut coh_pairs2 = 0usize;
    let mut coh_pairs4 = 0usize;
    let mut small_both = 0usize;
    let mut neg_wrap = 0usize;
    let mut hi_small = 0usize;
    let mut pow2_or_tile0 = 0usize;
    let mut lo0_hi_nz = 0usize;
    let mut hi0_lo_nz = 0usize;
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
            if w.is_power_of_two() || (w & 0x03FF) == 0 {
                pow2_or_tile0 += 1;
            }
            if pair[0] == 0x00 && pair[1] >= 0x10 {
                lo0_hi_nz += 1;
            } else if pair[1] == 0x00 && pair[0] >= 0x10 {
                hi0_lo_nz += 1;
            }
            if distinct.len() < 128 {
                distinct.insert(w);
            }
        }
        if !is_triv && (w & 0x0C00) != 0 {
            flip_count += 1;
            if (w & 0x8000) == 0 && (w >> 12) >= 4 {
                bgr555_hi_flip += 1;
            }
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
    let min_distinct_tm = if mode == Strictness::SameTypeSandwiched && non_trivial * 100 >= count * 50 {
        2
    } else {
        3
    };
    if small_both * 100 >= count * 85
        || ffff_count * 100 >= count * 8
        || neg_wrap * 100 >= count * 20
        || non_trivial < 4
        || distinct.len() < min_distinct_tm
    {
        return false;
    }
    // Reject bitmask/offset tables (e.g. `00040000 00080000 ... 40004000 80008000`) where
    // >= 85% of non-trivial u16s are single-bit powers-of-two or tile-0 flip/pal flags only.
    if non_trivial >= 8 && pow2_or_tile0 * 100 >= non_trivial * 85 {
        return false;
    }
    // Reject sparse mixed-phase/odd-aligned byte streams (both `[0x00, X]` and `[X, 0x00]`
    // with `X >= 0x10` occurring frequently, which never happens in aligned u16 tilemaps).
    if non_trivial >= 12
        && lo0_hi_nz * 100 >= non_trivial * 20
        && hi0_lo_nz * 100 >= non_trivial * 20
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

    // Reject linear arithmetic-progression / fixed-point LUTs (both ascending like 0, 6, 12, 18
    // and descending like 0x014D, 0x014B, 0x0149, 0x0147...)
    let mut step_lut_pos = 0usize;
    let mut step_lut_neg = 0usize;
    let mut nz_step_tot = 0usize;
    for pair2 in entries.windows(2) {
        let a = u16::from_le_bytes(pair2[0]);
        let b = u16::from_le_bytes(pair2[1]);
        if a != 0 || b != 0 {
            nz_step_tot += 1;
            let d = b.wrapping_sub(a) as i16;
            if (3..=16).contains(&d) {
                step_lut_pos += 1;
            } else if (-16..=-2).contains(&d) {
                step_lut_neg += 1;
            }
        }
    }
    if nz_step_tot >= 12
        && (step_lut_pos * 100 >= nz_step_tot * 40 || step_lut_neg * 100 >= nz_step_tot * 40)
    {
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

    // Check column-major / tilesheet-stride-16/32 coherence (e.g. rotated/vertical BG strips
    // where adjacent tilemap entries step by +-1, +-16, or +-32 within the same palette bank)
    let mut col_stride_tot = 0usize;
    let mut col_stride_coh = 0usize;
    for pair2 in entries.windows(2) {
        let a = u16::from_le_bytes(pair2[0]);
        let b = u16::from_le_bytes(pair2[1]);
        if !((a == 0x0000 || a == 0xFFFF) && (b == 0x0000 || b == 0xFFFF)) {
            col_stride_tot += 1;
            let d = (a & 0x03FF).abs_diff(b & 0x03FF);
            if (a >> 12) == (b >> 12)
                && (d <= 2 || (15..=17).contains(&d) || (30..=34).contains(&d))
            {
                col_stride_coh += 1;
            }
        }
    }
    let col_stride_ok = col_stride_tot >= 12 && col_stride_coh * 100 >= col_stride_tot * 58;

    // Reject BGR555 palettes masquerading as tilemaps (bright 15-bit colors 0x4xxx..0x7xxx
    // frequently set bits 10..11, mimicking H+V flip flags on high palette banks).
    if non_trivial >= 16 && bgr555_hi_flip * 100 >= non_trivial * 35 {
        return false;
    }

    match mode {
        Strictness::SameTypeSandwiched => {
            if flip_count * 100 > non_trivial * 65 || top4 * 100 < count * 68 {
                return false;
            }
            let horiz_ok = nt_pairs >= 8 && coh_pairs4 * 100 >= nt_pairs * 24;
            let mt_ok = mt_tot >= 8 && mt_coh * 100 >= mt_tot * 45;
            let compact_vocab = distinct.len() * 2 <= count;
            horiz_ok || mt_ok || vert_ok || col_stride_ok || compact_vocab
        }
        Strictness::PaletteAnchored => {
            if flip_count * 100 > non_trivial * 55
                || top3 * 100 < count * 75
                || distinct.len() < 4
                || non_trivial * 100 < count * 15
            {
                return false;
            }
            let horiz_ok = nt_pairs >= 12 && coh_pairs2 * 100 >= nt_pairs * 36;
            let mt_ok = mt_tot >= 12 && mt_coh * 100 >= mt_tot * 56;
            let bank0_dense = hi_small * 100 >= count * 95
                && non_trivial * 100 >= count * 25
                && distinct.len() >= 8
                && nt_pairs >= 16
                && coh_pairs4 * 100 >= nt_pairs * 20;
            horiz_ok || mt_ok || vert_ok || col_stride_ok || bank0_dense
        }
        Strictness::SingleAnchored => {
            if flip_count * 100 > non_trivial * 50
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
        || is_smooth_pcm8_waveform(slice)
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
    for &period in &[4usize, 6, 8, 10, 12, 14, 16] {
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
        || is_smooth_pcm8_waveform(slice)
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
    // Require a consistent blank baseline/top row across 8-byte glyphs (1..=2 blank rows mod 8,
    // rejecting 8-byte struct/offset tables that have 3..6 zero rows mod 8 or >= 45% empty glyphs).
    let num_glyphs = slice.len() / 8;
    let empty_glyphs = slice
        .as_chunks::<8>()
        .0
        .iter()
        .filter(|g| g.iter().all(|&b| b == 0))
        .count();
    if empty_glyphs * 100 >= num_glyphs * 45 {
        return false;
    }
    let mut max_blank_row = 0usize;
    let mut heavy_blank_rows = 0usize;
    for r in 0..8 {
        let zeros = (0..num_glyphs).filter(|&g| slice[g * 8 + r] == 0).count();
        if zeros > max_blank_row {
            max_blank_row = zeros;
        }
        if zeros * 100 >= num_glyphs * 75 {
            heavy_blank_rows += 1;
        }
    }
    max_blank_row * 100 >= num_glyphs * 60 && heavy_blank_rows <= 2
}

/// Strict 15-bit RGB555 bitmap validator (`>= 256 B`, even, passes `validate_bitmap_rgb555_slice`).
fn validate_bitmap_rgb555_candidate(slice: &[u8], effective_rom_len: usize) -> bool {
    if slice.len() < 256 || !slice.len().is_multiple_of(2) {
        return false;
    }
    if is_padding_or_fill(slice, false)
        || region_has_strict_code_signature(slice)
        || is_text_like(slice)
        || is_smooth_pcm8_waveform(slice)
        || has_rom_pointer_cluster(slice, effective_rom_len)
    {
        return false;
    }
    if validate_bitmap_rgb555_slice(slice).is_err() {
        return false;
    }
    let pixels = slice.as_chunks::<2>().0;
    let mut non_zero = 0usize;
    let mut b_nonzero = 0usize;
    let mut smooth_pairs = 0usize;
    let mut nz_pairs = 0usize;
    let mut small_ramp_steps = 0usize;
    let mut r_mask = 0u32;
    let mut g_mask = 0u32;
    let mut b_mask = 0u32;
    for i in 0..pixels.len() {
        let p = u16::from_le_bytes(pixels[i]);
        let r = p & 0x1F;
        let g = (p >> 5) & 0x1F;
        let b = (p >> 10) & 0x1F;
        r_mask |= 1u32 << r;
        g_mask |= 1u32 << g;
        b_mask |= 1u32 << b;
        if p != 0 {
            non_zero += 1;
        }
        if b != 0 {
            b_nonzero += 1;
        }
        if i > 0 {
            let prev = u16::from_le_bytes(pixels[i - 1]);
            let raw_diff = p.abs_diff(prev);
            if (1..=4).contains(&raw_diff) {
                small_ramp_steps += 1;
            }
            if p != 0 || prev != 0 {
                nz_pairs += 1;
                let dr = r.abs_diff(prev & 0x1F);
                let dg = g.abs_diff((prev >> 5) & 0x1F);
                let db = b.abs_diff((prev >> 10) & 0x1F);
                if dr + dg + db <= 8 {
                    smooth_pairs += 1;
                }
            }
        }
    }
    // Reject monotonic/smooth 16-bit trig/reciprocal/curve LUTs masquerading as RGB555 bitmaps
    if small_ramp_steps * 100 >= pixels.len() * 50 {
        return false;
    }
    r_mask.count_ones() >= 6
        && g_mask.count_ones() >= 6
        && b_mask.count_ones() >= 6
        && non_zero * 100 >= pixels.len() * 25
        && b_nonzero * 100 >= non_zero * 35
        && nz_pairs >= 16
        && smooth_pairs * 100 >= nz_pairs * 55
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
    let prev_is_gfx = prev_fmt.is_some_and(is_gfx_neighbor_format);
    let next_is_gfx = next_fmt.is_some_and(is_gfx_neighbor_format);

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
    // Pillar 2: Double-Sided Graphics Sandwiches (Palette / Mixed / Fallback, <= 32 KiB)
    // -----------------------------------------------------------------------
    let is_double_gfx = prev_is_gfx && next_is_gfx;
    if is_double_gfx && gap_len <= MAX_PALETTE_SANDWICH_BYTES {
        // 2a. BGR555 palette (32/64/128/256/512 B when touching a palette neighbor)
        let has_pal = prev_kind == Some(SandwichedGfxKind::Palette)
            || next_kind == Some(SandwichedGfxKind::Palette);
        if gap_len <= 544 {
            if let Some((s, e)) = align_gap_slice(rom, gap_start, gap_end, 32, 8) {
                if validate_palette_candidate(&rom[s..e], effective_rom_len, has_pal) {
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
        // 2e. 1bpp font (>= 256 B, only when directly adjacent to a verified 1bpp font)
        if prev_kind == Some(SandwichedGfxKind::Font1bpp)
            || next_kind == Some(SandwichedGfxKind::Font1bpp)
        {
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
    // Pillar 3: Small (32..255 B) & Single-Sided Adjacent / Pointer-Anchored Graphics
    // -----------------------------------------------------------------------
    let has_gfx_neighbor = prev_is_gfx || next_is_gfx;
    if !has_gfx_neighbor && !ptr_targeted {
        return None;
    }

    // 3a. Small (64..255 B) sparse 4bpp/8bpp tiles & u16 tilemaps (b4 96+ MiB pool)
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
        if gap_len >= 128 {
            if let Some((s, e)) = align_gap_slice(rom, gap_start, gap_end, 64, 8) {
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

    // 3b. Neighbor-anchored BGR555 palette (32 B or 512 B, or 64/128/256 B if palette-adjacent)
    let adj_pal = prev_kind == Some(SandwichedGfxKind::Palette)
        || next_kind == Some(SandwichedGfxKind::Palette);
    if has_gfx_neighbor
        && (gap_len <= 40
            || (512..=528).contains(&gap_len)
            || (adj_pal && gap_len <= 272))
    {
        if let Some((s, e)) = align_gap_slice(rom, gap_start, gap_end, 32, 4) {
            if validate_palette_candidate(&rom[s..e], effective_rom_len, adj_pal) {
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

    // 3c. Single-neighbor same-type graphics extension (256 B ..= 16 KiB) &
    //     3d. Single-sided cross-type / ROM-pointer-anchored graphics (256 B ..= 8 KiB)
    if (has_gfx_neighbor || ptr_targeted) && gap_len <= MAX_SINGLE_NEIGHBOR_BYTES {
        let adj_4bpp = prev_kind == Some(SandwichedGfxKind::Tiles4bpp)
            || next_kind == Some(SandwichedGfxKind::Tiles4bpp);
        let adj_8bpp = prev_kind == Some(SandwichedGfxKind::Tiles8bpp)
            || next_kind == Some(SandwichedGfxKind::Tiles8bpp);
        let adj_tm = prev_kind == Some(SandwichedGfxKind::Tilemap)
            || next_kind == Some(SandwichedGfxKind::Tilemap);
        let adj_font1 = prev_kind == Some(SandwichedGfxKind::Font1bpp)
            || next_kind == Some(SandwichedGfxKind::Font1bpp);
        let adj_rgb555 = prev_kind == Some(SandwichedGfxKind::BitmapRgb555)
            || next_kind == Some(SandwichedGfxKind::BitmapRgb555);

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
        if adj_font1 {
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
        if adj_rgb555 {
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

        // 3d. Single-sided cross-type adjacent graphics (256 B ..= 8 KiB) touching ANY
        // verified graphics/palette/VRAM neighbor on at least one side
        if gap_len <= MAX_SINGLE_CROSS_TYPE_BYTES {
            if !adj_tm {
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
            if !adj_4bpp {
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
            if !adj_8bpp {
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
    }

    None
}

fn validate_block_kind(
    slice: &[u8],
    kind: SandwichedGfxKind,
    effective_rom_len: usize,
    mode: Strictness,
) -> bool {
    match kind {
        SandwichedGfxKind::Tiles4bpp => validate_4bpp_candidate(slice, effective_rom_len, mode),
        SandwichedGfxKind::Tiles8bpp => validate_8bpp_candidate(slice, effective_rom_len, mode),
        SandwichedGfxKind::Tilemap => validate_tilemap_candidate(slice, effective_rom_len, mode),
        SandwichedGfxKind::Font1bpp => validate_font_1bpp_candidate(slice, effective_rom_len),
        SandwichedGfxKind::BitmapRgb555 => {
            validate_bitmap_rgb555_candidate(slice, effective_rom_len)
        }
        SandwichedGfxKind::Palette => validate_palette_candidate(slice, effective_rom_len, false),
    }
}

/// Bounded edge-anchored contiguous growth (`<= 8 KiB`) from a verified graphics neighbor
/// into a large gap (`> 16 KiB ..= 256 KiB`), stopping immediately at the first non-graphics
/// 256-byte block so interior unrelated data is never touched.
fn grow_edge_anchored(
    rom: &[u8],
    gap_start: usize,
    gap_end: usize,
    from_start: bool,
    neighbor_kind: Option<SandwichedGfxKind>,
    effective_rom_len: usize,
) -> Option<SandwichedGfxExtent> {
    const BLK: usize = 256;
    const MAX_GROW: usize = MAX_SINGLE_CROSS_TYPE_BYTES;

    let mut kinds: Vec<(SandwichedGfxKind, usize)> = Vec::new();
    if let Some(nk) = neighbor_kind {
        match nk {
            SandwichedGfxKind::Tilemap => kinds.push((SandwichedGfxKind::Tilemap, 4)),
            SandwichedGfxKind::Tiles4bpp => kinds.push((SandwichedGfxKind::Tiles4bpp, 32)),
            SandwichedGfxKind::Tiles8bpp => kinds.push((SandwichedGfxKind::Tiles8bpp, 64)),
            _ => {}
        }
    }
    for &pair in &[
        (SandwichedGfxKind::Tilemap, 4usize),
        (SandwichedGfxKind::Tiles4bpp, 32usize),
        (SandwichedGfxKind::Tiles8bpp, 64usize),
    ] {
        if !kinds.iter().any(|&(k, _)| k == pair.0) {
            kinds.push(pair);
        }
    }

    if from_start {
        // Skip at most 32 B of 0x00/0xFF alignment slack at gap_start
        let mut s = (gap_start + 3) & !3;
        while s + 4 <= gap_end && s - gap_start < 32 {
            let w = &rom[s..s + 4];
            if w.iter().all(|&b| b == 0x00) || w.iter().all(|&b| b == 0xFF) {
                s += 4;
            } else {
                break;
            }
        }
        let limit = (s + MAX_GROW).min(gap_end);
        if limit < s + BLK {
            return None;
        }
        for (kind, _stride) in kinds {
            if validate_block_kind(
                &rom[s..s + BLK],
                kind,
                effective_rom_len,
                Strictness::SingleAnchored,
            ) {
                let mut e = s + BLK;
                while e + BLK <= limit
                    && validate_block_kind(
                        &rom[e..e + BLK],
                        kind,
                        effective_rom_len,
                        Strictness::SingleAnchored,
                    )
                {
                    e += BLK;
                }
                if validate_block_kind(
                    &rom[s..e],
                    kind,
                    effective_rom_len,
                    Strictness::SingleAnchored,
                ) {
                    return Some(SandwichedGfxExtent {
                        offset: s,
                        size: e - s,
                        kind,
                    });
                }
            }
        }
    } else {
        // Grow backward from gap_end (skipping at most 32 B of 0x00/0xFF alignment slack)
        let mut e = gap_end & !3;
        while e >= gap_start + 4 && gap_end - e < 32 {
            let w = &rom[e - 4..e];
            if w.iter().all(|&b| b == 0x00) || w.iter().all(|&b| b == 0xFF) {
                e -= 4;
            } else {
                break;
            }
        }
        let limit = e.saturating_sub(MAX_GROW).max(gap_start);
        if e < limit + BLK {
            return None;
        }
        for (kind, _stride) in kinds {
            if validate_block_kind(
                &rom[e - BLK..e],
                kind,
                effective_rom_len,
                Strictness::SingleAnchored,
            ) {
                let mut s = e - BLK;
                while s >= limit + BLK
                    && validate_block_kind(
                        &rom[s - BLK..s],
                        kind,
                        effective_rom_len,
                        Strictness::SingleAnchored,
                    )
                {
                    s -= BLK;
                }
                if validate_block_kind(
                    &rom[s..e],
                    kind,
                    effective_rom_len,
                    Strictness::SingleAnchored,
                ) {
                    return Some(SandwichedGfxExtent {
                        offset: s,
                        size: e - s,
                        kind,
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
/// `>= 320 B` and has a graphics neighbor context but fails whole-gap validation (e.g., due
/// to an interior header, palette, or padding break, or a multi-asset tiles+tilemap bank),
/// scans in 256-byte aligned blocks to recover maximal verified sub-runs without claiming
/// any non-graphics separator bytes. For large gaps (`> 16 KiB ..= 256 KiB`) touching a
/// verified graphics neighbor, performs bounded edge-anchored contiguous growth (`<= 8 KiB`).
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
    if !(320..=MAX_EDGE_ANCHORED_GAP_BYTES).contains(&gap_len) {
        return Vec::new();
    }

    let prev_kind = prev_fmt.and_then(SandwichedGfxKind::from_format_id);
    let next_kind = next_fmt.and_then(SandwichedGfxKind::from_format_id);
    let prev_is_gfx = prev_fmt.is_some_and(is_gfx_neighbor_format);
    let next_is_gfx = next_fmt.is_some_and(is_gfx_neighbor_format);
    if !prev_is_gfx && !next_is_gfx {
        return Vec::new();
    }

    let effective_rom_len = rom.len().min(MAX_ROM_SIZE);
    let is_same = prev_kind.is_some()
        && prev_kind == next_kind
        && prev_kind != Some(SandwichedGfxKind::Palette);
    let is_double_gfx = prev_is_gfx && next_is_gfx;

    // For large gaps outside full sub-slicing bounds, perform bounded edge-anchored contiguous
    // growth (<= 8 KiB) strictly touching the verified graphics neighbor edge(s).
    let max_subslice = if is_same {
        MAX_SAME_TYPE_BRIDGE_BYTES
    } else if is_double_gfx {
        MAX_PALETTE_SANDWICH_BYTES
    } else {
        MAX_SINGLE_NEIGHBOR_BYTES
    };
    if gap_len > max_subslice {
        let mut out = Vec::new();
        if prev_is_gfx {
            if let Some(ext) = grow_edge_anchored(
                rom,
                gap_start,
                gap_end,
                true,
                prev_kind,
                effective_rom_len,
            ) {
                out.push(ext);
            }
        }
        if next_is_gfx {
            let eff_start = out.last().map_or(gap_start, |e| e.offset + e.size);
            if gap_end > eff_start + 256 {
                if let Some(ext) = grow_edge_anchored(
                    rom,
                    eff_start,
                    gap_end,
                    false,
                    next_kind,
                    effective_rom_len,
                ) {
                    out.push(ext);
                }
            }
        }
        out.sort_by_key(|e| e.offset);
        return out;
    }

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
        // Also allow cross-type sub-slicing inside <= 32 KiB double-sided gaps (e.g. tiles between tilemaps)
        if gap_len <= MAX_PALETTE_SANDWICH_BYTES {
            for &pair in &[
                (SandwichedGfxKind::Tilemap, 4usize),
                (SandwichedGfxKind::Tiles4bpp, 32usize),
                (SandwichedGfxKind::Tiles8bpp, 64usize),
            ] {
                if !probes.iter().any(|&(k, _, _)| k == pair.0) {
                    probes.push((pair.0, pair.1, Strictness::PaletteAnchored));
                }
            }
        }
    } else if is_double_gfx && gap_len <= MAX_PALETTE_SANDWICH_BYTES {
        probes.push((SandwichedGfxKind::Tilemap, 4, Strictness::PaletteAnchored));
        probes.push((SandwichedGfxKind::Tiles4bpp, 32, Strictness::PaletteAnchored));
        probes.push((SandwichedGfxKind::Tiles8bpp, 64, Strictness::PaletteAnchored));
    } else if gap_len <= MAX_SINGLE_NEIGHBOR_BYTES {
        // Single-sided: prioritize matching neighbor type first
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
        // Single-sided cross-type sub-slicing up to 8 KiB (including single Palette / VRAM neighbors)
        if gap_len <= MAX_SINGLE_CROSS_TYPE_BYTES {
            for &pair in &[
                (SandwichedGfxKind::Tilemap, 4usize),
                (SandwichedGfxKind::Tiles4bpp, 32usize),
                (SandwichedGfxKind::Tiles8bpp, 64usize),
            ] {
                if !probes.iter().any(|&(k, _, _)| k == pair.0) {
                    probes.push((pair.0, pair.1, Strictness::SingleAnchored));
                }
            }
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
            if validate_block_kind(&rom[pos..pos + BLK], kind, effective_rom_len, mode) {
                let run_start = pos;
                let mut run_end = pos + BLK;
                while run_end + BLK <= gap_end {
                    if claimed
                        .iter()
                        .any(|&(cs, ce)| run_end < ce && run_end + BLK > cs)
                    {
                        break;
                    }
                    if validate_block_kind(&rom[run_end..run_end + BLK], kind, effective_rom_len, mode)
                    {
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
                    && validate_block_kind(&rom[run_end..run_end + rem], kind, effective_rom_len, mode)
                {
                    run_end += rem;
                }
                if validate_block_kind(&rom[run_start..run_end], kind, effective_rom_len, mode) {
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

    // Recover embedded 32 B / 512 B BGR555 palettes sitting in remaining sub-gaps between
    // newly recovered graphics runs inside multi-asset banks.
    if !out.is_empty() && is_double_gfx && gap_len <= MAX_PALETTE_SANDWICH_BYTES {
        out.sort_by_key(|e| e.offset);
        let mut pal_extras: Vec<SandwichedGfxExtent> = Vec::new();
        let mut cur = gap_start;
        for ext in &out {
            if ext.offset > cur {
                let sg_len = ext.offset - cur;
                if sg_len <= 40 || (512..=528).contains(&sg_len) {
                    if let Some((s, e)) = align_gap_slice(rom, cur, ext.offset, 32, 4) {
                        if validate_palette_candidate(&rom[s..e], effective_rom_len, false) {
                            pal_extras.push(SandwichedGfxExtent {
                                offset: s,
                                size: e - s,
                                kind: SandwichedGfxKind::Palette,
                            });
                        }
                    }
                }
            }
            cur = ext.offset + ext.size;
        }
        if gap_end > cur {
            let sg_len = gap_end - cur;
            if sg_len <= 40 || (512..=528).contains(&sg_len) {
                if let Some((s, e)) = align_gap_slice(rom, cur, gap_end, 32, 4) {
                    if validate_palette_candidate(&rom[s..e], effective_rom_len, false) {
                        pal_extras.push(SandwichedGfxExtent {
                            offset: s,
                            size: e - s,
                            kind: SandwichedGfxKind::Palette,
                        });
                    }
                }
            }
        }
        out.extend(pal_extras);
    }

    out.sort_by_key(|e| e.offset);
    out
}

/// Probe a single pointer-bounded sub-span `[t0, t1)` (`32 B ..= 32 KiB`) where `t0` is a
/// verified 4-byte-aligned `0x08/0x09xxxxxx` ROM pointer target, validating strictly as
/// `gfx.gba-palette`, `gfx.gba-tilemap`, `gfx.gba-tiles-4bpp`, `gfx.gba-tiles-8bpp`, or
/// `gfx.gba-bitmap-rgb555` with full anti-code, anti-padding, anti-text, and anti-PCM8 guards.
fn probe_ptr_sliced_gfx_span(
    rom: &[u8],
    t0: usize,
    t1: usize,
    effective_rom_len: usize,
) -> Option<SandwichedGfxExtent> {
    if t0 < MIN_SANDWICHED_SCAN_OFFSET || t1 > rom.len() || t1 <= t0 {
        return None;
    }
    let span_len = t1 - t0;
    if !(MIN_SANDWICHED_GAP_BYTES..=MAX_PALETTE_SANDWICH_BYTES).contains(&span_len) {
        return None;
    }
    if target_has_code_prologue(rom, t0) {
        return None;
    }

    // 1. Exact 32 B or 512 B BGR555 palette (up to 4 B trailing alignment slack).
    if span_len <= 40 || (512..=520).contains(&span_len) {
        if let Some((s, e)) = align_gap_slice(rom, t0, t1, 32, 4) {
            if validate_palette_candidate(&rom[s..e], effective_rom_len, false) {
                return Some(SandwichedGfxExtent {
                    offset: s,
                    size: e - s,
                    kind: SandwichedGfxKind::Palette,
                });
            }
        }
    }

    if span_len < 64 {
        return None;
    }

    // 2. 16-bit GBA BG screenblock tilemap (`64 B ..= 8 KiB`).
    if let Some((s, e)) = align_gap_slice(rom, t0, t1, 2, 2) {
        if validate_tilemap_candidate(&rom[s..e], effective_rom_len, Strictness::SingleAnchored) {
            return Some(SandwichedGfxExtent {
                offset: s,
                size: e - s,
                kind: SandwichedGfxKind::Tilemap,
            });
        }
    }

    // 3. 4bpp 8x8 tiles (`64 B ..= 8 KiB`, 32-byte aligned).
    if let Some((s, e)) = align_gap_slice(rom, t0, t1, 32, 8) {
        if validate_4bpp_candidate(&rom[s..e], effective_rom_len, Strictness::SingleAnchored) {
            return Some(SandwichedGfxExtent {
                offset: s,
                size: e - s,
                kind: SandwichedGfxKind::Tiles4bpp,
            });
        }
    }

    // 4. 8bpp 8x8 tiles (`128 B ..= 8 KiB`, 64-byte aligned).
    if span_len >= 128 {
        if let Some((s, e)) = align_gap_slice(rom, t0, t1, 64, 8) {
            if validate_8bpp_candidate(&rom[s..e], effective_rom_len, Strictness::SingleAnchored) {
                return Some(SandwichedGfxExtent {
                    offset: s,
                    size: e - s,
                    kind: SandwichedGfxKind::Tiles8bpp,
                });
            }
        }
    }

    // 5. 15-bit RGB555 direct-color bitmap (`256 B ..= 8 KiB`, even).
    if span_len >= 256 {
        if let Some((s, e)) = align_gap_slice(rom, t0, t1, 2, 2) {
            if validate_bitmap_rgb555_candidate(&rom[s..e], effective_rom_len) {
                return Some(SandwichedGfxExtent {
                    offset: s,
                    size: e - s,
                    kind: SandwichedGfxKind::BitmapRgb555,
                });
            }
        }
    }

    None
}

/// Scan an unclaimed ROM gap `[gap_start, gap_end)` by slicing at all sorted 4-byte-aligned
/// `0x08/0x09xxxxxx` pointer targets inside the gap (`[T_i, min(T_{i+1}, gap_end))`).
///
/// Recovers pointer-anchored raw 4bpp/8bpp tiles, 16-bit tilemaps, 32/512 B BGR555 palettes,
/// and RGB555 bitmaps (`32 B ..= 8 KiB`) even inside large gaps without adjacent graphics neighbors.
#[must_use]
pub fn scan_ptr_sliced_gfx_gap(
    rom: &[u8],
    gap_start: usize,
    gap_end: usize,
    sorted_targets: &[usize],
) -> Vec<SandwichedGfxExtent> {
    let effective_rom_len = rom.len().min(MAX_ROM_SIZE);
    let gs = gap_start.max(MIN_SANDWICHED_SCAN_OFFSET);
    let ge = gap_end.min(effective_rom_len);
    if ge <= gs || ge - gs < MIN_SANDWICHED_GAP_BYTES || sorted_targets.is_empty() {
        return Vec::new();
    }

    let first = sorted_targets.partition_point(|&t| t < gs);
    if first >= sorted_targets.len() || sorted_targets[first] >= ge {
        return Vec::new();
    }

    let mut out = Vec::new();
    let mut last_end = gs;
    let mut idx = first;
    while idx < sorted_targets.len() {
        let t0 = sorted_targets[idx];
        if t0 >= ge {
            break;
        }
        if t0 < last_end {
            idx += 1;
            continue;
        }
        let next_t = sorted_targets.get(idx + 1).copied().unwrap_or(ge);
        let t1 = next_t.min(ge);
        if let Some(ext) = probe_ptr_sliced_gfx_span(rom, t0, t1, effective_rom_len) {
            last_end = ext.offset + ext.size;
            out.push(ext);
        }
        idx += 1;
    }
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

    #[test]
    fn wave_w1_recovers_single_sided_palette_and_mixed_double_sandwiches() {
        // 1. Single-sided palette-adjacent 4bpp tiles (256 B, touching gfx.gba-palette on one side only)
        let tiles = make_synthetic_4bpp_tiles(8); // 256 B
        let rom = make_rom_with_gap(0x2000, &tiles);
        let ext = probe_sandwiched_gfx_gap(
            &rom,
            0x2000,
            0x2000 + tiles.len(),
            Some("gfx.gba-palette"),
            None,
            false,
        )
        .expect("should recover single-sided palette-adjacent 4bpp tiles");
        assert_eq!(ext.kind, SandwichedGfxKind::Tiles4bpp);
        assert_eq!(ext.size, 256);

        // 2. Cross-type double-sided sandwich: 4bpp tiles sitting between two tilemaps
        let ext2 = probe_sandwiched_gfx_gap(
            &rom,
            0x2000,
            0x2000 + tiles.len(),
            Some("gfx.gba-tilemap"),
            Some("gfx.gba-tilemap"),
            false,
        )
        .expect("should recover 4bpp tiles sandwiched between two tilemaps");
        assert_eq!(ext2.kind, SandwichedGfxKind::Tiles4bpp);
        assert_eq!(ext2.size, 256);

        // 3. VRAM-neighbor single-sided tilemap
        let tm = make_synthetic_tilemap(128); // 256 B
        let rom_tm = make_rom_with_gap(0x2000, &tm);
        let ext3 = probe_sandwiched_gfx_gap(
            &rom_tm,
            0x2000,
            0x2000 + tm.len(),
            Some("gfx.gba-vram-bg"),
            None,
            false,
        )
        .expect("should recover tilemap adjacent to gfx.gba-vram-bg");
        assert_eq!(ext3.kind, SandwichedGfxKind::Tilemap);
        assert_eq!(ext3.size, 256);
    }

    #[test]
    fn wave_w1_rejects_ff_masks_pcm8_offset_tables_and_descending_luts() {
        // 1. 0xFF-heavy sparse mask table (88% 0xFF)
        let mut ff_mask = vec![0xFFu8; 256];
        for i in (0..256).step_by(11) {
            ff_mask[i] = 0xFE - ((i % 5) as u8);
        }
        let rom_ff = make_rom_with_gap(0x2000, &ff_mask);
        assert!(scan_sandwiched_gfx_gap(
            &rom_ff,
            0x2000,
            0x2000 + ff_mask.len(),
            Some("gfx.gba-tiles-8bpp"),
            Some("gfx.gba-tiles-8bpp"),
            true,
        )
        .is_empty());

        // 2. Smooth signed PCM8 audio waveform
        let mut pcm = Vec::with_capacity(256);
        let wave: [i8; 16] = [-2, -2, -1, 0, 1, 2, 3, 2, 1, 0, -1, -2, -3, -2, -1, 0];
        for _ in 0..16 {
            for &s in &wave {
                pcm.push(s as u8);
            }
        }
        let rom_pcm = make_rom_with_gap(0x2000, &pcm);
        assert!(scan_sandwiched_gfx_gap(
            &rom_pcm,
            0x2000,
            0x2000 + pcm.len(),
            Some("gfx.gba-tiles-8bpp"),
            Some("gfx.gba-tiles-8bpp"),
            true,
        )
        .is_empty());

        // 3. 16-bit stride-0x40 offset table (0005 4005 8005 c005 ...)
        let mut off_tbl = Vec::with_capacity(256);
        for i in 0u16..128 {
            off_tbl.extend_from_slice(&(0x0500u16.wrapping_add(i * 0x40)).to_le_bytes());
        }
        let rom_off = make_rom_with_gap(0x2000, &off_tbl);
        assert!(scan_sandwiched_gfx_gap(
            &rom_off,
            0x2000,
            0x2000 + off_tbl.len(),
            Some("gfx.gba-tiles-8bpp"),
            None,
            true,
        )
        .is_empty());

        // 4. Descending 16-bit trig/curve LUT (0x014D, 0x014B, 0x0149, ...)
        let mut desc_lut = Vec::with_capacity(256);
        for i in 0u16..128 {
            desc_lut.extend_from_slice(&(0x024Du16.saturating_sub(i * 2)).to_le_bytes());
        }
        let rom_lut = make_rom_with_gap(0x2000, &desc_lut);
        assert!(scan_sandwiched_gfx_gap(
            &rom_lut,
            0x2000,
            0x2000 + desc_lut.len(),
            Some("gfx.gba-tilemap"),
            None,
            true,
        )
        .is_empty());
    }

    #[test]
    fn wave_x2_ptr_sliced_gfx_recovers_tiles_and_rejects_code() {
        let mut rom = vec![0x00u8; 0x8000];
        let tiles = make_synthetic_4bpp_tiles(8);
        let tm = make_synthetic_tilemap(128);
        rom[0x3000..0x3000 + tiles.len()].copy_from_slice(&tiles);
        rom[0x3100..0x3100 + tm.len()].copy_from_slice(&tm);
        // Inject a Thumb function at 0x3200 that must be strictly rejected
        let thumb_fn: [u16; 16] = [
            0xB510, 0x4805, 0x6800, 0x2800, 0xD002, 0x1C01, 0x6001, 0xE001, 0x2001, 0x6000,
            0xBD10, 0x46C0, 0x4802, 0x6800, 0x4770, 0x46C0,
        ];
        for (i, &hw) in thumb_fn.iter().enumerate() {
            rom[0x3200 + i * 2..0x3200 + i * 2 + 2].copy_from_slice(&hw.to_le_bytes());
        }
        let targets = vec![0x3000usize, 0x3100, 0x3200];
        let hits = scan_ptr_sliced_gfx_gap(&rom, 0x3000, 0x3240, &targets);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].offset, 0x3000);
        assert_eq!(hits[0].kind, SandwichedGfxKind::Tiles4bpp);
        assert_eq!(hits[1].offset, 0x3100);
        assert_eq!(hits[1].kind, SandwichedGfxKind::Tilemap);
    }

    #[test]
    fn wave_y1_rejects_prologue_free_thumb_and_rle_bitmask_odd_tm_fps() {
        // 1. 32 B prologue-free Thumb shift-add + ldr/str body (AXPE-like)
        let thumb_32: [u16; 16] = [
            0x685C, 0x40E7, 0x6AC4, 0x433C, 0x62C4, 0x690E, 0x1C35, 0x4647, 0x403D, 0x00AD,
            0x18AD, 0x0934, 0x403C, 0x00A4, 0x18A4, 0x6824,
        ];
        let mut b32 = Vec::with_capacity(32);
        for hw in thumb_32 {
            b32.extend_from_slice(&hw.to_le_bytes());
        }
        assert!(region_has_strict_code_signature(&b32));

        // 2. 64 B unrolled Thumb loop without branches (AUGE-like)
        let thumb_64: [u16; 32] = [
            0x7811, 0x0088, 0x1840, 0x0080, 0x18C0, 0x7A79, 0x7041, 0x7811, 0x0088, 0x1840,
            0x0080, 0x18C0, 0x6879, 0x7301, 0x7811, 0x0088, 0x1840, 0x0080, 0x18C0, 0x7AB9,
            0x7341, 0x7811, 0x0088, 0x1840, 0x0080, 0x3310, 0x18C0, 0x68F9, 0x6001, 0x4904,
            0x2001, 0x7008,
        ];
        let mut b64 = Vec::with_capacity(64);
        for hw in thumb_64 {
            b64.extend_from_slice(&hw.to_le_bytes());
        }
        assert!(region_has_strict_code_signature(&b64));

        // 3. 6-byte RLE/control stream (`01 80 xx yy 01 00 ...`, AWCE-like) rejected as 4bpp
        let mut rle6 = Vec::with_capacity(256);
        for i in 0..42u8 {
            rle6.extend_from_slice(&[0x01, 0x80, i.wrapping_mul(3), 0x55, 0x01, 0x00]);
        }
        rle6.resize(256, 0x55);
        assert!(!validate_4bpp_candidate(
            &rle6,
            0x10_0000,
            Strictness::SingleAnchored
        ));

        // 4. Power-of-2 bitmask/offset table (BBYE-like) rejected as tilemap
        let bitmask_u16: [u16; 40] = [
            0x0400, 0x0000, 0x0400, 0x0000, 0x0800, 0x0000, 0x0800, 0x0000, 0x0C00, 0x0000,
            0x0C00, 0x0000, 0x0C00, 0x0000, 0x0C00, 0x0000, 0x0000, 0x0000, 0x0008, 0x0008,
            0x0000, 0x0000, 0x0010, 0x0008, 0x0000, 0x0000, 0x0010, 0x0010, 0x0000, 0x0000,
            0x0020, 0x0020, 0x0000, 0x0000, 0x0040, 0x0040, 0x0000, 0x0000, 0x0080, 0x0080,
        ];
        let mut bm = Vec::with_capacity(80);
        for w in bitmask_u16 {
            bm.extend_from_slice(&w.to_le_bytes());
        }
        assert!(!validate_tilemap_candidate(
            &bm,
            0x10_0000,
            Strictness::SameTypeSandwiched
        ));

        // 5. Sparse mixed-phase odd-aligned byte stream (BFWP-like) rejected as tilemap
        let mut odd_stream = Vec::with_capacity(256);
        for i in 0..32u8 {
            let v = 0x84u8.wrapping_add(i & 7);
            if i % 2 == 0 {
                odd_stream.extend_from_slice(&[0x00, 0x00, v, 0x00, 0xB1, 0x00, 0x00, 0x00]);
            } else {
                odd_stream.extend_from_slice(&[0x00, 0x00, 0x00, v, 0x00, 0xB1, 0x00, 0xC0]);
            }
        }
        assert!(!validate_tilemap_candidate(
            &odd_stream,
            0x10_0000,
            Strictness::SameTypeSandwiched
        ));
    }

    #[test]
    fn codex_c2_rejects_thumb_shift_extend_init_loop_and_tail_stub() {
        // 1. 32 B Thumb str/adds/ldrb/lsls/adds/asrs body (AQDE-like) rejected as palette
        let aqde_hws: [u16; 16] = [
            0x6028, 0x3402, 0x7821, 0x7860, 0x0200, 0x1809, 0x0409, 0x130B,
            0x78A1, 0x78E0, 0x0200, 0x1809, 0x0409, 0x1309, 0x0FC8, 0x429A,
        ];
        let mut aqde = Vec::with_capacity(32);
        for hw in aqde_hws {
            aqde.extend_from_slice(&hw.to_le_bytes());
        }
        assert!(region_has_strict_code_signature(&aqde));
        assert!(!validate_palette_candidate(&aqde, 0x10_0000, false));

        // 2. 256 B unrolled Thumb str/strh + adds-strh init loop (AJWJ-like) rejected as tilemap
        let mut ajwj = Vec::with_capacity(256);
        let ajwj_head: [u16; 32] = [
            0x6220, 0x6260, 0x2200, 0x8520, 0x8560, 0x85A0, 0x85E0, 0x8620,
            0x8660, 0x86A0, 0x86E0, 0x8720, 0x8760, 0x87A0, 0x87E0, 0x1C21,
            0x3140, 0x8008, 0x3108, 0x8008, 0x6460, 0x64E0, 0x3108, 0x8008,
            0x6560, 0x65A0, 0x65E0, 0x6620, 0x6660, 0x66A0, 0x66E0, 0x6720,
        ];
        for hw in ajwj_head {
            ajwj.extend_from_slice(&hw.to_le_bytes());
        }
        for _ in 0..48 {
            ajwj.extend_from_slice(&0x3102u16.to_le_bytes());
            ajwj.extend_from_slice(&0x8008u16.to_le_bytes());
        }
        assert!(region_has_strict_code_signature(&ajwj));
        assert!(!validate_tilemap_candidate(
            &ajwj,
            0x10_0000,
            Strictness::SameTypeSandwiched
        ));

        // 3. 256 B block with leading data + Thumb ldrh/ands/orrs/strh/ldr[pc] in tail (AMVJ-like)
        let mut amvj = vec![0x00u8; 204];
        let amvj_tail: [u16; 26] = [
            0x8811, 0x1C28, 0x4008, 0x2190, 0x4308, 0x8010, 0x48FA, 0x181A,
            0x7811, 0x2002, 0x4240, 0x4008, 0x7010, 0x8811, 0x48F7, 0x4008,
            0x2124, 0x4308, 0x8010, 0x6810, 0x49F5, 0x4008, 0x2180, 0x02C9,
            0x4308, 0x6010,
        ];
        for hw in amvj_tail {
            amvj.extend_from_slice(&hw.to_le_bytes());
        }
        assert_eq!(amvj.len(), 256);
        assert!(region_has_strict_code_signature(&amvj));
        assert!(!validate_4bpp_candidate(
            &amvj,
            0x10_0000,
            Strictness::SameTypeSandwiched
        ));
    }
}
