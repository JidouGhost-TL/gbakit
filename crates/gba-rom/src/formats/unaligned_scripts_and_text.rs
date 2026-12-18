//! Goal-95 Wave V2 scanners: unaligned pointer-bearing script/bytecode banks,
//! sandwiched `rom.data-table` bridging, pointer-indexed custom `.tbl` text pools,
//! and sandwiched `text.gba-string-bank` bridging.
//!
//! All scanners reuse canonical format IDs (`rom.data-table`, `text.gba-string-bank`)
//! with strict zero-FP structural validation and an anti-ARM/Thumb code firewall
//! guaranteeing `0 B` overlap with real executable code.

#![forbid(unsafe_code)]

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::formats::contiguous_typed_banks::{
    region_has_code_signature, table_has_code_signature, validate_data_table_slice,
    validate_string_bank_slice, window_has_code_signature,
};
use crate::formats::low_entropy_struct::{
    has_rom_pointer_cluster, is_ascii_text_block, is_pure_padding_block, is_repeating_fill_pattern,
    le_block_has_code_signature, le_region_has_code_signature, looks_like_pcm8_block,
};
use crate::formats::ptr_typed_bank::validate_data_table_slice as validate_ptr_data_table_slice;
use crate::formats::sorted_ptr_slicer::target_has_code_prologue;
use crate::{HEADER_SIZE, MAX_ROM_SIZE, ROM_BUS_BASE};

/// Minimum ROM offset scanned by Wave V2 gap scanners (skips GBA boot/CRT0 `0x00C0..0x1000`).
const MIN_V2_SCAN_OFFSET: usize = 0x1000;

/// Minimum byte length for an unaligned pointer-bearing script/bytecode bank (`128 B`).
pub const MIN_UNALIGNED_PTR_SCRIPT_BYTES: usize = 128;

/// Minimum byte length for a sandwiched or adjacent `rom.data-table` gap (`64 B`).
pub const MIN_SANDWICHED_DATA_TABLE_BYTES: usize = 64;
/// Maximum byte length for a sandwiched or adjacent `rom.data-table` gap (`8 KiB`).
pub const MAX_SANDWICHED_DATA_TABLE_BYTES: usize = 8192;

/// Minimum byte length for a pointer-indexed custom `.tbl` text pool (`64 B`).
pub const MIN_CUSTOM_TBL_TEXT_BYTES: usize = 64;
/// Minimum number of contiguous entries in a pointer/offset-indexed custom `.tbl` text pool.
pub const MIN_CUSTOM_TBL_TEXT_ENTRIES: usize = 4;

/// Minimum byte length for a sandwiched or adjacent `text.gba-string-bank` gap (`64 B`).
pub const MIN_SANDWICHED_TEXT_BYTES: usize = 64;
/// Maximum byte length for a sandwiched or adjacent `text.gba-string-bank` gap (`8 KiB`).
pub const MAX_SANDWICHED_TEXT_BYTES: usize = 8192;

/// Minimum byte length for a pointer-anchored or adjacent `b4` small-int/index/LUT table (`64 B`).
pub const MIN_B4_SMALL_INT_TABLE_BYTES: usize = 64;
/// Maximum byte length for a pointer-anchored or adjacent `b4` small-int/index/LUT table (`16 KiB`).
pub const MAX_B4_SMALL_INT_TABLE_BYTES: usize = 16_384;
/// Maximum byte length for windowed edge-extension into `> 8 KiB` gaps (`16 KiB`).
pub const MAX_EDGE_EXTEND_BYTES: usize = 16_384;

/// GBA EWRAM bus range `[0x0200_0000, 0x0204_0000)`.
const EWRAM_BUS_START: u32 = 0x0200_0000;
const EWRAM_BUS_END: u32 = 0x0204_0000;
/// GBA IWRAM bus range `[0x0300_0000, 0x0300_8000)`.
const IWRAM_BUS_START: u32 = 0x0300_0000;
const IWRAM_BUS_END: u32 = 0x0300_8000;

/// A discovered unaligned pointer-bearing script / bytecode / struct bank (`rom.data-table`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnalignedPtrScriptBank {
    /// ROM file offset (4-byte aligned).
    pub offset: usize,
    /// Exact byte length (4-byte aligned, `>= 128`).
    pub size: usize,
    /// Number of valid non-overlapping `0x08/0x09xxxxxx` ROM pointers inside the span.
    pub pointer_count: usize,
}

/// A discovered pointer- or offset-indexed custom `.tbl` text pool (`text.gba-string-bank`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomTblTextPool {
    /// ROM file offset where the text pool begins.
    pub offset: usize,
    /// Exact byte length of the text pool (`>= 64`).
    pub size: usize,
    /// Number of indexed string entries in the pool.
    pub entry_count: usize,
    /// Dominant string terminator byte (`0x00`, `0xFF`, `0xFE`, or `0x0A`).
    pub terminator: u8,
}

// ---------------------------------------------------------------------------
// Shared Statistics & Strict Anti-Code Firewall
// ---------------------------------------------------------------------------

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

/// Compute `(distinct_bytes, top32_sum, max_single_byte_count)` for `bytes`.
fn byte_distribution_stats(bytes: &[u8]) -> (usize, usize, usize) {
    let mut counts = [0usize; 256];
    for &b in bytes {
        counts[b as usize] += 1;
    }
    let distinct = counts.iter().filter(|&&c| c > 0).count();
    counts.sort_unstable_by(|a, b| b.cmp(a));
    let max_c = counts[0];
    let top32: usize = counts[..32].iter().sum();
    (distinct, top32, max_c)
}

/// Detect dense Thumb-16 function bodies (including unrolled loops without PUSH/POP,
/// `POP {rN}; BX rN` agbcc epilogues, `CMP + Bcc` control-flow pairs, and `BL` calls)
/// inside a window (`>= 32 B`).
fn window_has_thumb_body_or_epilogue(sub: &[u8]) -> bool {
    if sub.len() < 32 {
        return false;
    }
    // Check both phase 0 and phase 1 for explicit Thumb prologues/epilogues/veneers
    // so odd-offset slices never dodge 2-byte aligned instruction checks.
    for phase in [0usize, 1] {
        let s = &sub[phase..];
        let hws = s.as_chunks::<2>().0;
        if hws.len() < 8 {
            continue;
        }
        let mut bl_pairs = 0usize;
        let mut bx_lr = 0usize;
        let mut pc_ldr = 0usize;
        let mut bx_nop_thunks = 0usize;
        for i in 0..hws.len() {
            let hw = u16::from_le_bytes(hws[i]);
            if hw == 0x4770 {
                bx_lr += 1;
            } else if (hw & 0xF800) == 0x4800 {
                pc_ldr += 1;
            }
            if i + 1 < hws.len() {
                let next = u16::from_le_bytes(hws[i + 1]);
                // GCC Thumb `__call_via_rX` thunk table: `BX rN; NOP` (`0x4700..0x4778` + `0x46C0`)
                if (hw & 0xFF87) == 0x4700 && next == 0x46C0 {
                    bx_nop_thunks += 1;
                }
                // GCC/agbcc Thumb epilogue: `POP {r0..r7}` (0xBC01..0xBCFF) followed by `BX r0..r7` (0x4700..0x4738)
                if (hw & 0xFF00) == 0xBC00
                    && (hw & 0x00FF) != 0
                    && (next & 0xFFC7) == 0x4700
                {
                    return true;
                }
                // Thumb `BL` pair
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
        if bx_nop_thunks >= 2
            || (bx_lr >= 1 && (pc_ldr >= 2 || bl_pairs >= 1))
            || (phase == 0 && bl_pairs >= 2)
            || (phase == 1 && bl_pairs >= 3)
        {
            return true;
        }
    }

    // Localized 64-byte (32-halfword) tail/stub check for dense Thumb literal-load + store/load
    // sequences (catches 32..64 B Thumb function starts at the edge of a 512 B pointer window).
    let hws_all = sub.as_chunks::<2>().0;
    if hws_all.len() >= 16 {
        let win_hw = 32usize;
        let step_hw = 16usize;
        let mut p = 0usize;
        while p < hws_all.len() {
            let end_p = (p + win_hw).min(hws_all.len());
            if end_p - p >= 16 {
                let mut loc_pc_ldr = 0usize;
                let mut loc_ldr_str = 0usize;
                for &hw_b in &hws_all[p..end_p] {
                    let hw = u16::from_le_bytes(hw_b);
                    if (hw & 0xF800) == 0x4800 {
                        loc_pc_ldr += 1;
                    } else if (hw & 0xE000) == 0x6000 {
                        loc_ldr_str += 1;
                    }
                }
                if loc_pc_ldr >= 4 && loc_ldr_str >= 3 {
                    return true;
                }
            }
            if end_p == hws_all.len() {
                break;
            }
            p += step_hw;
        }
    }

    // Phase-0 Thumb instruction-mix density check (catches unrolled Thumb bodies without PUSH/POP/BX/BL)
    let hws = sub.as_chunks::<2>().0;
    if hws.len() < 24 {
        return false;
    }
    let mut cmp_bcc_pairs = 0usize;
    let mut shift_extend_pairs = 0usize;
    let mut ldr_str = 0usize;
    let mut mov_cmp_imm = 0usize;
    let mut add_sub_mov = 0usize;
    let mut shift_imm = 0usize;
    let mut alu_hi = 0usize;
    let mut pc_ldr = 0usize;
    let mut br_any = 0usize;
    let mut core_thumb = 0usize;
    let mut same_hw = 0usize;
    let mut prev_hw: Option<u16> = None;

    for i in 0..hws.len() {
        let hw = u16::from_le_bytes(hws[i]);
        if prev_hw == Some(hw) {
            same_hw += 1;
        }
        prev_hw = Some(hw);

        let is_cmp = (hw & 0xF800) == 0x2800 || (hw & 0xFFC0) == 0x4280 || (hw & 0xFF00) == 0x4500;
        if is_cmp && i + 1 < hws.len() {
            let next = u16::from_le_bytes(hws[i + 1]);
            if (next & 0xF000) == 0xD000 && (next & 0x0F00) < 0x0E00 {
                cmp_bcc_pairs += 1;
            }
        }
        // Classic GCC/agbcc Thumb-16 u16/u8/i16/i8 shift-extend pair:
        // `LSL rD, rS, #16/#24` (0x04xx/0x06xx) followed by `LSR/ASR rD, rD, #16/#24` (0x0Cxx/0x0Exx/0x14xx/0x16xx)
        if i + 1 < hws.len() && (hw & 0xFC00) == 0x0400 {
            let next = u16::from_le_bytes(hws[i + 1]);
            let rd = hw & 0x7;
            if ((next & 0xFC00) == 0x0C00 || (next & 0xFC00) == 0x1400)
                && (next & 0x7) == rd
                && ((next >> 3) & 0x7) == rd
            {
                shift_extend_pairs += 1;
            }
        }

        if (hw & 0xE000) == 0x6000 || (hw & 0xF000) == 0x8000 || (hw & 0xF000) == 0x9000 {
            ldr_str += 1;
            core_thumb += 1;
        } else if (hw & 0xE000) == 0x2000 {
            mov_cmp_imm += 1;
            core_thumb += 1;
        } else if (hw & 0xF800) == 0x1800 {
            add_sub_mov += 1;
            core_thumb += 1;
        } else if (hw & 0xE000) == 0x0000 && hw != 0x0000 && (hw & 0x07C0) != 0 {
            shift_imm += 1;
            core_thumb += 1;
        } else if (hw & 0xF800) == 0x4000 {
            alu_hi += 1;
            core_thumb += 1;
        } else if (hw & 0xF800) == 0x4800 {
            pc_ldr += 1;
            core_thumb += 1;
        } else if (hw & 0xF000) == 0x5000 {
            ldr_str += 1;
            core_thumb += 1;
        } else if ((hw & 0xF000) == 0xD000 && (hw & 0x0F00) < 0x0E00) || (hw & 0xF800) == 0xE000 {
            br_any += 1;
            core_thumb += 1;
        }
    }

    let families = usize::from(ldr_str >= 4)
        + usize::from(mov_cmp_imm >= 3)
        + usize::from(add_sub_mov >= 2)
        + usize::from(shift_imm >= 3)
        + usize::from(alu_hi >= 2)
        + usize::from(pc_ldr >= 2)
        + usize::from(br_any >= 2);

    if same_hw * 100 < hws.len() * 15 {
        if shift_extend_pairs >= 2 && core_thumb * 100 >= hws.len() * 60 {
            return true;
        }
        if cmp_bcc_pairs >= 2 && ldr_str >= 3 && core_thumb * 100 >= hws.len() * 55 {
            return true;
        }
        if families >= 4
            && core_thumb * 100 >= hws.len() * 72
            && (ldr_str >= 6 || shift_imm + alu_hi >= 12)
        {
            return true;
        }
        if families >= 3
            && shift_imm + alu_hi >= 10
            && (shift_imm + alu_hi + mov_cmp_imm + add_sub_mov) * 100 >= hws.len() * 72
        {
            return true;
        }
        // Unrolled Thumb load/store + pointer-increment copy loop (`LDRH/STRH; ADD rN, #imm`)
        if ldr_str >= 12
            && mov_cmp_imm >= 8
            && (ldr_str + mov_cmp_imm) * 100 >= hws.len() * 88
        {
            return true;
        }
    }
    false
}

/// Extra strict anti-code check combining `low_entropy_struct`, `contiguous_typed_banks`,
/// and unaligned/short-window Thumb/ARM prologue & literal-pool rejection.
fn strict_region_has_code(slice: &[u8]) -> bool {
    if slice.len() < 16 {
        return false;
    }
    if region_has_code_signature(slice)
        || table_has_code_signature(slice)
        || le_region_has_code_signature(slice)
    {
        return true;
    }
    // Check 128-byte sliding windows (step 64) for localized Thumb/ARM stubs, unrolled
    // function bodies, & literal pools that might sit inside a larger gap.
    const SUB_WIN: usize = 128;
    const SUB_STEP: usize = 64;
    let mut pos = 0usize;
    while pos < slice.len() {
        let end = (pos + SUB_WIN).min(slice.len());
        let sub = &slice[pos..end];
        if sub.len() >= 32
            && (window_has_code_signature(sub)
                || le_block_has_code_signature(sub)
                || window_has_thumb_body_or_epilogue(sub))
        {
            return true;
        }
        if end == slice.len() {
            break;
        }
        pos += SUB_STEP;
    }
    false
}

/// Code-signature check tailored for custom-`.tbl` text pools (where high bytes `0xD5..0xEE`
/// can be ordinary lowercase letters, as in Pokémon Gen 3): checks sliding 256-byte windows
/// for explicit ARM32/Thumb16 prologues, epilogues, `POP {rN}; BX rN`, `BL` pairs, veneers,
/// and byte-3-asymmetric ARM `AL` streams without false-triggering on coincidental single
/// halfwords in multi-10 KiB dialogue banks.
fn text_window_has_code_signature(win: &[u8]) -> bool {
    if win.len() < 16 {
        return false;
    }
    let words = win.as_chunks::<4>().0;
    if words.len() >= 4 {
        let mut arm_pro_epi = 0usize;
        let mut arm_bx_any = 0usize;
        let mut lane_e = [0usize; 4];
        for &wb in words {
            let w = u32::from_le_bytes(wb);
            for lane in 0..4 {
                if (wb[lane] & 0xF0) == 0xE0 {
                    lane_e[lane] += 1;
                }
            }
            if (w & 0xFFFF_4000) == 0xE92D_4000
                || (w & 0xFFFF_8000) == 0xE8BD_8000
                || w == 0xE12F_FF1E
                || w == 0xE1A0_F00E
            {
                arm_pro_epi += 1;
            }
            if (w & 0xFFFF_FFF0) == 0xE12F_FF10 {
                arm_bx_any += 1;
            }
        }
        if arm_pro_epi >= 1 || arm_bx_any >= 2 {
            return true;
        }
        let avg_other = (lane_e[0] + lane_e[1] + lane_e[2]) / 3;
        if words.len() >= 16 && lane_e[3] * 100 >= words.len() * 45 && lane_e[3] >= avg_other * 2 + 4
        {
            return true;
        }
    }

    for phase in [0usize, 1] {
        let s = &win[phase..];
        let hws = s.as_chunks::<2>().0;
        if hws.len() < 8 {
            continue;
        }
        let mut push_lr = 0usize;
        let mut pop_pc = 0usize;
        let mut bx_lr = 0usize;
        let mut bl_pairs = 0usize;
        let mut bl_pairs_all = 0usize;
        let mut pc_ldr_bx = 0usize;
        let mut pc_ldr = 0usize;
        let mut ldr_str = 0usize;
        let mut sp_ldr_str = 0usize;
        let mut mov_reg = 0usize;
        let mut shift_imm = 0usize;
        let mut shift_add_pairs = 0usize;
        let mut cmp_bcc_pairs = 0usize;
        let mut uncond_b = 0usize;
        for i in 0..hws.len() {
            let hw = u16::from_le_bytes(hws[i]);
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
            } else if hw == 0x4770 {
                bx_lr += 1;
            } else if (hw & 0xF800) == 0x4800 {
                pc_ldr += 1;
            } else if (hw & 0xFFC0) == 0x1C00 {
                mov_reg += 1;
            } else if (hw & 0xE000) == 0x0000 && hw != 0x0000 && (hw & 0x07C0) != 0 {
                shift_imm += 1;
            } else if (hw & 0xE000) == 0x6000 || (hw & 0xF000) == 0x8000 {
                ldr_str += 1;
            } else if (hw & 0xF000) == 0x9000 {
                sp_ldr_str += 1;
            } else if (hw & 0xF800) == 0xE000 && hw != 0xE000 && hw != 0xE7FF {
                uncond_b += 1;
            }
            if i + 1 < hws.len() {
                let next = u16::from_le_bytes(hws[i + 1]);
                let is_cmp =
                    (hw & 0xF800) == 0x2800 || (hw & 0xFFC0) == 0x4280 || (hw & 0xFF00) == 0x4500;
                if is_cmp && (next & 0xF000) == 0xD000 && (next & 0x0F00) < 0x0E00 {
                    cmp_bcc_pairs += 1;
                }
                let shift_amt = (hw >> 6) & 0x1F;
                if (hw & 0xF800) == 0x0000
                    && (1..=3).contains(&shift_amt)
                    && (next & 0xFE00) == 0x1800
                {
                    let rd = hw & 0x7;
                    if (next & 0x7) == rd
                        && (((next >> 3) & 7) == rd || ((next >> 6) & 7) == rd)
                    {
                        shift_add_pairs += 1;
                    }
                }
                if (hw & 0xFF00) == 0xBC00
                    && (hw & 0x00FF) != 0
                    && (next & 0xFFC7) == 0x4700
                {
                    return true;
                }
                let hi_off = hw & 0x07FF;
                if (hw & 0xF800) == 0xF000
                    && (hi_off <= 0x01FF || hi_off >= 0x0600)
                    && (next & 0xF800) == 0xF800
                    && next != 0xFFFF
                    && !(hw == 0xF000 && next == 0xF800)
                {
                    bl_pairs_all += 1;
                    if next < 0xFF00 {
                        bl_pairs += 1;
                    }
                }
                if (hw & 0xF800) == 0x4800 {
                    let reg = (hw >> 8) & 0x7;
                    if next == (0x4700 | (reg << 3)) {
                        pc_ldr_bx += 1;
                    }
                }
            }
        }
        if (push_lr >= 1 && (pop_pc >= 1 || bx_lr >= 1 || bl_pairs_all >= 1))
            || (push_lr + pop_pc >= 3)
            || bx_lr >= 2
            || pc_ldr_bx >= 1
            || bl_pairs >= 3
            || (bl_pairs_all >= 3
                && (mov_reg + shift_imm + ldr_str + pc_ldr >= 2 || bl_pairs_all >= 6))
            || cmp_bcc_pairs >= 4
            || (cmp_bcc_pairs >= 3 && (uncond_b >= 1 || ldr_str >= 2 || pc_ldr >= 1))
            || (pc_ldr >= 4 && ldr_str >= 8)
            || (pc_ldr >= 4 && sp_ldr_str >= 3)
            || (pc_ldr >= 4 && uncond_b >= 3)
            || (shift_add_pairs >= 3 && pc_ldr >= 2)
        {
            return true;
        }
    }
    false
}

fn text_region_has_code_signature(slice: &[u8]) -> bool {
    const WIN: usize = 256;
    const STEP: usize = 128;
    if slice.len() <= WIN {
        return text_window_has_code_signature(slice);
    }
    let mut pos = 0usize;
    while pos < slice.len() {
        let end = (pos + WIN).min(slice.len());
        if text_window_has_code_signature(&slice[pos..end]) {
            return true;
        }
        if end == slice.len() {
            break;
        }
        pos += STEP;
    }
    false
}

#[inline]
fn target_is_non_padding(rom: &[u8], target_off: usize) -> bool {
    if target_off + 4 > rom.len() {
        return false;
    }
    let w = &rom[target_off..target_off + 4];
    w != [0x00, 0x00, 0x00, 0x00] && w != [0xFF, 0xFF, 0xFF, 0xFF]
}

// ---------------------------------------------------------------------------
// Scanner 1: Unaligned Pointer-Bearing Script / Bytecode / Struct Banks
// ---------------------------------------------------------------------------

struct UnalignedPtrStats {
    total_ptrs: usize,
    valid_nonpad: usize,
    distinct_targets: usize,
    aligned_ptrs: usize,
    aligned_odd_ptrs: usize,
    local_forward_ptrs: usize,
    trivial_b0_b1: usize,
    top2_1m_bank_hits: usize,
    top4_64k_page_hits: usize,
    near_2m_hits: usize,
}

fn analyze_unaligned_rom_ptrs(
    rom: &[u8],
    win_start: usize,
    win: &[u8],
    effective_rom_len: usize,
) -> UnalignedPtrStats {
    let min_bus = ROM_BUS_BASE.saturating_add(HEADER_SIZE as u32);
    let max_bus = ROM_BUS_BASE.saturating_add(effective_rom_len as u32);
    let local_lo = ROM_BUS_BASE.saturating_add(win_start as u32);
    let local_hi = local_lo.saturating_add(0x4000);

    let mut total_ptrs = 0usize;
    let mut valid_nonpad = 0usize;
    let mut aligned_ptrs = 0usize;
    let mut aligned_odd_ptrs = 0usize;
    let mut local_forward_ptrs = 0usize;
    let mut trivial_b0_b1 = 0usize;
    let mut near_2m_hits = 0usize;
    let mut distinct: HashSet<u32> = HashSet::new();
    let mut bank_1m_counts = [0usize; 32];
    let mut page_64k_counts = [0usize; 512];

    let mut i = 0usize;
    while i + 4 <= win.len() {
        let v = u32::from_le_bytes([win[i], win[i + 1], win[i + 2], win[i + 3]]);
        if v >= min_bus && v < max_bus {
            total_ptrs += 1;
            let abs_pos = win_start + i;
            if abs_pos.is_multiple_of(4) {
                aligned_ptrs += 1;
                if (v & 1) == 1 {
                    aligned_odd_ptrs += 1;
                }
            }
            if v >= local_lo && v < local_hi {
                local_forward_ptrs += 1;
            }
            if (win[i] == 0 && win[i + 1] == 0) || win[i] == win[i + 1] {
                trivial_b0_b1 += 1;
            }
            let target_off = (v - ROM_BUS_BASE) as usize;
            if target_is_non_padding(rom, target_off) {
                valid_nonpad += 1;
            }
            if target_off.abs_diff(abs_pos) <= 2 * 1024 * 1024 {
                near_2m_hits += 1;
            }
            let bank = (target_off >> 20).min(31);
            bank_1m_counts[bank] += 1;
            let page = (target_off >> 16).min(511);
            page_64k_counts[page] += 1;
            if distinct.len() < 256 {
                distinct.insert(v);
            }
            i += 4;
        } else {
            i += 1;
        }
    }

    bank_1m_counts.sort_unstable_by(|a, b| b.cmp(a));
    let top2_1m_bank_hits = bank_1m_counts[0] + bank_1m_counts[1];

    page_64k_counts.sort_unstable_by(|a, b| b.cmp(a));
    let top4_64k_page_hits: usize = page_64k_counts[..4].iter().sum();

    UnalignedPtrStats {
        total_ptrs,
        valid_nonpad,
        distinct_targets: distinct.len(),
        aligned_ptrs,
        aligned_odd_ptrs,
        local_forward_ptrs,
        trivial_b0_b1,
        top2_1m_bank_hits,
        top4_64k_page_hits,
        near_2m_hits,
    }
}

/// Returns `true` if `blk` looks like a smooth (including quiet/low-amplitude) signed
/// 8-bit PCM audio waveform oscillating smoothly across `0xFE/0xFF/0x00/0x01/0x02`.
fn is_smooth_signed_pcm8_waveform(blk: &[u8]) -> bool {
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

/// Evaluate whether a single window (`>= 128 B`) is a genuine unaligned pointer-bearing
/// script / bytecode / struct block (with strict anti-code and anti-incidental-`0x08` gates).
fn window_is_unaligned_ptr_script(
    rom: &[u8],
    win_start: usize,
    win: &[u8],
    effective_rom_len: usize,
) -> Option<usize> {
    let n = win.len();
    if n < MIN_UNALIGNED_PTR_SCRIPT_BYTES {
        return None;
    }
    if is_pure_padding_block(win) || is_repeating_fill_pattern(win) {
        return None;
    }
    let h = shannon_entropy(win);
    if !(1.2..7.0).contains(&h) {
        return None;
    }
    if strict_region_has_code(win)
        || looks_like_pcm8_block(win)
        || is_smooth_signed_pcm8_waveform(win)
    {
        return None;
    }

    let stats = analyze_unaligned_rom_ptrs(rom, win_start, win, effective_rom_len);
    // Density gate: >= 8 ptrs/KiB for >= 512 B (>= 4 ptrs), or >= 3 ptrs (>= 8/KiB) for 128..512 B.
    let density_ok = if n >= 512 {
        stats.total_ptrs >= 4 && stats.total_ptrs * 1024 >= n * 8
    } else {
        stats.total_ptrs >= 3 && stats.total_ptrs * 1024 >= n * 8
    };
    if !density_ok {
        return None;
    }

    let is_lower_density = stats.total_ptrs * 1024 < n * 12;

    // >= 80% of matched ROM pointers must land in non-padding ROM data (>= 85% for lower density).
    let min_nonpad_pct = if is_lower_density { 85 } else { 80 };
    if stats.valid_nonpad * 100 < stats.total_ptrs * min_nonpad_pct {
        return None;
    }

    // Require distinct pointer targets so repetitive patterns with `0x08` are rejected.
    let min_distinct = if n >= 256 || is_lower_density { 3 } else { 2 };
    if stats.distinct_targets < min_distinct {
        return None;
    }

    // Reject trivial repeating low-byte pairs (`00 00 08 08`, `10 10 08 08`, etc.).
    if stats.trivial_b0_b1 * 100 >= stats.total_ptrs * 45 {
        return None;
    }

    // CRITICAL Anti-Code Jump-Table / Thumb Function-Pointer Vtable Firewall:
    // Reject if >= 60% of 4-byte-aligned ROM pointers have the Thumb bit (LSB=1) set,
    // or if an aligned pointer array (>= 80% 4-byte aligned) points mostly forward within +16 KiB
    // (compiler switch jump table; unaligned bytecode scripts legitimately have local forward jumps).
    if stats.aligned_ptrs >= 3
        && stats.aligned_ptrs * 100 >= stats.total_ptrs * 60
        && stats.aligned_odd_ptrs * 100 >= stats.aligned_ptrs * 60
    {
        return None;
    }
    if stats.aligned_ptrs >= 4
        && stats.aligned_ptrs * 100 >= stats.total_ptrs * 80
        && stats.local_forward_ptrs * 100 >= stats.total_ptrs * 50
    {
        return None;
    }

    // Anti-incidental-`0x08` spatial locality & byte-spike gate:
    // Prevent false hits in 4bpp/8bpp tiles or compressed blocks where `0x08` is just
    // a frequent small byte value rather than a pointer high byte.
    let small_bytes = win.iter().filter(|&&b| b <= 0x1F).count();
    let c07 = win.iter().filter(|&&b| b == 0x07).count();
    let c08 = win.iter().filter(|&&b| b == 0x08).count();
    let c09 = win.iter().filter(|&&b| b == 0x09).count();
    let c0a = win.iter().filter(|&&b| b == 0x0A).count();
    let ptr_hi_count = if effective_rom_len > 16 * 1024 * 1024 {
        c08 + c09
    } else {
        c08
    };
    let neighbor_sum = c07 + c0a;

    // Require spatial clustering of pointer targets:
    // - For > 2 MiB ROMs: top-2 1 MiB banks hold >= 70% (>= 75% for lower density) OR top-4 64 KiB pages >= 55% (>= 60%).
    // - For <= 2 MiB ROMs: top-4 64 KiB pages hold >= 60% of targets AND pointer high byte
    //   must show a genuine spike over `0x07`/`0x0A` (or strong locality).
    let (min_bank_pct, min_page_pct) = if is_lower_density { (75, 60) } else { (70, 55) };
    let clustered = if effective_rom_len > 2 * 1024 * 1024 {
        stats.top2_1m_bank_hits * 100 >= stats.total_ptrs * min_bank_pct
            || stats.top4_64k_page_hits * 100 >= stats.total_ptrs * min_page_pct
    } else {
        stats.top4_64k_page_hits * 100 >= stats.total_ptrs * 60
            && (ptr_hi_count * 2 > neighbor_sum + 2 || stats.near_2m_hits == stats.total_ptrs)
    };
    if !clustered {
        return None;
    }

    // If window is dominated by small bytes (`0x00..=0x1F >= 65%`, or `>= 55%` for lower density),
    // require strong 64 KiB page clustering AND a clear `0x08`/`0x09` spike over `0x07`/`0x0A`
    // so sparse 4bpp tiles/bitmaps never slip through.
    let small_byte_pct = if is_lower_density { 55 } else { 65 };
    if small_bytes * 100 >= n * small_byte_pct
        && (stats.top4_64k_page_hits * 100 < stats.total_ptrs * 70
            || ptr_hi_count <= neighbor_sum)
    {
        return None;
    }

    Some(stats.total_ptrs)
}

/// Scan an unclaimed byte range `[range_start, range_end)` for unaligned pointer-bearing
/// script / bytecode / struct banks (`rom.data-table`).
#[must_use]
pub fn scan_unaligned_ptr_scripts_in_range(
    rom: &[u8],
    range_start: usize,
    range_end: usize,
) -> Vec<UnalignedPtrScriptBank> {
    let effective_len = rom.len().min(MAX_ROM_SIZE);
    let start = range_start.max(MIN_V2_SCAN_OFFSET);
    let end = range_end.min(effective_len);
    let start_aligned = (start.saturating_add(3)) & !3;
    let end_aligned = end & !3;
    if end_aligned <= start_aligned || end_aligned - start_aligned < MIN_UNALIGNED_PTR_SCRIPT_BYTES {
        return Vec::new();
    }

    let mut out = Vec::new();
    let gap_len = end_aligned - start_aligned;

    // Small gap (128..512 B): evaluate directly as a single window.
    if gap_len < 512 {
        let slice = &rom[start_aligned..end_aligned];
        if let Some(ptrs) =
            window_is_unaligned_ptr_script(rom, start_aligned, slice, effective_len)
        {
            out.push(UnalignedPtrScriptBank {
                offset: start_aligned,
                size: gap_len,
                pointer_count: ptrs,
            });
        }
        return out;
    }

    // Larger gap (>= 512 B): scan in 512 B windows (step 256 B) and merge adjacent valid
    // windows while strictly stopping at any code-bearing or high-entropy sub-window.
    const WIN: usize = 512;
    const STEP: usize = 256;

    let mut accepted_spans: Vec<(usize, usize)> = Vec::new();
    let mut pos = start_aligned;
    while pos + WIN <= end_aligned {
        let win = &rom[pos..pos + WIN];
        if window_is_unaligned_ptr_script(rom, pos, win, effective_len).is_some() {
            if let Some(last) = accepted_spans.last_mut() {
                if pos <= last.1
                    || (pos - last.1 <= 256
                        && !strict_region_has_code(&rom[last.1..pos])
                        && !is_pure_padding_block(&rom[last.1..pos])
                        && shannon_entropy(&rom[last.1..pos]) < 7.0)
                {
                    last.1 = pos + WIN;
                } else {
                    accepted_spans.push((pos, pos + WIN));
                }
            } else {
                accepted_spans.push((pos, pos + WIN));
            }
        }
        pos += STEP;
    }

    // Check trailing tail (`128..512 B`) if aligned and not already covered.
    let tail_start = accepted_spans.last().map_or(start_aligned, |&(_, e)| e);
    if end_aligned > tail_start && end_aligned - tail_start >= MIN_UNALIGNED_PTR_SCRIPT_BYTES {
        let tail = &rom[tail_start..end_aligned];
        if tail.len() < 512
            && window_is_unaligned_ptr_script(rom, tail_start, tail, effective_len).is_some()
        {
            if let Some(last) = accepted_spans.last_mut() {
                if last.1 == tail_start {
                    last.1 = end_aligned;
                } else {
                    accepted_spans.push((tail_start, end_aligned));
                }
            } else {
                accepted_spans.push((tail_start, end_aligned));
            }
        }
    }

    for (mut s, mut e) in accepted_spans {
        // Trim leading/trailing 4-byte pure 0x00 or 0xFF padding runs (>= 16 B).
        while s + 16 <= e
            && (rom[s..s + 16].iter().all(|&b| b == 0x00)
                || rom[s..s + 16].iter().all(|&b| b == 0xFF))
        {
            s += 4;
        }
        while e >= s + 16
            && (rom[e - 16..e].iter().all(|&b| b == 0x00)
                || rom[e - 16..e].iter().all(|&b| b == 0xFF))
        {
            e -= 4;
        }
        let len = e.saturating_sub(s);
        if len < MIN_UNALIGNED_PTR_SCRIPT_BYTES {
            continue;
        }
        let slice = &rom[s..e];
        if strict_region_has_code(slice) || is_pure_padding_block(slice) {
            continue;
        }
        let stats = analyze_unaligned_rom_ptrs(rom, s, slice, effective_len);
        if stats.total_ptrs >= 3 && stats.valid_nonpad * 100 >= stats.total_ptrs * 80 {
            out.push(UnalignedPtrScriptBank {
                offset: s,
                size: len,
                pointer_count: stats.total_ptrs,
            });
        }
    }

    out
}

// ---------------------------------------------------------------------------
// Scanner 2: Sandwiched & Single-Sided Adjacent `rom.data-table` Bridging
//            + Pointer-Anchored `b4` Small-Int/Index/LUT Tables
// ---------------------------------------------------------------------------

/// Build a compact bitset of all 4-byte-aligned ROM offsets referenced by a
/// `0x08/0x09xxxxxx` pointer anywhere in `rom[HEADER_SIZE..]`.
#[must_use]
pub fn collect_rom_ptr_target_bitset(rom: &[u8]) -> Vec<u64> {
    let effective_len = rom.len().min(MAX_ROM_SIZE);
    let num_words = effective_len / 4;
    let mut bitset = vec![0u64; num_words.div_ceil(64)];
    if effective_len <= HEADER_SIZE + 4 {
        return bitset;
    }
    let min_bus = ROM_BUS_BASE.saturating_add(MIN_V2_SCAN_OFFSET as u32);
    let max_bus = ROM_BUS_BASE.saturating_add(effective_len as u32);
    let words = rom[HEADER_SIZE..effective_len].as_chunks::<4>().0;
    for &wb in words {
        let v = u32::from_le_bytes(wb);
        if v >= min_bus && v < max_bus && (v & 3) == 0 {
            let idx = ((v - ROM_BUS_BASE) as usize) >> 2;
            bitset[idx >> 6] |= 1u64 << (idx & 63);
        }
    }
    bitset
}

/// Check if 4-byte-aligned offset `off` is directly referenced by a ROM pointer in `bitset`.
#[inline]
#[must_use]
pub fn is_rom_ptr_target(bitset: &[u64], off: usize) -> bool {
    if !off.is_multiple_of(4) {
        return false;
    }
    let idx = off >> 2;
    bitset
        .get(idx >> 6)
        .is_some_and(|&word| (word & (1u64 << (idx & 63))) != 0)
}

/// Returns `true` if `slice` contains any contiguous pure `0x00` or `0xFF` padding run
/// of at least `max_run` bytes.
fn has_long_padding_run(slice: &[u8], max_run: usize) -> bool {
    let mut z_run = 0usize;
    let mut f_run = 0usize;
    for &b in slice {
        if b == 0x00 {
            z_run += 1;
            f_run = 0;
            if z_run >= max_run {
                return true;
            }
        } else if b == 0xFF {
            f_run += 1;
            z_run = 0;
            if f_run >= max_run {
                return true;
            }
        } else {
            z_run = 0;
            f_run = 0;
        }
    }
    false
}

/// Returns `true` if `slice` has substantial Shift-JIS 2-byte lead-byte density (`>= 18%`),
/// which naturally widens trail-byte spread (`top32` around `60..72%`).
fn has_sjis_lead_density(slice: &[u8]) -> bool {
    if slice.is_empty() {
        return false;
    }
    let leads = slice
        .iter()
        .filter(|&&b| (0x81..=0x84).contains(&b) || (0x88..=0x9F).contains(&b))
        .count();
    leads * 100 >= slice.len() * 18
}

/// Validate a `64 B ..= 8 KiB` gap directly sandwiched between two verified
/// `rom.data-table` entries, returning `(aligned_offset, aligned_size)` if valid.
#[must_use]
pub fn validate_sandwiched_data_table_gap(
    rom: &[u8],
    gap_start: usize,
    gap_end: usize,
) -> Option<(usize, usize)> {
    validate_adjacent_data_table_gap(rom, gap_start, gap_end, true)
}

/// Validate a `64 B ..= 8 KiB` gap touching a verified `rom.data-table` entry on
/// both sides (`is_double_sided == true`) or at least one side (`is_double_sided == false`),
/// returning `(aligned_offset, aligned_size)` if valid.
#[must_use]
pub fn validate_adjacent_data_table_gap(
    rom: &[u8],
    gap_start: usize,
    gap_end: usize,
    is_double_sided: bool,
) -> Option<(usize, usize)> {
    let effective_len = rom.len().min(MAX_ROM_SIZE);
    let s = (gap_start.max(MIN_V2_SCAN_OFFSET).saturating_add(3)) & !3;
    let e = gap_end.min(effective_len) & !3;
    if e <= s {
        return None;
    }
    let len = e - s;
    if !(MIN_SANDWICHED_DATA_TABLE_BYTES..=MAX_SANDWICHED_DATA_TABLE_BYTES).contains(&len) {
        return None;
    }
    let slice = &rom[s..e];

    // Non-padding (allowing genuine 0xFF-heavy sparse masks/tables without >=256B pure pad runs),
    // bounded entropy, strict anti-code firewall, not ASCII prose or PCM8.
    if has_long_padding_run(slice, 256) || is_repeating_fill_pattern(slice) {
        return None;
    }
    let h = shannon_entropy(slice);
    if !(0.5..6.8).contains(&h) {
        return None;
    }
    if strict_region_has_code(slice)
        || is_ascii_text_block(slice)
        || looks_like_pcm8_block(slice)
        || is_smooth_signed_pcm8_waveform(slice)
    {
        return None;
    }

    let (distinct, _, max_c) = byte_distribution_stats(slice);
    if distinct < 3 || max_c * 100 >= len * 94 {
        return None;
    }

    // Reject Thumb function-pointer vtables (4-byte aligned odd ROM pointers) and switch tables.
    let min_bus = ROM_BUS_BASE.saturating_add(HEADER_SIZE as u32);
    let max_bus = ROM_BUS_BASE.saturating_add(effective_len as u32);
    let local_lo = ROM_BUS_BASE.saturating_add(s as u32);
    let local_hi = local_lo.saturating_add(0x4000);
    let mut rom_ptrs = 0usize;
    let mut valid_rom_ptrs = 0usize;
    let mut wram_ptrs = 0usize;
    let mut odd_rom_ptrs = 0usize;
    let mut local_fwd_ptrs = 0usize;
    let mut small_u32_hi = 0usize;
    let words = slice.as_chunks::<4>().0;
    for &wb in words {
        let v = u32::from_le_bytes(wb);
        if (min_bus..max_bus).contains(&v) {
            rom_ptrs += 1;
            if (v & 1) == 1 {
                odd_rom_ptrs += 1;
            }
            if v >= local_lo && v < local_hi {
                local_fwd_ptrs += 1;
            }
            let target_off = (v - ROM_BUS_BASE) as usize;
            if target_is_non_padding(rom, target_off) {
                valid_rom_ptrs += 1;
            }
        } else if (EWRAM_BUS_START..EWRAM_BUS_END).contains(&v)
            || (IWRAM_BUS_START..IWRAM_BUS_END).contains(&v)
        {
            wram_ptrs += 1;
        }
        if (wb[2] == 0x00 && wb[3] == 0x00) || (wb[2] == 0xFF && wb[3] == 0xFF) {
            small_u32_hi += 1;
        }
    }
    if (rom_ptrs >= 3 && odd_rom_ptrs * 100 >= rom_ptrs * 60)
        || (!is_double_sided && rom_ptrs == 2 && odd_rom_ptrs == 2)
        || (!is_double_sided && rom_ptrs >= 4 && local_fwd_ptrs * 100 >= rom_ptrs * 50)
    {
        return None;
    }

    // Check unaligned ROM pointers as well (catches `64..255 B` unaligned pointer scripts
    // touching a verified `rom.data-table`!).
    let ustats = analyze_unaligned_rom_ptrs(rom, s, slice, effective_len);
    if ustats.aligned_ptrs >= 3
        && ustats.aligned_ptrs * 100 >= ustats.total_ptrs * 60
        && ustats.aligned_odd_ptrs * 100 >= ustats.aligned_ptrs * 60
    {
        return None;
    }
    let has_unaligned_ptrs = ustats.total_ptrs >= 2
        && ustats.valid_nonpad * 100 >= ustats.total_ptrs * 80
        && ustats.distinct_targets >= 2
        && ustats.trivial_b0_b1 * 100 < ustats.total_ptrs * 50;

    // Structural table/record/LUT/pointer consistency check:
    let pairs = slice.as_chunks::<2>().0;
    let small_hi = pairs
        .iter()
        .filter(|&&[_, hi]| hi == 0x00 || hi == 0xFF || hi < 0x20)
        .count();

    if is_double_sided {
        let has_ptrs = rom_ptrs + wram_ptrs >= 2 || has_unaligned_ptrs;
        let has_u16_struct = !pairs.is_empty() && small_hi * 100 >= pairs.len() * 45;
        let has_low_ent_struct = h < 5.6 && distinct >= 4;
        if has_ptrs || has_u16_struct || has_low_ent_struct {
            Some((s, len))
        } else {
            None
        }
    } else {
        // Single-sided adjacent `rom.data-table`: stricter structural evidence.
        let has_ptrs = (valid_rom_ptrs + wram_ptrs >= 2 && valid_rom_ptrs * 100 >= rom_ptrs * 75)
            || has_unaligned_ptrs;
        let has_u16_struct = h < 5.8 && !pairs.is_empty() && small_hi * 100 >= pairs.len() * 55;
        let has_u32_struct = h < 5.8 && !words.is_empty() && small_u32_hi * 100 >= words.len() * 55;
        let has_low_ent_struct = h < 4.8 && distinct >= 4;
        if has_ptrs || has_u16_struct || has_u32_struct || has_low_ent_struct {
            Some((s, len))
        } else {
            None
        }
    }
}

/// Validate a ROM-pointer-anchored or adjacent `64..=8192 B` `b4` low-entropy 16-bit/32-bit
/// small-int/index/LUT or sparse-mask table (`rom.data-table`), returning `(aligned_offset, aligned_size)`.
#[must_use]
pub fn validate_b4_small_int_table_gap(
    rom: &[u8],
    gap_start: usize,
    gap_end: usize,
) -> Option<(usize, usize)> {
    validate_b4_table_internal(rom, gap_start, gap_end, true)
}

/// Validate a standalone (unanchored) `256..=8192 B` `b4` low-entropy 16-bit/32-bit
/// small-int/index/LUT or `0xFF`-heavy sparse-mask table (`rom.data-table`).
#[must_use]
pub fn validate_standalone_b4_table_gap(
    rom: &[u8],
    gap_start: usize,
    gap_end: usize,
) -> Option<(usize, usize)> {
    validate_b4_table_internal(rom, gap_start, gap_end, false)
}

fn validate_b4_table_internal(
    rom: &[u8],
    gap_start: usize,
    gap_end: usize,
    is_anchored: bool,
) -> Option<(usize, usize)> {
    let effective_len = rom.len().min(MAX_ROM_SIZE);
    let s = (gap_start.max(MIN_V2_SCAN_OFFSET).saturating_add(3)) & !3;
    let e = gap_end.min(effective_len) & !3;
    if e <= s {
        return None;
    }
    let len = e - s;
    let min_len = if is_anchored {
        MIN_B4_SMALL_INT_TABLE_BYTES
    } else {
        256
    };
    if !(min_len..=MAX_B4_SMALL_INT_TABLE_BYTES).contains(&len) {
        return None;
    }
    let slice = &rom[s..e];

    let ff_count_pre = slice.iter().filter(|&&b| b == 0xFF).count();
    let max_pad_run = if ff_count_pre * 100 >= len * 65 { 512 } else { 256 };
    if has_long_padding_run(slice, max_pad_run) || is_repeating_fill_pattern(slice) {
        return None;
    }
    let h = shannon_entropy(slice);
    let max_h = if is_anchored { 3.8 } else { 3.5 };
    if !(0.5..max_h).contains(&h) {
        return None;
    }
    if strict_region_has_code(slice)
        || is_ascii_text_block(slice)
        || looks_like_pcm8_block(slice)
        || is_smooth_signed_pcm8_waveform(slice)
    {
        return None;
    }

    let (distinct, _, max_c) = byte_distribution_stats(slice);
    if distinct < 3 || max_c * 100 >= len * 94 {
        return None;
    }

    // Reject Thumb function-pointer vtables.
    let min_bus = ROM_BUS_BASE.saturating_add(HEADER_SIZE as u32);
    let max_bus = ROM_BUS_BASE.saturating_add(effective_len as u32);
    let words = slice.as_chunks::<4>().0;
    let mut rom_ptrs = 0usize;
    let mut odd_rom_ptrs = 0usize;
    let mut small_u32_hi = 0usize;
    for &wb in words {
        let v = u32::from_le_bytes(wb);
        if (min_bus..max_bus).contains(&v) {
            rom_ptrs += 1;
            if (v & 1) == 1 {
                odd_rom_ptrs += 1;
            }
        }
        if (wb[2] == 0x00 && wb[3] == 0x00) || (wb[2] == 0xFF && wb[3] == 0xFF) {
            small_u32_hi += 1;
        }
    }
    if rom_ptrs >= 2 && odd_rom_ptrs * 100 >= rom_ptrs * 60 {
        return None;
    }

    let pairs = slice.as_chunks::<2>().0;
    let ff_count = slice.iter().filter(|&&b| b == 0xFF).count();
    let is_ff_sparse_mask = h < 2.5 && distinct >= 4 && ff_count * 100 >= len * 65;

    if is_anchored {
        let small_u16_hi = pairs
            .iter()
            .filter(|&&[_, hi]| hi == 0x00 || hi == 0xFF || hi <= 0x0F)
            .count();
        let is_u16_small_int = !pairs.is_empty() && small_u16_hi * 100 >= pairs.len() * 65;
        let is_u32_small_int = !words.is_empty() && small_u32_hi * 100 >= words.len() * 65;
        if is_u16_small_int || is_u32_small_int || is_ff_sparse_mask {
            Some((s, len))
        } else {
            None
        }
    } else {
        // Standalone unanchored `b4`: strictly `0x00`/`0xFF` high bytes (no 0x01..0x0F tilemap
        // attributes) or `0xFF`-heavy sparse mask.
        let strict_u16_hi = pairs
            .iter()
            .filter(|&&[_, hi]| hi == 0x00 || hi == 0xFF)
            .count();
        let is_u16_small_int = !pairs.is_empty() && strict_u16_hi * 100 >= pairs.len() * 72;
        let is_u32_small_int = !words.is_empty() && small_u32_hi * 100 >= words.len() * 72;
        if is_u16_small_int || is_u32_small_int || is_ff_sparse_mask {
            Some((s, len))
        } else {
            None
        }
    }
}

/// Scan a larger unclaimed gap (`> 8 KiB`) in sliding `512 B` windows (step `256 B`)
/// for strict `b4` (`0.5 <= H < 3.5`) small-int/index/LUT or `0xFF`-heavy sparse-mask tables,
/// merging adjacent valid windows.
#[must_use]
pub fn scan_b4_tables_in_large_gap(
    rom: &[u8],
    gap_start: usize,
    gap_end: usize,
) -> Vec<(usize, usize)> {
    const WIN: usize = 512;
    const STEP: usize = 256;
    let effective_len = rom.len().min(MAX_ROM_SIZE);
    let s = (gap_start.max(MIN_V2_SCAN_OFFSET).saturating_add(3)) & !3;
    let e = gap_end.min(effective_len) & !3;
    if e <= s || e - s < WIN {
        return Vec::new();
    }
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut pos = s;
    while pos + WIN <= e {
        if validate_b4_table_internal(rom, pos, pos + WIN, false).is_some() {
            if let Some(last) = spans.last_mut() {
                if pos <= last.1 {
                    last.1 = pos + WIN;
                } else {
                    spans.push((pos, pos + WIN));
                }
            } else {
                spans.push((pos, pos + WIN));
            }
        }
        pos += STEP;
    }
    spans
        .into_iter()
        .filter_map(|(a, b)| {
            let sl = &rom[a..b];
            if !strict_region_has_code(sl) && !has_long_padding_run(sl, 256) {
                Some((a, b - a))
            } else {
                None
            }
        })
        .collect()
}

/// Validate a ROM-pointer-anchored `64 B ..= 4 KiB` `b3d`/`b4` structured table
/// (`rom.data-table`) where `gap_start` is directly referenced by a `0x08/0x09xxxxxx` pointer.
#[must_use]
pub fn validate_ptr_anchored_data_table_gap(
    rom: &[u8],
    gap_start: usize,
    gap_end: usize,
) -> Option<(usize, usize)> {
    let effective_len = rom.len().min(MAX_ROM_SIZE);
    let s = (gap_start.max(MIN_V2_SCAN_OFFSET).saturating_add(3)) & !3;
    let e = gap_end.min(effective_len) & !3;
    if e <= s {
        return None;
    }
    let len = e - s;
    if !(MIN_B4_SMALL_INT_TABLE_BYTES..=4096).contains(&len) {
        return None;
    }
    let slice = &rom[s..e];
    if has_long_padding_run(slice, 256) || is_repeating_fill_pattern(slice) {
        return None;
    }
    let h = shannon_entropy(slice);
    if !(0.5..6.4).contains(&h) {
        return None;
    }
    if strict_region_has_code(slice)
        || is_ascii_text_block(slice)
        || looks_like_pcm8_block(slice)
        || is_smooth_signed_pcm8_waveform(slice)
    {
        return None;
    }
    let (distinct, _, max_c) = byte_distribution_stats(slice);
    if distinct < 3 || max_c * 100 >= len * 94 {
        return None;
    }

    let min_bus = ROM_BUS_BASE.saturating_add(HEADER_SIZE as u32);
    let max_bus = ROM_BUS_BASE.saturating_add(effective_len as u32);
    let local_lo = ROM_BUS_BASE.saturating_add(s as u32);
    let local_hi = local_lo.saturating_add(0x4000);
    let words = slice.as_chunks::<4>().0;
    let mut rom_ptrs = 0usize;
    let mut valid_rom_ptrs = 0usize;
    let mut wram_ptrs = 0usize;
    let mut odd_rom_ptrs = 0usize;
    let mut local_fwd_ptrs = 0usize;
    let mut small_u32_hi = 0usize;
    for &wb in words {
        let v = u32::from_le_bytes(wb);
        if (min_bus..max_bus).contains(&v) {
            rom_ptrs += 1;
            if (v & 1) == 1 {
                odd_rom_ptrs += 1;
            }
            if v >= local_lo && v < local_hi {
                local_fwd_ptrs += 1;
            }
            let target_off = (v - ROM_BUS_BASE) as usize;
            if target_is_non_padding(rom, target_off) {
                valid_rom_ptrs += 1;
            }
        } else if (EWRAM_BUS_START..EWRAM_BUS_END).contains(&v)
            || (IWRAM_BUS_START..IWRAM_BUS_END).contains(&v)
        {
            wram_ptrs += 1;
        }
        if (wb[2] == 0x00 && wb[3] == 0x00) || (wb[2] == 0xFF && wb[3] == 0xFF) {
            small_u32_hi += 1;
        }
    }
    if (rom_ptrs >= 2 && odd_rom_ptrs * 100 >= rom_ptrs * 60)
        || (rom_ptrs >= 4 && local_fwd_ptrs * 100 >= rom_ptrs * 50)
    {
        return None;
    }

    let pairs = slice.as_chunks::<2>().0;
    let small_u16_hi = pairs
        .iter()
        .filter(|&&[_, hi]| hi == 0x00 || hi == 0xFF || hi <= 0x0F)
        .count();
    let ff_count = slice.iter().filter(|&&b| b == 0xFF).count();

    let has_ptrs = valid_rom_ptrs + wram_ptrs >= 2 && valid_rom_ptrs * 100 >= rom_ptrs * 80;
    let is_u16_struct = !pairs.is_empty() && small_u16_hi * 100 >= pairs.len() * 65;
    let is_u32_struct = !words.is_empty() && small_u32_hi * 100 >= words.len() * 65;
    let is_ff_mask = h < 2.5 && distinct >= 4 && ff_count * 100 >= len * 65;

    if has_ptrs || is_u16_struct || is_u32_struct || is_ff_mask {
        Some((s, len))
    } else {
        None
    }
}

/// Windowed edge-extension into a `> 8 KiB` gap touching a verified `rom.data-table` on
/// `from_left` (`true` = extends right from `gap_start`; `false` = extends left from `gap_end`).
/// Extends in `512 B` chunks up to `MAX_EDGE_EXTEND_BYTES`, stopping at the first failing chunk.
#[must_use]
pub fn extend_data_table_edge(
    rom: &[u8],
    gap_start: usize,
    gap_end: usize,
    from_left: bool,
) -> Option<(usize, usize)> {
    const CHUNK: usize = 512;
    let effective_len = rom.len().min(MAX_ROM_SIZE);
    let s = (gap_start.max(MIN_V2_SCAN_OFFSET).saturating_add(3)) & !3;
    let e = gap_end.min(effective_len) & !3;
    if e <= s || e - s < CHUNK {
        return None;
    }
    let max_ext = (e - s).min(MAX_EDGE_EXTEND_BYTES);
    let mut ext = 0usize;
    if from_left {
        while ext + CHUNK <= max_ext {
            if validate_adjacent_data_table_gap(rom, s + ext, s + ext + CHUNK, false).is_some() {
                ext += CHUNK;
            } else {
                break;
            }
        }
        if ext >= CHUNK {
            Some((s, ext))
        } else {
            None
        }
    } else {
        while ext + CHUNK <= max_ext {
            if validate_adjacent_data_table_gap(rom, e - ext - CHUNK, e - ext, false).is_some() {
                ext += CHUNK;
            } else {
                break;
            }
        }
        if ext >= CHUNK {
            Some((e - ext, ext))
        } else {
            None
        }
    }
}

/// Windowed edge-extension into a `> 8 KiB` gap touching a verified text bank on
/// `from_left` (`true` = extends right from `gap_start`; `false` = extends left from `gap_end`).
#[must_use]
pub fn extend_text_edge(
    rom: &[u8],
    gap_start: usize,
    gap_end: usize,
    from_left: bool,
) -> Option<(usize, usize)> {
    const CHUNK: usize = 512;
    let effective_len = rom.len().min(MAX_ROM_SIZE);
    let s = gap_start.max(MIN_V2_SCAN_OFFSET);
    let e = gap_end.min(effective_len);
    if e <= s || e - s < CHUNK {
        return None;
    }
    let max_ext = (e - s).min(MAX_EDGE_EXTEND_BYTES);
    let mut ext = 0usize;
    if from_left {
        while ext + CHUNK <= max_ext {
            if validate_adjacent_text_gap(rom, s + ext, s + ext + CHUNK, false).is_some() {
                ext += CHUNK;
            } else {
                break;
            }
        }
        if ext >= CHUNK && validate_custom_tbl_text_slice(&rom[s..s + ext]).is_ok() {
            Some((s, ext))
        } else {
            None
        }
    } else {
        while ext + CHUNK <= max_ext {
            if validate_adjacent_text_gap(rom, e - ext - CHUNK, e - ext, false).is_some() {
                ext += CHUNK;
            } else {
                break;
            }
        }
        if ext >= CHUNK && validate_custom_tbl_text_slice(&rom[e - ext..e]).is_ok() {
            Some((e - ext, ext))
        } else {
            None
        }
    }
}

// ---------------------------------------------------------------------------
// Scanner 3: Pointer-Indexed Custom `.tbl` Text Pools (`text.gba-string-bank`)
// ---------------------------------------------------------------------------

/// Validate a custom-`.tbl` or sandwiched `text.gba-string-bank` slice for `gbakit map verify`.
pub fn validate_custom_tbl_text_slice(slice: &[u8]) -> Result<(), String> {
    if slice.len() < MIN_CUSTOM_TBL_TEXT_BYTES {
        return Err(format!(
            "custom-tbl text slice too short ({} < {} bytes)",
            slice.len(),
            MIN_CUSTOM_TBL_TEXT_BYTES
        ));
    }
    if is_pure_padding_block(slice) || is_repeating_fill_pattern(slice) {
        return Err("custom-tbl text slice is padding/repeating fill".to_string());
    }
    let h = shannon_entropy(slice);
    if !(2.0..=6.0).contains(&h) {
        return Err(format!(
            "custom-tbl text entropy {h:.3} outside [2.0, 6.0]"
        ));
    }
    if text_region_has_code_signature(slice) {
        return Err("custom-tbl text slice contains ARM/Thumb code signature".to_string());
    }
    let (distinct, top32, max_c) = byte_distribution_stats(slice);
    let min_top32 = if has_sjis_lead_density(slice) { 60 } else { 72 };
    if distinct < 8 || max_c * 100 >= slice.len() * 65 || top32 * 100 < slice.len() * min_top32 {
        return Err("custom-tbl text slice failed Zipfian glyph distribution check".to_string());
    }
    Ok(())
}

/// Evaluate a list of strictly monotonic target ROM offsets `[t0, t1, ..., tk]`
/// to determine if they index a contiguous custom-`.tbl` string pool sharing a single
/// terminator byte (`0x00`, `0xFF`, `0xFE`, or `0x0A`) at `next_ptr - 1` on `>= 85%` of entries.
fn validate_indexed_custom_tbl_pool(
    rom: &[u8],
    targets: &[usize],
    effective_rom_len: usize,
) -> Option<CustomTblTextPool> {
    if targets.len() < MIN_CUSTOM_TBL_TEXT_ENTRIES {
        return None;
    }
    // Reject Thumb function-pointer tables (`addr | 1` on >= 75% of entries).
    let odd_targets = targets.iter().filter(|&&t| (t & 1) == 1).count();
    if odd_targets * 100 >= targets.len() * 75 {
        return None;
    }
    let mut term_counts = [0usize; 256];
    let mut distinct_lens: HashSet<usize> = HashSet::new();
    for pair in targets.windows(2) {
        let a = pair[0];
        let b = pair[1];
        if b <= a || b - a > 1024 || b > effective_rom_len {
            return None;
        }
        let tb = rom[b - 1];
        term_counts[tb as usize] += 1;
        distinct_lens.insert(b - a);
    }

    // Require variable-length entries (>= 3 distinct lengths for >= 8 strings,
    // >= 2 distinct lengths for compact 4..7-string pools) so fixed-stride binary
    // struct arrays are never misclassified as custom-`.tbl` dialogue.
    let min_distinct_lens = if targets.len() >= 8 { 3 } else { 2 };
    if distinct_lens.len() < min_distinct_lens {
        return None;
    }

    let transitions = targets.len() - 1;
    let mut best_term = 0u8;
    let mut best_count = 0usize;
    for &cand in &[0x00u8, 0xFFu8, 0xFEu8, 0xFDu8, 0x0Au8] {
        if term_counts[cand as usize] > best_count {
            best_count = term_counts[cand as usize];
            best_term = cand;
        }
    }
    if best_count * 100 < transitions * 85 {
        return None;
    }

    let pool_start = targets[0];
    let last_start = *targets.last()?;
    if pool_start < MIN_V2_SCAN_OFFSET || last_start >= effective_rom_len {
        return None;
    }

    // Extend final entry to its matching terminator byte (up to 512 B).
    let max_last_end = (last_start + 512).min(effective_rom_len);
    let pool_end = rom[last_start..max_last_end]
        .iter()
        .position(|&b| b == best_term)
        .map_or(last_start, |rel| last_start + rel + 1);

    let pool_len = pool_end.saturating_sub(pool_start);
    if pool_len < MIN_CUSTOM_TBL_TEXT_BYTES || pool_end > effective_rom_len {
        return None;
    }
    let pool = &rom[pool_start..pool_end];

    // Strict entropy, anti-code, anti-pointer-cluster, and Zipfian glyph distribution gates.
    let h = shannon_entropy(pool);
    if !(2.0..=5.8).contains(&h) {
        return None;
    }
    if is_pure_padding_block(pool)
        || is_repeating_fill_pattern(pool)
        || text_region_has_code_signature(pool)
        || has_rom_pointer_cluster(pool, effective_rom_len)
        || looks_like_pcm8_block(pool)
    {
        return None;
    }

    let (distinct, top32, max_c) = byte_distribution_stats(pool);
    if distinct < 8 || max_c * 100 >= pool_len * 60 || top32 * 100 < pool_len * 72 {
        return None;
    }
    // Reject NUL-dominated binary/offset tables (`0x00` >= 45% of bytes).
    let nul_count = pool.iter().filter(|&&b| b == 0x00).count();
    if nul_count * 100 >= pool_len * 45 {
        return None;
    }
    // Reject 4bpp/8bpp solid-fill sprite pixels (high adjacent-identical-byte rate or long
    // contiguous runs of a single non-NUL non-space byte like `0x55 x 58`).
    let mut same_adj = 0usize;
    let mut non_ws_run = 0usize;
    let mut prev_b = pool[0];
    for &b in &pool[1..] {
        if b == prev_b {
            same_adj += 1;
            if b != 0x00 && b != 0x20 {
                non_ws_run += 1;
                if non_ws_run >= 24 {
                    return None;
                }
            } else {
                non_ws_run = 0;
            }
        } else {
            non_ws_run = 0;
        }
        prev_b = b;
    }
    if same_adj * 100 >= pool_len * 40 {
        return None;
    }
    // Reject monotonic u32 offset tables (`r[2] == 0 && r[3] == 0` with non-decreasing u32s).
    let rows4 = pool.as_chunks::<4>().0;
    if rows4.len() >= 8 {
        let small_u32 = rows4
            .iter()
            .filter(|&&r| r[2] == 0x00 && r[3] == 0x00)
            .count();
        if small_u32 * 100 >= rows4.len() * 70 {
            let mono = rows4
                .windows(2)
                .filter(|w| u32::from_le_bytes(w[1]) >= u32::from_le_bytes(w[0]))
                .count();
            if mono * 100 >= (rows4.len() - 1) * 60 {
                return None;
            }
        }
    }
    // Reject smooth signed-small-int wave/delta tables (`-8..=+7` >= 85% of bytes).
    let tiny_signed = pool.iter().filter(|&&b| b <= 0x07 || b >= 0xF8).count();
    if tiny_signed * 100 >= pool_len * 85 {
        return None;
    }

    Some(CustomTblTextPool {
        offset: pool_start,
        size: pool_len,
        entry_count: targets.len(),
        terminator: best_term,
    })
}

/// Scan `rom` for `0x08/0x09xxxxxx` pointer tables and monotonic `u16`/`u32` offset tables
/// that index contiguous custom-`.tbl` dialogue pools (`text.gba-string-bank`).
#[must_use]
pub fn scan_pointer_indexed_custom_tbl_text(rom: &[u8]) -> Vec<CustomTblTextPool> {
    let effective_len = rom.len().min(MAX_ROM_SIZE);
    if effective_len <= MIN_V2_SCAN_OFFSET + 64 {
        return Vec::new();
    }

    let min_bus = ROM_BUS_BASE.saturating_add(MIN_V2_SCAN_OFFSET as u32);
    let max_bus = ROM_BUS_BASE.saturating_add(effective_len as u32);

    let mut out: Vec<CustomTblTextPool> = Vec::new();

    // Pass 1: 4-byte-aligned monotonic `0x08/0x09xxxxxx` pointer tables.
    let mut pos = MIN_V2_SCAN_OFFSET;
    let mut targets: Vec<usize> = Vec::new();
    while pos + MIN_CUSTOM_TBL_TEXT_ENTRIES * 4 <= effective_len {
        let v0 = u32::from_le_bytes([rom[pos], rom[pos + 1], rom[pos + 2], rom[pos + 3]]);
        if v0 >= min_bus && v0 < max_bus {
            targets.clear();
            targets.push((v0 - ROM_BUS_BASE) as usize);
            let mut j = pos + 4;
            while j + 4 <= effective_len && targets.len() < 4096 {
                let vj = u32::from_le_bytes([rom[j], rom[j + 1], rom[j + 2], rom[j + 3]]);
                if vj >= min_bus && vj < max_bus {
                    let t = (vj - ROM_BUS_BASE) as usize;
                    let prev = *targets.last().unwrap();
                    if t > prev && t - prev <= 1024 {
                        targets.push(t);
                        j += 4;
                        continue;
                    }
                }
                break;
            }
            if targets.len() >= MIN_CUSTOM_TBL_TEXT_ENTRIES {
                if let Some(pool) = validate_indexed_custom_tbl_pool(rom, &targets, effective_len) {
                    // Reject self-referential tables whose pool overlaps the table itself.
                    if pool.offset >= j || pool.offset + pool.size <= pos {
                        out.push(pool);
                    }
                }
                pos = j;
                continue;
            }
        }
        pos += 4;
    }

    // Pass 2: 4-byte-aligned monotonic `u32` relative offset tables (base = table start).
    // Recognizes patterns like `[off0, off1, ...]` where `off0 == count * 4` (table-relative)
    // or `off0 == 0` (payload-relative immediately following the offset table).
    let mut pos = MIN_V2_SCAN_OFFSET;
    while pos + MIN_CUSTOM_TBL_TEXT_ENTRIES * 4 <= effective_len {
        let o0 = u32::from_le_bytes([rom[pos], rom[pos + 1], rom[pos + 2], rom[pos + 3]]) as usize;
        if o0 == 0
            || ((MIN_CUSTOM_TBL_TEXT_ENTRIES * 4..=16_384).contains(&o0) && o0.is_multiple_of(4))
        {
            let mut offs: Vec<usize> = Vec::new();
            offs.push(o0);
            let mut j = pos + 4;
            let max_entries = if o0 == 0 { 1024 } else { (o0 / 4).min(4096) };
            while j + 4 <= effective_len && offs.len() < max_entries {
                let oj = u32::from_le_bytes([rom[j], rom[j + 1], rom[j + 2], rom[j + 3]]) as usize;
                let prev = *offs.last().unwrap();
                if oj > prev && oj - prev <= 1024 && pos + oj < effective_len {
                    offs.push(oj);
                    j += 4;
                } else {
                    break;
                }
            }
            if offs.len() >= MIN_CUSTOM_TBL_TEXT_ENTRIES {
                let base = if o0 == 0 {
                    // Payload-relative: table ends at `j`
                    j
                } else if offs.len() * 4 == o0 {
                    // Table-relative: `pos + o0 == j`
                    pos
                } else {
                    pos = j;
                    continue;
                };
                targets.clear();
                let mut all_in_bounds = true;
                for &o in &offs {
                    let t = base.saturating_add(o);
                    if t >= effective_len {
                        all_in_bounds = false;
                        break;
                    }
                    targets.push(t);
                }
                if all_in_bounds {
                    if let Some(pool) =
                        validate_indexed_custom_tbl_pool(rom, &targets, effective_len)
                    {
                        let next_pos = (pool.offset + pool.size + 3) & !3;
                        out.push(pool);
                        pos = next_pos;
                        continue;
                    }
                }
                pos = j;
                continue;
            }
        }
        pos += 4;
    }

    // Pass 3: 4-byte-aligned monotonic `u16` relative offset tables (`off0 == count * 2`
    // or `off0 == 0`).
    let mut pos = MIN_V2_SCAN_OFFSET;
    while pos + MIN_CUSTOM_TBL_TEXT_ENTRIES * 2 <= effective_len {
        let o0 = u16::from_le_bytes([rom[pos], rom[pos + 1]]) as usize;
        if o0 == 0
            || ((MIN_CUSTOM_TBL_TEXT_ENTRIES * 2..=8192).contains(&o0) && o0.is_multiple_of(2))
        {
            let mut offs: Vec<usize> = Vec::new();
            offs.push(o0);
            let mut j = pos + 2;
            let max_entries = if o0 == 0 { 1024 } else { (o0 / 2).min(4096) };
            while j + 2 <= effective_len && offs.len() < max_entries {
                let oj = u16::from_le_bytes([rom[j], rom[j + 1]]) as usize;
                let prev = *offs.last().unwrap();
                if oj > prev && oj - prev <= 512 && pos + oj < effective_len {
                    offs.push(oj);
                    j += 2;
                } else {
                    break;
                }
            }
            if offs.len() >= MIN_CUSTOM_TBL_TEXT_ENTRIES {
                let base = if o0 == 0 {
                    j
                } else if offs.len() * 2 == o0 {
                    pos
                } else {
                    pos = (j + 3) & !3;
                    continue;
                };
                targets.clear();
                let mut all_in_bounds = true;
                for &o in &offs {
                    let t = base.saturating_add(o);
                    if t >= effective_len {
                        all_in_bounds = false;
                        break;
                    }
                    targets.push(t);
                }
                if all_in_bounds {
                    if let Some(pool) =
                        validate_indexed_custom_tbl_pool(rom, &targets, effective_len)
                    {
                        let next_pos = (pool.offset + pool.size + 3) & !3;
                        out.push(pool);
                        pos = next_pos;
                        continue;
                    }
                }
                pos = (j + 3) & !3;
                continue;
            }
        }
        pos += 4;
    }

    // Deduplicate overlapping pools (keep largest first).
    out.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.offset.cmp(&b.offset)));
    let mut dedup: Vec<CustomTblTextPool> = Vec::new();
    for cand in out {
        let cs = cand.offset;
        let ce = cand.offset + cand.size;
        if !dedup
            .iter()
            .any(|k| k.offset < ce && cs < k.offset + k.size)
        {
            dedup.push(cand);
        }
    }
    dedup.sort_by_key(|p| p.offset);
    dedup
}

// ---------------------------------------------------------------------------
// Scanner 4: Sandwiched & Single-Sided Adjacent `text.gba-string-bank` Bridging
// ---------------------------------------------------------------------------

/// Validate a `64 B ..= 8 KiB` gap directly sandwiched between two verified
/// `text.gba-string-bank` or `text.gba-string-pool` entries.
#[must_use]
pub fn validate_sandwiched_text_gap(
    rom: &[u8],
    gap_start: usize,
    gap_end: usize,
) -> Option<(usize, usize)> {
    validate_adjacent_text_gap(rom, gap_start, gap_end, true)
}

/// Validate a `64 B ..= 8 KiB` gap touching a verified `text.gba-string-bank` or
/// `text.gba-string-pool` entry on both sides (`is_double_sided == true`) or at
/// least one side (`is_double_sided == false`).
#[must_use]
pub fn validate_adjacent_text_gap(
    rom: &[u8],
    gap_start: usize,
    gap_end: usize,
    is_double_sided: bool,
) -> Option<(usize, usize)> {
    let effective_len = rom.len().min(MAX_ROM_SIZE);
    let s = gap_start.max(MIN_V2_SCAN_OFFSET);
    let e = gap_end.min(effective_len);
    if e <= s {
        return None;
    }
    let len = e - s;
    if !(MIN_SANDWICHED_TEXT_BYTES..=MAX_SANDWICHED_TEXT_BYTES).contains(&len) {
        return None;
    }
    let slice = &rom[s..e];

    if is_pure_padding_block(slice) || is_repeating_fill_pattern(slice) {
        return None;
    }
    let h = shannon_entropy(slice);
    if !(2.0..=6.0).contains(&h) {
        return None;
    }
    if text_region_has_code_signature(slice)
        || has_rom_pointer_cluster(slice, effective_len)
        || looks_like_pcm8_block(slice)
    {
        return None;
    }

    let sjis_like = has_sjis_lead_density(slice);
    if !is_double_sided && !sjis_like {
        // Extra anti-Thumb-body firewall for single-sided non-Shift-JIS text adjacency
        // (Shift-JIS 0x82xx/0x83xx Hiragana/Katakana bytes collide with Thumb LDRH 0x8xxx,
        // and are already protected by `text_region_has_code_signature`).
        const SUB_WIN: usize = 128;
        const SUB_STEP: usize = 64;
        let mut pos = 0usize;
        while pos < slice.len() {
            let end = (pos + SUB_WIN).min(slice.len());
            let sub = &slice[pos..end];
            if sub.len() >= 32 && window_has_thumb_body_or_epilogue(sub) {
                return None;
            }
            if end == slice.len() {
                break;
            }
            pos += SUB_STEP;
        }
    }

    let (distinct, top32, max_c) = byte_distribution_stats(slice);
    // Reject NUL-dominated binary/OAM struct tables (`0x00` >= 45% of bytes).
    let nul_count = slice.iter().filter(|&&b| b == 0x00).count();
    if nul_count * 100 >= len * 45 {
        return None;
    }
    if is_double_sided {
        let min_top32 = if sjis_like { 62 } else { 75 };
        if distinct < 8 || max_c * 100 >= len * 60 || top32 * 100 < len * min_top32 {
            return None;
        }
    } else {
        let min_distinct = if len >= 128 { 10 } else { 8 };
        let min_top32 = if sjis_like { 62 } else { 76 };
        if distinct < min_distinct || max_c * 100 >= len * 58 || top32 * 100 < len * min_top32 {
            return None;
        }
        // Reject low-nibble sparse tile/mask data pretending to be text.
        let low_nibbles = slice.iter().filter(|&&b| b <= 0x0F).count();
        if low_nibbles * 100 >= len * 65 {
            return None;
        }
        // Require genuine text evidence across BOTH halves (prevents binary bytecode + tiny
        // trailing Shift-JIS tail, or high-bit 8bpp tile data with 0% terminators / 20% ASCII).
        let mid = len / 2;
        if !half_has_text_evidence(&slice[..mid]) || !half_has_text_evidence(&slice[mid..]) {
            return None;
        }
    }

    Some((s, len))
}

/// Returns `true` if `half` (`>= 32 B`) exhibits genuine ASCII, Shift-JIS, or custom-`.tbl`
/// text evidence (as opposed to binary script bytecode or 8bpp/4bpp graphics).
fn half_has_text_evidence(half: &[u8]) -> bool {
    let n = half.len();
    if n < 16 {
        return true;
    }
    let mut printable = 0usize;
    let mut alpha = 0usize;
    let mut low_ctrl = 0usize;
    let mut hi_bytes = 0usize;
    let mut terminators = 0usize;
    for &b in half {
        if (0x20..=0x7E).contains(&b) || matches!(b, 0x00 | 0x09 | 0x0A | 0x0D) {
            printable += 1;
        }
        if b.is_ascii_alphabetic() {
            alpha += 1;
        }
        if b <= 0x1F && !matches!(b, 0x09 | 0x0A | 0x0D) {
            low_ctrl += 1;
        }
        if b >= 0x80 {
            hi_bytes += 1;
        }
        if matches!(b, 0x00 | 0xFF | 0xFE | 0xFD | 0x0A) {
            terminators += 1;
        }
    }
    // 1. Standard ASCII text
    if printable * 100 >= n * 60 && alpha * 100 >= n * 25 {
        return true;
    }
    // 2. Valid 2-byte Shift-JIS text
    let mut i = 0usize;
    let mut sjis_pairs = 0usize;
    while i + 1 < n {
        let b0 = half[i];
        let b1 = half[i + 1];
        if ((0x81..=0x9F).contains(&b0) || (0xE0..=0xEA).contains(&b0))
            && ((0x40..=0x7E).contains(&b1) || (0x80..=0xFC).contains(&b1))
            && b0 != b1
        {
            sjis_pairs += 1;
            i += 2;
        } else {
            i += 1;
        }
    }
    if sjis_pairs >= 4 && sjis_pairs * 200 >= n * 35 {
        return true;
    }
    // 3. Custom-.tbl text: must have string terminators, must not be dominated by low
    //    control/bytecode bytes, and if high-bit bytes dominate must have >= 2 terminators.
    if terminators == 0 || low_ctrl * 100 >= n * 45 {
        return false;
    }
    if hi_bytes * 100 >= n * 50 && terminators < 2 {
        return false;
    }
    true
}

// ---------------------------------------------------------------------------
// Scanner 5: Interior Pointer-Sliced `rom.data-table` & `text.gba-string-bank`
//            (Goal-95 Wave X2 — zero-FP, zero-code-overlap precision pass)
// ---------------------------------------------------------------------------

/// Collect all unique, sorted, 4-byte-aligned `0x08/0x09xxxxxx` ROM pointer targets in
/// `[MIN_V2_SCAN_OFFSET, effective_len)` that do NOT begin with an ARM/Thumb function prologue.
#[must_use]
pub fn collect_sorted_rom_ptr_targets(rom: &[u8]) -> Vec<usize> {
    let effective_len = rom.len().min(MAX_ROM_SIZE);
    if effective_len <= HEADER_SIZE + 4 {
        return Vec::new();
    }
    let min_bus = ROM_BUS_BASE.saturating_add(MIN_V2_SCAN_OFFSET as u32);
    let max_bus = ROM_BUS_BASE.saturating_add(effective_len as u32);
    let mut targets: Vec<usize> = Vec::new();
    for &wb in rom[HEADER_SIZE..effective_len].as_chunks::<4>().0 {
        if wb[0] == wb[1] && wb[1] == wb[2] && wb[2] == wb[3] {
            continue;
        }
        let v = u32::from_le_bytes(wb);
        if v >= min_bus && v < max_bus && (v & 3) == 0 {
            targets.push((v - ROM_BUS_BASE) as usize);
        }
    }
    targets.sort_unstable();
    targets.dedup();
    targets.retain(|&t| !target_has_code_prologue(rom, t));
    targets
}

/// Compute mean per-column Shannon entropy for `slice` reshaped with row stride `stride`.
fn mean_column_entropy(slice: &[u8], stride: usize) -> f64 {
    let rows = slice.len() / stride;
    if rows == 0 {
        return 8.0;
    }
    let mut total_h = 0.0f64;
    let n = rows as f64;
    for col in 0..stride {
        let mut counts = [0u32; 256];
        for r in 0..rows {
            counts[slice[r * stride + col] as usize] += 1;
        }
        let mut h = 0.0f64;
        for &c in &counts {
            if c > 0 {
                let p = f64::from(c) / n;
                h -= p * p.log2();
            }
        }
        total_h += h;
    }
    total_h / stride as f64
}

/// Returns `true` if `slice` exhibits a genuine fixed-stride record layout with strong
/// column-entropy drop over both whole-slice entropy and the coprime `(stride + 1)` baseline.
fn has_fixed_stride_structure(slice: &[u8], whole_h: f64) -> bool {
    const STRIDES: &[usize] = &[4, 6, 8, 10, 12, 16, 20, 24, 32];
    for &stride in STRIDES {
        if slice.len() >= stride * 6 && slice.len().is_multiple_of(stride) {
            let col_h = mean_column_entropy(slice, stride);
            if whole_h - col_h >= 0.95 {
                let coprime = stride + 1;
                let cp_len = (slice.len() / coprime) * coprime;
                if cp_len >= coprime * 4 {
                    let cp_h = mean_column_entropy(&slice[..cp_len], coprime);
                    if cp_h - col_h >= 0.35 {
                        return true;
                    }
                }
            }
        }
    }
    false
}

/// Strict localized Thumb stub / literal-pool / unrolled-loop detector for pointer-sliced
/// `rom.data-table` spans (`64 B ..= 16 KiB`), guaranteeing `0 B` overlap with `wave-b2-code-v3`
/// functions and compiler literal pools (`WAVEB2_S4_POOL`).
fn ptr_table_has_thumb_stub_or_pool(rom: &[u8], s: usize, e: usize) -> bool {
    let slice = &rom[s..e];
    let len = slice.len();
    let hws = slice.as_chunks::<2>().0;

    // 1. Localized Thumb stub / unrolled load-store loop inside `slice`.
    let mut pc_ldr = 0usize;
    let mut ldr_str_bh = 0usize;
    let mut br_any = 0usize;
    let mut push_pop_bx = 0usize;
    for &hb in hws {
        let hw = u16::from_le_bytes(hb);
        if (hw & 0xF800) == 0x4800 {
            pc_ldr += 1;
        } else if (hw & 0xE000) == 0x6000 || (hw & 0xF000) == 0x8000 {
            ldr_str_bh += 1;
        } else if ((hw & 0xF000) == 0xD000 && (hw & 0x0F00) < 0x0E00)
            || ((hw & 0xF800) == 0xE000 && hw != 0xE000 && hw != 0xE7FF)
        {
            br_any += 1;
        } else if hw == 0x4770 || (hw & 0xFF00) == 0xB500 || (hw & 0xFF00) == 0xBD00 {
            push_pop_bx += 1;
        }
    }
    if len <= 256 {
        if pc_ldr >= 2
            || (pc_ldr >= 1 && (ldr_str_bh >= 2 || br_any >= 1 || push_pop_bx >= 1))
            || (ldr_str_bh * 100 >= hws.len() * 32 && hws.len() >= 16)
            || (br_any >= 2 && ldr_str_bh >= 2)
        {
            return true;
        }
    } else if ldr_str_bh * 100 >= hws.len() * 40 && pc_ldr >= 2 {
        return true;
    }

    // 2. Compiler literal-pool (`WAVEB2_S4_POOL`) firewall:
    // Reject small (`<= 256 B`) clusters of GBA hardware/VRAM/OAM/IO register addresses
    // (`0x0400xxxx`, `0x0500xxxx`, `0x0600xxxx`, `0x0700xxxx`), which are compiler literal pools.
    if len <= 256 {
        let hw_ptrs = slice
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|&&wb| {
                let v = u32::from_le_bytes(wb);
                (0x0400_0000..0x0400_0400).contains(&v)
                    || (0x0500_0000..0x0500_0400).contains(&v)
                    || (0x0600_0000..0x0601_8000).contains(&v)
                    || (0x0700_0000..0x0700_0400).contains(&v)
            })
            .count();
        if hw_ptrs >= 2 {
            return true;
        }
    }
    // If a small (`<= 512 B`) span sits immediately adjacent to Thumb/ARM code (`[s-32..s]` or
    // `[e..e+32]`), reject it so literal pools embedded between Thumb functions are never claimed.
    if len <= 512 {
        let check_adj_code = |adj: &[u8]| -> bool {
            if adj.len() < 16 {
                return false;
            }
            if window_has_code_signature(adj) {
                return true;
            }
            let ahws = adj.as_chunks::<2>().0;
            let mut a_pc_ldr = 0usize;
            let mut a_ctrl = 0usize;
            for &hb in ahws {
                let hw = u16::from_le_bytes(hb);
                if (hw & 0xF800) == 0x4800 {
                    a_pc_ldr += 1;
                } else if hw == 0x4770
                    || (hw & 0xFF00) == 0xB500
                    || (hw & 0xFF00) == 0xBD00
                    || ((hw & 0xF800) == 0xE000 && hw != 0xE000 && hw != 0xE7FF)
                    || ((hw & 0xF000) == 0xD000 && (hw & 0x0F00) < 0x0E00)
                {
                    a_ctrl += 1;
                }
            }
            a_pc_ldr >= 2 || (a_pc_ldr >= 1 && a_ctrl >= 1) || a_ctrl >= 2
        };
        if s >= MIN_V2_SCAN_OFFSET + 32 && check_adj_code(&rom[s - 32..s]) {
            return true;
        }
        if e + 32 <= rom.len() && check_adj_code(&rom[e..e + 32]) {
            return true;
        }
    }

    false
}

/// Returns `true` if `slice` is a smooth 16-bit signed/unsigned trigonometric, reciprocal, or
/// fixed-point curve LUT (`>= 128 B`, `>= 88%` adjacent `i16` steps in `1..=64`, `>= 16` distinct).
fn is_smooth_u16_curve_lut(slice: &[u8]) -> bool {
    if slice.len() < 128 || !slice.len().is_multiple_of(4) {
        return false;
    }
    let pairs = slice.as_chunks::<2>().0;
    let mut smooth_nz = 0usize;
    let mut distinct: HashSet<u16> = HashSet::new();
    let mut prev: Option<i16> = None;
    for &pb in pairs {
        let v = u16::from_le_bytes(pb);
        if distinct.len() < 64 {
            distinct.insert(v);
        }
        let sv = v as i16;
        if let Some(p) = prev {
            let d = sv.abs_diff(p);
            if (1..=64).contains(&d) {
                smooth_nz += 1;
            }
        }
        prev = Some(sv);
    }
    distinct.len() >= 16 && smooth_nz * 100 >= (pairs.len() - 1) * 88
}

/// Validate a pointer-bounded `64 B ..= 16 KiB` `rom.data-table` sub-span `[span_start, span_end)`
/// (small-int/LUT, `0xFF`-mask, pointer-bearing struct, monotonic `u16`/`u32` relative offset
/// table, smooth `u16` curve LUT, 8-bit small-index grid, or fixed-stride record table).
#[must_use]
pub fn validate_ptr_sliced_data_table(
    rom: &[u8],
    span_start: usize,
    span_end: usize,
) -> Option<(usize, usize)> {
    let effective_len = rom.len().min(MAX_ROM_SIZE);
    let mut s = (span_start.max(MIN_V2_SCAN_OFFSET).saturating_add(3)) & !3;
    let mut e = span_end.min(effective_len) & !3;
    if e <= s || e - s < MIN_B4_SMALL_INT_TABLE_BYTES {
        return None;
    }
    if target_has_code_prologue(rom, s) {
        return None;
    }

    // Trim leading/trailing pure 0x00 or 0xFF padding runs (>= 64 B) on 4-byte boundaries
    // so sparse tables with blank headers/trailers are recovered without claiming padding.
    while e - s >= MIN_B4_SMALL_INT_TABLE_BYTES + 64 {
        let lead = &rom[s..s + 64];
        if lead.iter().all(|&b| b == 0x00) || lead.iter().all(|&b| b == 0xFF) {
            s += 64;
        } else {
            break;
        }
    }
    while e - s >= MIN_B4_SMALL_INT_TABLE_BYTES + 64 {
        let trail = &rom[e - 64..e];
        if trail.iter().all(|&b| b == 0x00) || trail.iter().all(|&b| b == 0xFF) {
            e -= 64;
        } else {
            break;
        }
    }

    let len = e - s;
    if !(MIN_B4_SMALL_INT_TABLE_BYTES..=MAX_B4_SMALL_INT_TABLE_BYTES).contains(&len) {
        return None;
    }
    let slice = &rom[s..e];

    let ff_count_pre = slice.iter().filter(|&&b| b == 0xFF).count();
    let max_pad_run = if ff_count_pre * 100 >= len * 65 { 512 } else { 256 };
    if has_long_padding_run(slice, max_pad_run) || is_repeating_fill_pattern(slice) {
        return None;
    }
    if strict_region_has_code(slice)
        || ptr_table_has_thumb_stub_or_pool(rom, s, e)
        || is_ascii_text_block(slice)
        || looks_like_pcm8_block(slice)
    {
        return None;
    }

    // Smooth 16-bit trig/reciprocal/curve LUTs can legitimately have H up to 7.6 because low
    // bytes sweep 0x00..0xFF uniformly; validate them before the H < 6.4 gate.
    if is_smooth_u16_curve_lut(slice)
        && (validate_data_table_slice(slice, rom.len()).is_ok()
            || validate_ptr_data_table_slice(slice).is_ok())
    {
        return Some((s, len));
    }

    let h = shannon_entropy(slice);
    if !(0.5..6.4).contains(&h) {
        return None;
    }
    let (distinct, _, max_c) = byte_distribution_stats(slice);
    if distinct < 3 || max_c * 100 >= len * 94 {
        return None;
    }

    let min_bus = ROM_BUS_BASE.saturating_add(HEADER_SIZE as u32);
    let max_bus = ROM_BUS_BASE.saturating_add(effective_len as u32);
    let local_lo = ROM_BUS_BASE.saturating_add(s as u32);
    let local_hi = local_lo.saturating_add(0x4000);
    let words = slice.as_chunks::<4>().0;
    let mut rom_ptrs = 0usize;
    let mut valid_rom_ptrs = 0usize;
    let mut wram_ptrs = 0usize;
    let mut odd_rom_ptrs = 0usize;
    let mut local_fwd_ptrs = 0usize;
    let mut small_u32_hi = 0usize;
    let mut mono_u32_steps = 0usize;
    let mut prev_w: Option<u32> = None;

    for &wb in words {
        let v = u32::from_le_bytes(wb);
        if (min_bus..max_bus).contains(&v) {
            rom_ptrs += 1;
            if (v & 1) == 1 {
                odd_rom_ptrs += 1;
            }
            if v >= local_lo && v < local_hi {
                local_fwd_ptrs += 1;
            }
            let target_off = (v - ROM_BUS_BASE) as usize;
            if target_is_non_padding(rom, target_off) {
                valid_rom_ptrs += 1;
            }
        } else if (EWRAM_BUS_START..EWRAM_BUS_END).contains(&v)
            || (IWRAM_BUS_START..IWRAM_BUS_END).contains(&v)
        {
            wram_ptrs += 1;
        }
        if (wb[2] == 0x00 && wb[3] == 0x00) || (wb[2] == 0xFF && wb[3] == 0xFF) {
            small_u32_hi += 1;
        }
        if let Some(pw) = prev_w {
            if v > pw && v - pw <= 65_536 {
                mono_u32_steps += 1;
            }
        }
        prev_w = Some(v);
    }

    // Strict Thumb function-pointer vtable & compiler switch jump-table firewall.
    if (rom_ptrs >= 2 && odd_rom_ptrs * 100 >= rom_ptrs * 60)
        || (rom_ptrs >= 4 && local_fwd_ptrs * 100 >= rom_ptrs * 50)
    {
        return None;
    }

    let pairs = slice.as_chunks::<2>().0;
    let mut small_u16_hi = 0usize;
    let mut mono_u16_steps = 0usize;
    let mut prev_hw: Option<u16> = None;
    for &pb in pairs {
        if pb[1] == 0x00 || pb[1] == 0xFF || pb[1] <= 0x0F {
            small_u16_hi += 1;
        }
        let hw = u16::from_le_bytes(pb);
        if let Some(phw) = prev_hw {
            if hw > phw && hw - phw <= 4096 {
                mono_u16_steps += 1;
            }
        }
        prev_hw = Some(hw);
    }
    let ff_count = slice.iter().filter(|&&b| b == 0xFF).count();
    let small_u8_count = slice.iter().filter(|&&b| b <= 0x0F).count();

    let has_ptrs = valid_rom_ptrs + wram_ptrs >= 2 && valid_rom_ptrs * 100 >= rom_ptrs * 80;
    let is_u16_struct = h < 5.4 && !pairs.is_empty() && small_u16_hi * 100 >= pairs.len() * 68;
    let is_u32_struct = h < 5.4 && !words.is_empty() && small_u32_hi * 100 >= words.len() * 68;
    let is_u8_grid = h < 4.2 && distinct >= 4 && small_u8_count * 100 >= len * 92;
    let is_ff_mask = h < 2.5 && distinct >= 4 && ff_count * 100 >= len * 65;
    let is_rel_u16 = pairs.len() >= 8
        && u16::from_le_bytes(pairs[0]) < 4096
        && mono_u16_steps * 100 >= (pairs.len() - 1) * 90;
    let is_rel_u32 = words.len() >= 6
        && u32::from_le_bytes(words[0]) < 65_536
        && mono_u32_steps * 100 >= (words.len() - 1) * 90;

    let structured = has_ptrs
        || is_u16_struct
        || is_u32_struct
        || is_u8_grid
        || is_ff_mask
        || is_rel_u16
        || is_rel_u32
        || has_fixed_stride_structure(slice, h);

    if !structured {
        return None;
    }

    // Guarantee `gbakit map verify` compatibility.
    if validate_data_table_slice(slice, rom.len()).is_err()
        && validate_ptr_data_table_slice(slice).is_err()
    {
        return None;
    }

    Some((s, len))
}

/// Validate a pointer-anchored `64 B ..= 8 KiB` ASCII / Latin-1 / UTF-16LE / Shift-JIS
/// string bank (`text.gba-string-bank`) starting at a verified `0x08/0x09xxxxxx` pointer target.
#[must_use]
pub fn validate_ptr_anchored_text_span(
    rom: &[u8],
    span_start: usize,
    span_end: usize,
) -> Option<(usize, usize)> {
    let effective_len = rom.len().min(MAX_ROM_SIZE);
    let mut s = span_start.max(MIN_V2_SCAN_OFFSET);
    let mut e = span_end.min(effective_len);
    if e <= s || e - s < MIN_SANDWICHED_TEXT_BYTES {
        return None;
    }
    if target_has_code_prologue(rom, s) {
        return None;
    }

    while e - s >= MIN_SANDWICHED_TEXT_BYTES + 16 {
        let lead = &rom[s..s + 16];
        if lead.iter().all(|&b| b == 0x00) || lead.iter().all(|&b| b == 0xFF) {
            s += 16;
        } else {
            break;
        }
    }
    while e - s >= MIN_SANDWICHED_TEXT_BYTES + 16 {
        let trail = &rom[e - 16..e];
        if trail.iter().all(|&b| b == 0x00) || trail.iter().all(|&b| b == 0xFF) {
            e -= 16;
        } else {
            break;
        }
    }

    let len = e - s;
    if !(MIN_SANDWICHED_TEXT_BYTES..=MAX_SANDWICHED_TEXT_BYTES).contains(&len) {
        return None;
    }
    let slice = &rom[s..e];

    if is_pure_padding_block(slice) || is_repeating_fill_pattern(slice) {
        return None;
    }
    let h = shannon_entropy(slice);
    if !(2.0..=6.0).contains(&h) {
        return None;
    }
    if text_region_has_code_signature(slice)
        || has_rom_pointer_cluster(slice, effective_len)
        || looks_like_pcm8_block(slice)
    {
        return None;
    }

    // 1. Shift-JIS string bank (dense valid JIS X 0208 pairs + kana)
    let mut sjis_i = 0usize;
    let mut sjis_pairs = 0usize;
    let mut sjis_kana = 0usize;
    let mut sjis_valid_bytes = 0usize;
    while sjis_i + 1 < len {
        let b0 = slice[sjis_i];
        let b1 = slice[sjis_i + 1];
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
            sjis_valid_bytes += 2;
            sjis_i += 2;
        } else if (0x20..=0x7E).contains(&b0) || matches!(b0, 0x00 | 0x0A | 0x0D) {
            sjis_valid_bytes += 1;
            sjis_i += 1;
        } else {
            sjis_i += 1;
        }
    }
    let is_sjis = sjis_kana >= 4
        && sjis_pairs >= 8
        && sjis_valid_bytes * 100 >= len * 88
        && sjis_pairs * 200 >= len * 50;

    if is_sjis && validate_string_bank_slice(slice).is_ok() {
        return Some((s, len));
    }

    // 2. UTF-16LE ASCII string bank
    if len.is_multiple_of(2) {
        let hws = slice.as_chunks::<2>().0;
        let mut u16_print = 0usize;
        let mut u16_alpha = 0usize;
        for &[lo, hi] in hws {
            if hi == 0x00 && ((0x20..=0x7E).contains(&lo) || matches!(lo, 0x00 | 0x0A | 0x0D)) {
                u16_print += 1;
                if lo.is_ascii_alphabetic() {
                    u16_alpha += 1;
                }
            }
        }
        if u16_print * 100 >= hws.len() * 88
            && u16_alpha * 100 >= hws.len() * 42
            && validate_string_bank_slice(slice).is_ok()
        {
            return Some((s, len));
        }
    }

    // 3. Printable ASCII / Latin-1 string bank
    let mut printable = 0usize;
    let mut alpha = 0usize;
    let mut word_sep = 0usize;
    let mut same_adj = 0usize;
    for (i, &b) in slice.iter().enumerate() {
        if i > 0 && b == slice[i - 1] {
            same_adj += 1;
        }
        if (0x20..=0x7E).contains(&b)
            || (0xC0..=0xFE).contains(&b)
            || matches!(b, 0x00 | 0x09 | 0x0A | 0x0D)
        {
            printable += 1;
        }
        if b.is_ascii_alphabetic() {
            alpha += 1;
        }
        if matches!(b, b' ' | 0x00 | b'\n' | b'\r' | b'\t') {
            word_sep += 1;
        }
    }
    let (distinct, _, _) = byte_distribution_stats(slice);
    if distinct >= 10
        && same_adj * 100 < len * 22
        && printable * 100 >= len * 86
        && alpha * 100 >= len * 38
        && word_sep * 100 >= len * 4
        && validate_string_bank_slice(slice).is_ok()
    {
        return Some((s, len));
    }

    None
}

/// Scan an unclaimed ROM gap `[gap_start, gap_end)` by slicing at sorted 4-byte-aligned
/// `0x08/0x09xxxxxx` pointer targets `[T_i, min(T_{i+1}, gap_end))` and recovering
/// validated `text.gba-string-bank` (`is_text == true`) and `rom.data-table` (`is_text == false`)
/// sub-spans (`64 B ..= 8 KiB`).
#[must_use]
pub fn scan_ptr_sliced_tables_and_text_in_gap(
    rom: &[u8],
    gap_start: usize,
    gap_end: usize,
    sorted_targets: &[usize],
) -> Vec<(usize, usize, bool)> {
    let effective_len = rom.len().min(MAX_ROM_SIZE);
    let gs = gap_start.max(MIN_V2_SCAN_OFFSET);
    let ge = gap_end.min(effective_len);
    if ge <= gs || ge - gs < MIN_B4_SMALL_INT_TABLE_BYTES || sorted_targets.is_empty() {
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
        if t1 > t0 && t1 - t0 >= MIN_B4_SMALL_INT_TABLE_BYTES {
            if let Some((s, len)) = validate_ptr_anchored_text_span(rom, t0, t1) {
                last_end = s + len;
                out.push((s, len, true));
            } else if let Some((s, len)) = validate_ptr_sliced_data_table(rom, t0, t1) {
                last_end = s + len;
                out.push((s, len, false));
            }
        }
        idx += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_unaligned_ptr_script_and_rejects_thumb_code() {
        let mut rom = vec![0x55u8; 0x10_000];
        // Build a synthetic Pokemon-style unaligned bytecode script at 0x2000..0x2200
        let mut pos = 0x2000usize;
        for k in 0..24u32 {
            // Opcode bytes (3 bytes) + unaligned 4-byte ROM pointer into 0x3000..0x3800
            rom[pos] = 0x06;
            rom[pos + 1] = (k & 0x07) as u8;
            rom[pos + 2] = 0x21;
            let target = ROM_BUS_BASE + 0x3000 + k * 0x23;
            rom[pos + 3..pos + 7].copy_from_slice(&target.to_le_bytes());
            rom[pos + 7] = 0x0F;
            rom[pos + 8] = 0x00;
            pos += 9;
        }
        let hits = scan_unaligned_ptr_scripts_in_range(&rom, 0x2000, 0x2200);
        assert_eq!(hits.len(), 1, "expected 1 unaligned pointer script bank");
        assert!(hits[0].pointer_count >= 12);

        // Now inject Thumb PUSH {r4-r7, lr} + POP {r4-r7, pc} into the same region -> must reject
        rom[0x2010..0x2012].copy_from_slice(&0xB5F0u16.to_le_bytes());
        rom[0x2030..0x2032].copy_from_slice(&0xBDF0u16.to_le_bytes());
        let rejected = scan_unaligned_ptr_scripts_in_range(&rom, 0x2000, 0x2200);
        assert!(rejected.is_empty(), "Thumb code must be strictly rejected");
    }

    #[test]
    fn detects_pointer_indexed_custom_tbl_text_pool() {
        let mut rom = vec![0x00u8; 0x10_000];
        // Write 12 variable-length Pokemon-like custom-.tbl strings (0xBB..0xEE glyphs, 0xFF term)
        let strings: [&[u8]; 12] = [
            &[0xC2, 0xD9, 0xE0, 0xE0, 0xE3, 0x00, 0xEB, 0xE3, 0xE6, 0xE0, 0xD8, 0xFF],
            &[0xCA, 0xE3, 0xE9, 0xE2, 0xD8, 0xE7, 0x00, 0xE8, 0xDC, 0xD9, 0x00, 0xDA, 0xE3, 0xD9, 0xFF],
            &[0xBC, 0xD9, 0xD7, 0xD5, 0xE0, 0xE1, 0xE7, 0xFF],
            &[0xBB, 0x00, 0xE4, 0xDC, 0xED, 0xE7, 0xDD, 0xD7, 0xD5, 0xE0, 0x00, 0xD5, 0xE8, 0xE8, 0xD5, 0xD7, 0xDF, 0xFF],
            &[0xCD, 0xD9, 0xE0, 0xD9, 0xD7, 0xE8, 0x00, 0xD5, 0x00, 0xE1, 0xE3, 0xEA, 0xD9, 0xFF],
            &[0xC8, 0xDC, 0xD9, 0x00, 0xD6, 0xD5, 0xE8, 0xE8, 0xE0, 0xD9, 0x00, 0xD6, 0xD9, 0xDB, 0xDD, 0xE2, 0xE7, 0xFF],
            &[0xCB, 0xE9, 0xDD, 0xE8, 0x00, 0xDB, 0xD5, 0xE1, 0xD9, 0xAB, 0xFF],
            &[0xCE, 0xE3, 0xE9, 0x00, 0xEB, 0xE3, 0xE2, 0x00, 0xE8, 0xDC, 0xD9, 0x00, 0xE1, 0xD5, 0xE8, 0xD7, 0xDC, 0xAB, 0xFF],
            &[0xC7, 0xE3, 0xE8, 0x00, 0xEA, 0xD9, 0xE6, 0xED, 0x00, 0xD9, 0xDA, 0xDA, 0xD9, 0xD7, 0xE8, 0xDD, 0xEA, 0xD9, 0xFF],
            &[0xC5, 0xD9, 0xD9, 0xE4, 0x00, 0xDB, 0xE3, 0xDD, 0xE2, 0xDB, 0xAB, 0xFF],
            &[0xC9, 0xE4, 0xD9, 0xE2, 0x00, 0xE8, 0xDC, 0xD9, 0x00, 0xD8, 0xE3, 0xE3, 0xE6, 0xFF],
            &[0xBE, 0xE3, 0xE2, 0xD9, 0xAB, 0xFF],
        ];
        let mut cursor = 0x4000usize;
        let mut ptrs = Vec::new();
        for s in strings {
            ptrs.push(ROM_BUS_BASE + cursor as u32);
            rom[cursor..cursor + s.len()].copy_from_slice(s);
            cursor += s.len();
        }
        // Write pointer table at 0x2000
        for (i, &p) in ptrs.iter().enumerate() {
            rom[0x2000 + i * 4..0x2000 + i * 4 + 4].copy_from_slice(&p.to_le_bytes());
        }

        let pools = scan_pointer_indexed_custom_tbl_text(&rom);
        assert_eq!(pools.len(), 1);
        assert_eq!(pools[0].offset, 0x4000);
        assert_eq!(pools[0].size, cursor - 0x4000);
        assert_eq!(pools[0].terminator, 0xFF);
        assert!(validate_custom_tbl_text_slice(&rom[0x4000..cursor]).is_ok());
    }

    #[test]
    fn sandwiched_data_table_and_text_validators_reject_code() {
        let mut rom = vec![0u8; 0x4000];
        // Valid sandwiched u16 LUT at 0x2000..0x2100
        for i in 0..128u16 {
            let v = (i * 3 + 5) & 0x03FF;
            rom[0x2000 + (i as usize) * 2..0x2000 + (i as usize) * 2 + 2]
                .copy_from_slice(&v.to_le_bytes());
        }
        assert_eq!(
            validate_sandwiched_data_table_gap(&rom, 0x2000, 0x2100),
            Some((0x2000, 0x100))
        );
        // Inject Thumb PUSH/POP -> must reject
        rom[0x2000..0x2002].copy_from_slice(&0xB510u16.to_le_bytes());
        rom[0x2010..0x2012].copy_from_slice(&0xBD10u16.to_le_bytes());
        assert_eq!(validate_sandwiched_data_table_gap(&rom, 0x2000, 0x2100), None);
    }

    #[test]
    fn wave_w2_compact_custom_tbl_and_b4_and_thunk_firewall() {
        let mut rom = vec![0x00u8; 0x10_000];
        // 1. Compact 4-entry 0xFD-terminated custom-.tbl text pool (>= 64 B)
        let strings: [&[u8]; 4] = [
            &[0xC2, 0xD9, 0xE0, 0xE0, 0xE3, 0x00, 0xEB, 0xE3, 0xE6, 0xE0, 0xD8, 0x00, 0xD5, 0xD6, 0xD7, 0xFD],
            &[0xCA, 0xE3, 0xE9, 0xE2, 0xD8, 0xE7, 0x00, 0xE8, 0xDC, 0xD9, 0x00, 0xDA, 0xE3, 0xD9, 0xE1, 0xE2, 0xE4, 0xE5, 0xFD],
            &[0xBC, 0xD9, 0xD7, 0xD5, 0xE0, 0xE1, 0xE7, 0x00, 0xCB, 0xE9, 0xDD, 0xE8, 0x00, 0xDB, 0xD5, 0xFD],
            &[0xC8, 0xDC, 0xD9, 0x00, 0xD6, 0xD5, 0xE8, 0xE8, 0xE0, 0xD9, 0x00, 0xD6, 0xD9, 0xDB, 0xDD, 0xE2, 0xE7, 0xAB, 0xFD],
        ];
        let mut cursor = 0x4000usize;
        for (i, s) in strings.iter().enumerate() {
            let p = ROM_BUS_BASE + cursor as u32;
            rom[0x2000 + i * 4..0x2000 + i * 4 + 4].copy_from_slice(&p.to_le_bytes());
            rom[cursor..cursor + s.len()].copy_from_slice(s);
            cursor += s.len();
        }
        let pools = scan_pointer_indexed_custom_tbl_text(&rom);
        assert_eq!(pools.len(), 1);
        assert_eq!(pools[0].entry_count, 4);
        assert_eq!(pools[0].terminator, 0xFD);

        // 2. ROM-pointer-anchored b4 small-int table (128 B)
        let target_off = 0x5000usize;
        let ptr_val = ROM_BUS_BASE + target_off as u32;
        rom[0x2100..0x2104].copy_from_slice(&ptr_val.to_le_bytes());
        for i in 0..64u16 {
            let v = (i % 16) * 3 + 1;
            rom[target_off + (i as usize) * 2..target_off + (i as usize) * 2 + 2]
                .copy_from_slice(&v.to_le_bytes());
        }
        let bitset = collect_rom_ptr_target_bitset(&rom);
        assert!(is_rom_ptr_target(&bitset, target_off));
        assert_eq!(
            validate_b4_small_int_table_gap(&rom, target_off, target_off + 128),
            Some((target_off, 128))
        );

        // 3. GCC __call_via_rX Thumb thunk table must be strictly rejected
        let mut thunk_buf = vec![0x00u8; 64];
        for r in 0..8u16 {
            let bx = 0x4700u16 | (r << 3);
            let nop = 0x46C0u16;
            thunk_buf[(r as usize) * 4..(r as usize) * 4 + 2].copy_from_slice(&bx.to_le_bytes());
            thunk_buf[(r as usize) * 4 + 2..(r as usize) * 4 + 4]
                .copy_from_slice(&nop.to_le_bytes());
        }
        assert!(strict_region_has_code(&thunk_buf));
    }

    #[test]
    fn wave_x2_ptr_sliced_tables_and_text_and_vram_pool_firewall() {
        let mut rom = vec![0x00u8; 0x10_000];
        // 1. Smooth 16-bit curve LUT at 0x4000 (256 B)
        for i in 0..128u16 {
            let v = 0x9200u16.wrapping_add(i * 15);
            rom[0x4000 + (i as usize) * 2..0x4000 + (i as usize) * 2 + 2]
                .copy_from_slice(&v.to_le_bytes());
        }
        // 2. Pointer-anchored ASCII string bank at 0x4200 (128 B)
        let msg = b"PRESS START TO CONTINUE\x00NEW GAME\x00LOAD SAVE DATA\x00OPTIONS MENU\x00SOUND TEST\x00CREDITS\x00EXIT TO TITLE SCREEN\x00";
        rom[0x4200..0x4200 + msg.len()].copy_from_slice(msg);
        // 3. Hardware-register/VRAM literal pool at 0x4300 (64 B) -> must be rejected
        for i in 0..16u32 {
            let v = 0x0600_0000u32 + i * 0x800;
            rom[0x4300 + (i as usize) * 4..0x4300 + (i as usize) * 4 + 4]
                .copy_from_slice(&v.to_le_bytes());
        }

        let targets = vec![0x4000usize, 0x4200, 0x4300];
        let hits = scan_ptr_sliced_tables_and_text_in_gap(&rom, 0x4000, 0x4340, &targets);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0], (0x4000, 256, false));
        assert_eq!(hits[1].0, 0x4200);
        assert!(hits[1].2, "0x4200 should classify as text.gba-string-bank");
    }

    #[test]
    fn wave_y1_rejects_thumb_custom_tbl_highbit_adj_text_and_quiet_pcm8_ptr_script() {
        // 1. Thumb sp-load + pc-load + shift-add body (AT6E-like) rejected by text code firewall
        let thumb_hws: [u16; 32] = [
            0x9800, 0x4B09, 0x18C0, 0x4909, 0x1C04, 0x434C, 0x9A01, 0x18D2, 0x0051, 0x1889,
            0x0108, 0x1A40, 0x0080, 0x1880, 0x0180, 0x1880, 0x0040, 0x1A20, 0xE013, 0x0000,
            0x9801, 0x4A0D, 0x1880, 0x9A00, 0x1812, 0x0051, 0x1889, 0x0108, 0x1A40, 0x0080,
            0x1880, 0x4906,
        ];
        let mut tb = Vec::with_capacity(64);
        for hw in thumb_hws {
            tb.extend_from_slice(&hw.to_le_bytes());
        }
        assert!(text_region_has_code_signature(&tb));

        // 2. High-bit binary with 0% terminators (A25J-like) rejected as adj_text
        let mut rom = vec![0x00u8; 0x8000];
        let hi_bin: [u8; 16] = [
            0xCB, 0x45, 0x8F, 0xAA, 0xC3, 0xC3, 0xAB, 0xBC, 0xB6, 0xC9, 0xA8, 0xC9, 0xA8, 0xC9,
            0xB6, 0xCE,
        ];
        for i in 0..8 {
            rom[0x2000 + i * 16..0x2000 + (i + 1) * 16].copy_from_slice(&hi_bin);
        }
        assert!(validate_adjacent_text_gap(&rom, 0x2000, 0x2080, false).is_none());

        // 3. 240 B binary bytecode + 16 B trailing Shift-JIS (ACLJ-like) rejected as adj_text
        let mut mixed = vec![0u8; 256];
        for i in (0..240).step_by(4) {
            mixed[i] = 0x03;
            mixed[i + 1] = 0x00;
            mixed[i + 2] = 0x07 + ((i / 4) % 5) as u8;
            mixed[i + 3] = 0x0C;
        }
        mixed[240..256].copy_from_slice(&[
            0x82, 0xA0, 0x82, 0xBD, 0x82, 0xB5, 0x81, 0x63, 0x81, 0x40, 0x5C, 0x63, 0x82, 0xA2,
            0x82, 0xA4,
        ]);
        rom[0x3000..0x3100].copy_from_slice(&mixed);
        assert!(validate_adjacent_text_gap(&rom, 0x3000, 0x3100, false).is_none());

        // 4. Quiet signed 8-bit PCM audio waveform (AA7E-like) rejected as ptr_script
        let wave: [i8; 16] = [0, -1, -1, 1, 2, 2, 1, 0, -2, -3, -4, -3, -1, 1, 3, 2];
        let mut pcm = Vec::with_capacity(256);
        for _ in 0..16 {
            for &s in &wave {
                pcm.push(s as u8);
            }
        }
        assert!(is_smooth_signed_pcm8_waveform(&pcm));
    }

    #[test]
    fn codex_c2_rejects_thumb_bl_ffxx_and_cmp_bcc_in_custom_tbl_text() {
        // 1. Thumb BL pairs with 0xFFxx low-halfword offsets (BI3E-like) rejected as custom_tbl_text
        let bi3e_hws: [u16; 24] = [
            0x2088, 0x0080, 0xF7D5, 0xFF2B, 0x1C29, 0x1C3A, 0xF7E6, 0xFF65,
            0xF000, 0xFF50, 0x2086, 0x0080, 0xF7D5, 0xFF21, 0x1C29, 0x1C3A,
            0xF7E6, 0xFC9B, 0xF000, 0xFF46, 0x2086, 0x0080, 0xF7D5, 0xFF17,
        ];
        let mut bi3e = Vec::with_capacity(48);
        for hw in bi3e_hws {
            bi3e.extend_from_slice(&hw.to_le_bytes());
        }
        assert!(text_region_has_code_signature(&bi3e));

        // 2. Thumb CMP + Bcc control-flow block (ALNE-like) rejected as custom_tbl_text
        let alne_hws: [u16; 32] = [
            0x0E01, 0x2B1F, 0xD900, 0x231F, 0x2A1F, 0xD900, 0x221F, 0x291F,
            0xD900, 0x211F, 0x0150, 0x1818, 0x0289, 0x1840, 0x8028, 0x3502,
            0xE004, 0x4905, 0x1C08, 0x8028, 0x3502, 0x3702, 0x1E70, 0x0400,
            0x0C06, 0x2E00, 0xD1C5, 0xE125, 0x7FFF, 0x0000, 0x2E00, 0xD100,
        ];
        let mut alne = Vec::with_capacity(64);
        for hw in alne_hws {
            alne.extend_from_slice(&hw.to_le_bytes());
        }
        assert!(text_region_has_code_signature(&alne));
    }
}
