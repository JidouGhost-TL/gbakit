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
    region_has_code_signature, table_has_code_signature, window_has_code_signature,
};
use crate::formats::low_entropy_struct::{
    has_rom_pointer_cluster, is_ascii_text_block, is_pure_padding_block, is_repeating_fill_pattern,
    le_block_has_code_signature, le_region_has_code_signature, looks_like_pcm8_block,
};
use crate::{HEADER_SIZE, MAX_ROM_SIZE, ROM_BUS_BASE};

/// Minimum ROM offset scanned by Wave V2 gap scanners (skips GBA boot/CRT0 `0x00C0..0x1000`).
const MIN_V2_SCAN_OFFSET: usize = 0x1000;

/// Minimum byte length for an unaligned pointer-bearing script/bytecode bank (`128 B`).
pub const MIN_UNALIGNED_PTR_SCRIPT_BYTES: usize = 128;

/// Minimum byte length for a sandwiched `rom.data-table` gap (`64 B`).
pub const MIN_SANDWICHED_DATA_TABLE_BYTES: usize = 64;
/// Maximum byte length for a sandwiched `rom.data-table` gap (`4 KiB`).
pub const MAX_SANDWICHED_DATA_TABLE_BYTES: usize = 4096;

/// Minimum byte length for a pointer-indexed custom `.tbl` text pool (`64 B`).
pub const MIN_CUSTOM_TBL_TEXT_BYTES: usize = 64;
/// Minimum number of contiguous entries in a pointer/offset-indexed custom `.tbl` text pool.
pub const MIN_CUSTOM_TBL_TEXT_ENTRIES: usize = 8;

/// Minimum byte length for a sandwiched `text.gba-string-bank` gap (`64 B`).
pub const MIN_SANDWICHED_TEXT_BYTES: usize = 64;
/// Maximum byte length for a sandwiched `text.gba-string-bank` gap (`4 KiB`).
pub const MAX_SANDWICHED_TEXT_BYTES: usize = 4096;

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
        for i in 0..hws.len() {
            let hw = u16::from_le_bytes(hws[i]);
            if hw == 0x4770 {
                bx_lr += 1;
            } else if (hw & 0xF800) == 0x4800 {
                pc_ldr += 1;
            }
            if i + 1 < hws.len() {
                let next = u16::from_le_bytes(hws[i + 1]);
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
                    && next < 0xFF00
                    && !(hw == 0xF000 && next == 0xF800)
                {
                    bl_pairs += 1;
                }
            }
        }
        if (bx_lr >= 1 && (pc_ldr >= 2 || bl_pairs >= 1))
            || (phase == 0 && bl_pairs >= 2)
            || (phase == 1 && bl_pairs >= 3)
        {
            return true;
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
        let mut pc_ldr_bx = 0usize;
        let mut pc_ldr = 0usize;
        let mut ldr_str = 0usize;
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
            } else if (hw & 0xE000) == 0x6000 || (hw & 0xF000) == 0x8000 {
                ldr_str += 1;
            }
            if i + 1 < hws.len() {
                let next = u16::from_le_bytes(hws[i + 1]);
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
                    && next < 0xFF00
                    && !(hw == 0xF000 && next == 0xF800)
                {
                    bl_pairs += 1;
                }
                if (hw & 0xF800) == 0x4800 {
                    let reg = (hw >> 8) & 0x7;
                    if next == (0x4700 | (reg << 3)) {
                        pc_ldr_bx += 1;
                    }
                }
            }
        }
        if (push_lr >= 1 && (pop_pc >= 1 || bx_lr >= 1 || bl_pairs >= 1))
            || (push_lr + pop_pc >= 3)
            || bx_lr >= 2
            || pc_ldr_bx >= 1
            || bl_pairs >= 3
            || (pc_ldr >= 4 && ldr_str >= 8)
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
    if strict_region_has_code(win) || looks_like_pcm8_block(win) {
        return None;
    }

    let stats = analyze_unaligned_rom_ptrs(rom, win_start, win, effective_rom_len);
    // Density gate: >= 12 ptrs/KiB for >= 512 B, or >= 3 ptrs for 128..512 B.
    let density_ok = if n >= 512 {
        stats.total_ptrs >= 6 && stats.total_ptrs * 1024 >= n * 12
    } else {
        stats.total_ptrs >= 3 && stats.total_ptrs * 1024 >= n * 12
    };
    if !density_ok {
        return None;
    }

    // >= 80% of matched ROM pointers must land in non-padding ROM data.
    if stats.valid_nonpad * 100 < stats.total_ptrs * 80 {
        return None;
    }

    // Require distinct pointer targets so repetitive patterns with `0x08` are rejected.
    let min_distinct = if n >= 256 { 3 } else { 2 };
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
    // - For > 2 MiB ROMs: top-2 1 MiB banks hold >= 70% of targets OR top-4 64 KiB pages >= 55%.
    // - For <= 2 MiB ROMs: top-4 64 KiB pages hold >= 60% of targets AND pointer high byte
    //   must show a genuine spike over `0x07`/`0x0A` (or strong locality).
    let clustered = if effective_rom_len > 2 * 1024 * 1024 {
        stats.top2_1m_bank_hits * 100 >= stats.total_ptrs * 70
            || stats.top4_64k_page_hits * 100 >= stats.total_ptrs * 55
    } else {
        stats.top4_64k_page_hits * 100 >= stats.total_ptrs * 60
            && (ptr_hi_count * 2 > neighbor_sum + 2 || stats.near_2m_hits == stats.total_ptrs)
    };
    if !clustered {
        return None;
    }

    // If window is dominated by small bytes (`0x00..=0x1F >= 65%`), require strong 64 KiB
    // page clustering AND a clear `0x08`/`0x09` spike over `0x07`/`0x0A` so sparse 4bpp
    // tiles/bitmaps never slip through.
    if small_bytes * 100 >= n * 65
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
// Scanner 2: Same-Type Sandwiched `rom.data-table` Bridging
// ---------------------------------------------------------------------------

/// Validate a `64 B ..= 4 KiB` gap directly sandwiched between two verified
/// `rom.data-table` entries, returning `(aligned_offset, aligned_size)` if valid.
#[must_use]
pub fn validate_sandwiched_data_table_gap(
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
    if !(MIN_SANDWICHED_DATA_TABLE_BYTES..=MAX_SANDWICHED_DATA_TABLE_BYTES).contains(&len) {
        return None;
    }
    let slice = &rom[s..e];

    // Non-padding, bounded entropy, strict anti-code firewall, not ASCII prose.
    if is_pure_padding_block(slice) || is_repeating_fill_pattern(slice) {
        return None;
    }
    let h = shannon_entropy(slice);
    if !(0.5..6.8).contains(&h) {
        return None;
    }
    if strict_region_has_code(slice) || is_ascii_text_block(slice) || looks_like_pcm8_block(slice) {
        return None;
    }

    let (distinct, _, max_c) = byte_distribution_stats(slice);
    if distinct < 3 || max_c * 100 >= len * 95 {
        return None;
    }

    // Reject Thumb function-pointer vtables (4-byte aligned odd ROM pointers).
    let min_bus = ROM_BUS_BASE.saturating_add(HEADER_SIZE as u32);
    let max_bus = ROM_BUS_BASE.saturating_add(effective_len as u32);
    let mut rom_ptrs = 0usize;
    let mut wram_ptrs = 0usize;
    let mut odd_rom_ptrs = 0usize;
    for &wb in slice.as_chunks::<4>().0 {
        let v = u32::from_le_bytes(wb);
        if (min_bus..max_bus).contains(&v) {
            rom_ptrs += 1;
            if (v & 1) == 1 {
                odd_rom_ptrs += 1;
            }
        } else if (EWRAM_BUS_START..EWRAM_BUS_END).contains(&v)
            || (IWRAM_BUS_START..IWRAM_BUS_END).contains(&v)
        {
            wram_ptrs += 1;
        }
    }
    if rom_ptrs >= 3 && odd_rom_ptrs * 100 >= rom_ptrs * 60 {
        return None;
    }

    // Structural table/record/LUT/pointer consistency check:
    // (a) Contains >= 2 valid ROM/WRAM pointers, OR
    // (b) Structured 16-bit/32-bit small-integer / enum / LUT layout (high byte 0x00/0xFF or < 0x40), OR
    // (c) Low-to-moderate entropy (< 5.6) structured binary directly sandwiched between two data tables.
    let pairs = slice.as_chunks::<2>().0;
    let small_hi = pairs
        .iter()
        .filter(|&&[_, hi]| hi == 0x00 || hi == 0xFF || hi < 0x20)
        .count();
    let has_ptrs = rom_ptrs + wram_ptrs >= 2;
    let has_u16_struct = !pairs.is_empty() && small_hi * 100 >= pairs.len() * 45;
    let has_low_ent_struct = h < 5.6 && distinct >= 4;

    if has_ptrs || has_u16_struct || has_low_ent_struct {
        Some((s, len))
    } else {
        None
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
    if distinct < 8 || max_c * 100 >= slice.len() * 65 || top32 * 100 < slice.len() * 72 {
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

    // Require variable-length entries (>= 3 distinct string lengths) so fixed-stride binary
    // struct arrays are never misclassified as custom-`.tbl` dialogue.
    if distinct_lens.len() < 3 {
        return None;
    }

    let transitions = targets.len() - 1;
    let mut best_term = 0u8;
    let mut best_count = 0usize;
    for &cand in &[0x00u8, 0xFFu8, 0xFEu8, 0x0Au8] {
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
    if !(2.2..=5.8).contains(&h) {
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
// Scanner 4: Same-Type Sandwiched `text.gba-string-bank` Bridging
// ---------------------------------------------------------------------------

/// Validate a `64 B ..= 4 KiB` gap directly sandwiched between two verified
/// `text.gba-string-bank` or `text.gba-string-pool` entries.
#[must_use]
pub fn validate_sandwiched_text_gap(
    rom: &[u8],
    gap_start: usize,
    gap_end: usize,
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

    let (distinct, top32, max_c) = byte_distribution_stats(slice);
    if distinct < 8 || max_c * 100 >= len * 60 || top32 * 100 < len * 75 {
        return None;
    }

    Some((s, len))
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
}
