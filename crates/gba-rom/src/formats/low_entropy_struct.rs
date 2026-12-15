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

/// Minimum byte size for pointer-bearing low-entropy data tables (512 B).
pub const MIN_LE_PTR_TABLE_BYTES: usize = 512;
/// Minimum byte size for non-pointer low-entropy fixed-stride data tables (1 KiB).
pub const MIN_LE_STRUCT_TABLE_BYTES: usize = 1024;
/// Minimum byte size for sparse / low-entropy 16-bit GBA tilemaps (1 KiB).
pub const MIN_LE_TILEMAP_BYTES: usize = 1024;
/// Minimum byte size for low-color / sparse 8bpp tile banks (2 KiB = 32 tiles).
pub const MIN_LE_TILES_8BPP_BYTES: usize = 2048;
/// Minimum byte size for low-color / sparse 4bpp tile banks (1 KiB = 32 tiles).
pub const MIN_LE_TILES_4BPP_BYTES: usize = 1024;
/// Minimum byte size for standalone 1bpp bitmap fonts (512 B = 64 8×8 glyphs).
pub const MIN_LE_FONT_1BPP_BYTES: usize = 512;

/// Candidate 4-byte-aligned strides for low-entropy record / pointer tables.
const LE_TABLE_STRIDES: &[usize] = &[4, 8, 12, 16, 20, 24, 28, 32, 36, 40, 48, 64];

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
fn le_block_has_code_signature(blk: &[u8]) -> bool {
    if window_has_code_signature(blk) {
        return true;
    }
    if blk.len() < 32 {
        return false;
    }

    // ARM32 checks
    let words = blk.as_chunks::<4>().0;
    let mut al_cond = 0usize;
    let mut arm_bx_any = 0usize;
    for &wb in words {
        let w = u32::from_le_bytes(wb);
        if (w & 0xF000_0000) == 0xE000_0000 && w != 0xEEEE_EEEE && w != 0xE000_0000 {
            al_cond += 1;
        }
        // STMFD sp!, {..., lr} | LDMFD sp!, {..., pc} | BX lr
        if (w & 0xFFFF_4000) == 0xE92D_4000
            || (w & 0xFFFF_8000) == 0xE8BD_8000
            || w == 0xE12F_FF1E
        {
            return true;
        }
        // ARM BX r0..r15 (e.g. GCC __call_via_rN veneers)
        if (w & 0xFFFF_FFF0) == 0xE12F_FF10 {
            arm_bx_any += 1;
        }
    }
    if arm_bx_any >= 2 || (words.len() >= 16 && al_cond * 100 >= words.len() * 32) {
        return true;
    }

    // Thumb16 checks
    let hws = blk.as_chunks::<2>().0;
    let mut push_any = 0usize;
    let mut bx_lr = 0usize;
    let mut bl_pairs = 0usize;
    let mut pc_ldr = 0usize;
    let mut ldr_r1_pc4 = 0usize;
    let mut mov_pc_reg = 0usize;

    for i in 0..hws.len() {
        let hw = u16::from_le_bytes(hws[i]);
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

    if push_any >= 3
        || bx_lr >= 2
        || bl_pairs >= 3
        || (bx_lr >= 1 && pc_ldr >= 3)
        || (mov_pc_reg >= 1 && pc_ldr >= 1)
        || ldr_r1_pc4 >= 3
    {
        return true;
    }
    false
}

/// Sliding-window strict code check over an entire candidate region.
fn le_region_has_code_signature(slice: &[u8]) -> bool {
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
fn is_ascii_text_block(blk: &[u8]) -> bool {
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

/// Returns `true` if `blk` is pure constant or `>= 98%` a single byte (or `>= 95%` `0xFF`).
fn is_pure_padding_block(blk: &[u8]) -> bool {
    if blk.is_empty() {
        return true;
    }
    let mut counts = [0usize; 256];
    let mut max_c = 0usize;
    for &b in blk {
        let c = &mut counts[b as usize];
        *c += 1;
        if *c > max_c {
            max_c = *c;
        }
    }
    max_c * 100 >= blk.len() * 98 || counts[0xFF] * 100 >= blk.len() * 95
}

/// Returns `true` if `blk` is a simple repeating 1, 2, or 4-byte fill pattern (`>= 95%` match).
fn is_repeating_fill_pattern(blk: &[u8]) -> bool {
    if blk.len() < 16 {
        return true;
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

/// Returns `true` if `blk` contains a significant density of Wait State 0 (`0x08xxxxxx`) ROM pointers.
fn has_rom_pointer_cluster(blk: &[u8], effective_rom_len: usize) -> bool {
    let words = blk.as_chunks::<4>().0;
    if words.len() < 16 {
        return false;
    }
    let min_bus = ROM_BUS_BASE.saturating_add(HEADER_SIZE as u32);
    let max_bus = ROM_BUS_BASE.saturating_add(effective_rom_len as u32);
    let ptrs = words
        .iter()
        .filter(|&&w| {
            let v = u32::from_le_bytes(w);
            v >= min_bus && v < max_bus
        })
        .count();
    ptrs * 100 >= words.len() * 15
}

/// Returns `true` if `blk` looks like a smooth signed or unsigned 8-bit PCM audio waveform.
fn looks_like_pcm8_block(blk: &[u8]) -> bool {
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
fn eval_pointer_struct_stride(
    window: &[u8],
    table_offset: usize,
    stride: usize,
    h_overall: f64,
    effective_rom_len: usize,
) -> Option<f64> {
    let rows = window.len() / stride;
    let min_rows = if stride <= 32 { 16 } else { 8 };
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

    for col in (0..stride).step_by(4) {
        if col + 4 > stride {
            break;
        }
        let mut valid_ptrs = 0usize;
        let mut local_forward_ptrs = 0usize;
        let mut nulls = 0usize;
        let mut distinct: HashSet<u32> = HashSet::new();
        for row in records.iter() {
            let v = u32::from_le_bytes([row[col], row[col + 1], row[col + 2], row[col + 3]]);
            if is_valid_rom_or_wram_ptr(v, min_rom_bus, max_rom_bus) {
                valid_ptrs += 1;
                if v >= local_switch_lo && v < local_switch_hi {
                    local_forward_ptrs += 1;
                }
                if distinct.len() < 64 {
                    distinct.insert(v);
                }
            } else if v == 0 {
                nulls += 1;
            }
        }
        // Reject compiler switch jump tables whose targets all land within +16 KiB right after the table
        if valid_ptrs > 0 && local_forward_ptrs * 100 >= valid_ptrs * 50 {
            return None;
        }
        if valid_ptrs * 100 >= rows * 55
            && (valid_ptrs + nulls) * 100 >= rows * 85
            && distinct.len() >= 3
        {
            ptr_cols += 1;
            max_distinct_ptrs = max_distinct_ptrs.max(distinct.len());
            for m in &mut ptr_col_mask[col..col + 4] {
                *m = true;
            }
        }
    }

    if ptr_cols == 0 || max_distinct_ptrs < 3 {
        return None;
    }

    // For stride >= 8 with a single pointer column, require non-pointer columns to be structured
    let col_h = column_entropies(&records);
    let mean_col = col_h.iter().sum::<f64>() / stride as f64;
    if stride >= 8 && ptr_cols == 1 {
        let mut structured_non_ptr = 0usize;
        let non_ptr_cols = stride - 4;
        for (c, &h) in col_h.iter().enumerate() {
            if !ptr_col_mask[c] && h <= 1.8 {
                structured_non_ptr += 1;
            }
        }
        if mean_col > h_overall * 0.88 && structured_non_ptr * 4 < non_ptr_cols {
            return None;
        }
    }

    // Score prefers higher pointer-column density (normalized by stride) and stronger entropy drop
    let drop = (h_overall - mean_col).max(0.0);
    let ptr_density = (ptr_cols * 4) as f64 / stride as f64;
    Some(ptr_density * 4.0 + drop)
}

/// Evaluate whether `window` is a low-entropy multi-column fixed-stride record table at `stride`.
fn eval_low_entropy_record_stride(
    window: &[u8],
    stride: usize,
    h_overall: f64,
    min_rows: usize,
    min_bytes: usize,
) -> Option<f64> {
    if stride < 8 {
        return None;
    }
    if !(0.25..=4.50).contains(&h_overall) {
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
    // Relative + absolute drop suitable for low-entropy tables (H in 0.25..4.5)
    if entropy_drop < 0.25 || mean_col > h_overall * 0.72 || max_col < 0.80 || max_col - min_col < 0.80
    {
        return None;
    }

    // Coprime periodicity check: stride must clearly beat both stride+1 and stride-1
    let h_plus = mean_col_entropy_at(aligned, stride + 1)?;
    let h_minus = mean_col_entropy_at(aligned, stride - 1)?;
    let coprime_drop = (h_plus - mean_col).min(h_minus - mean_col);
    if coprime_drop < 0.20 || coprime_drop < entropy_drop * 0.60 {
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
        if col_h[col] <= 1.0 || zero_or_ff * 100 >= rows * 90 {
            constrained_cols += 1;
        }
        if col_h[col] >= 0.80 && distinct_c >= 4 {
            varying_cols += 1;
        }
    }
    if constrained_cols * 2 < stride || varying_cols < 1 {
        return None;
    }

    // Reject 16-bit screenblock tilemaps (all odd bytes <= 0x0F with high zero rate and stride <= 16)
    let odd_le_0f = aligned
        .iter()
        .skip(1)
        .step_by(2)
        .filter(|&&b| b <= 0x0F)
        .count();
    let total_odd = aligned.len() / 2;
    if odd_le_0f * 100 >= total_odd * 92 && stride <= 8 {
        // Let the tilemap or smooth LUT scanner handle pure 16-bit hi<=0x0F streams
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

/// Evaluate whether `window` is a smooth 32-bit or 16-bit LUT / offset / heightmap table.
fn eval_smooth_lut(window: &[u8], h_overall: f64) -> Option<usize> {
    if window.len() < MIN_LE_PTR_TABLE_BYTES || !(0.30..=4.50).contains(&h_overall) {
        return None;
    }
    // Mode A: 32-bit LE entries where upper 16 bits are 0x0000 or 0xFFFF in >= 95% of entries
    let words = window.as_chunks::<4>().0;
    if words.len() >= 128 {
        let mut hi_ext = 0usize;
        let mut smooth_pairs = 0usize;
        let mut non_zero = 0usize;
        let mut distinct: HashSet<i32> = HashSet::new();
        let mut prev: Option<i32> = None;
        for &wb in words {
            let v = i32::from_le_bytes(wb);
            let hi = u16::from_le_bytes([wb[2], wb[3]]);
            if hi == 0x0000 || hi == 0xFFFF {
                hi_ext += 1;
            }
            if v != 0 {
                non_zero += 1;
            }
            if distinct.len() < 64 {
                distinct.insert(v);
            }
            if let Some(p) = prev {
                if (v as i64 - p as i64).abs() <= 16 {
                    smooth_pairs += 1;
                }
            }
            prev = Some(v);
        }
        if hi_ext * 100 >= words.len() * 95
            && non_zero * 100 >= words.len() * 20
            && distinct.len() >= 8
            && smooth_pairs * 100 >= (words.len() - 1) * 78
        {
            return Some(4);
        }
    }
    None
}

fn detect_low_entropy_table_window(
    window: &[u8],
    table_offset: usize,
    effective_rom_len: usize,
) -> Option<(usize, LowEntropyTableKind)> {
    if window.len() < MIN_LE_PTR_TABLE_BYTES
        || is_pure_padding_block(window)
        || is_repeating_fill_pattern(window)
        || is_ascii_text_block(window)
        || le_region_has_code_signature(window)
        || looks_like_pcm8_block(window)
    {
        return None;
    }
    let h_overall = shannon_entropy(window);
    if h_overall < 0.20 || h_overall > 6.80 {
        return None;
    }

    // 1. Pointer-bearing struct/pointer tables (highest confidence)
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

    // 2. Low-entropy multi-column fixed-stride record tables
    if window.len() >= MIN_LE_STRUCT_TABLE_BYTES && h_overall <= 4.50 {
        let mut best_rec: Option<(usize, f64)> = None;
        for &stride in LE_TABLE_STRIDES {
            if let Some(drop) =
                eval_low_entropy_record_stride(window, stride, h_overall, 16, MIN_LE_STRUCT_TABLE_BYTES)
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
                if s >= 8 && s < chosen && chosen.is_multiple_of(s) {
                    if let Some(d) =
                        eval_low_entropy_record_stride(window, s, h_overall, 16, MIN_LE_STRUCT_TABLE_BYTES)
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

    // 3. Smooth 32-bit LUT / heightmap / offset arrays
    if let Some(stride) = eval_smooth_lut(window, h_overall) {
        return Some((stride, LowEntropyTableKind::SmoothLut));
    }

    None
}

/// Scan an unclaimed byte range `[range_start, range_end)` for pointer-bearing
/// and low-entropy fixed-stride record/LUT tables (`rom.data-table`).
#[must_use]
pub fn scan_low_entropy_data_tables_in_range(
    rom: &[u8],
    range_start: usize,
    range_end: usize,
) -> Vec<LowEntropyDataTable> {
    let effective_len = rom.len().min(MAX_ROM_SIZE);
    let end = range_end.min(effective_len);
    let start = range_start.max(MIN_LE_SCAN_OFFSET);
    let mut pos = (start.saturating_add(3)) & !3;
    if pos >= end || end - pos < MIN_LE_PTR_TABLE_BYTES {
        return Vec::new();
    }

    const WIN_SIZE: usize = 1024;
    const STEP: usize = 256;

    let mut out = Vec::new();
    while pos + MIN_LE_PTR_TABLE_BYTES <= end {
        if rom[pos..pos + 4].iter().all(|&b| b == 0xFF) {
            pos += 4;
            continue;
        }
        let wlen = WIN_SIZE.min(end - pos) & !3;
        if wlen < MIN_LE_PTR_TABLE_BYTES {
            break;
        }
        let Some((stride, kind)) =
            detect_low_entropy_table_window(&rom[pos..pos + wlen], pos, effective_len)
        else {
            pos += STEP;
            continue;
        };

        // Extend forward in chunks of `ext_step` (multiple of stride, ~512 B)
        let ext_step = ((512 / stride).max(4)) * stride;
        let run_start = pos;
        let mut run_end = pos + (wlen / stride) * stride;
        let mut cursor = run_end;
        while cursor + ext_step <= end {
            let blk = &rom[cursor..cursor + ext_step];
            let ok = if is_pure_padding_block(blk)
                || is_repeating_fill_pattern(blk)
                || is_ascii_text_block(blk)
                || le_block_has_code_signature(blk)
                || looks_like_pcm8_block(blk)
            {
                false
            } else {
                let h = shannon_entropy(blk);
                match kind {
                    LowEntropyTableKind::PointerStruct => {
                        eval_pointer_struct_stride(blk, cursor, stride, h, effective_len).is_some()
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

        // Trim leading/trailing padding on `stride` boundaries
        let (trim_start, trim_end) =
            trim_padding_aligned(&rom[run_start..run_end], run_start, stride.max(4), 128);
        let run_len = (trim_end.saturating_sub(trim_start) / stride) * stride;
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
                pos = (trim_start + run_len + 3) & !3;
                continue;
            }
        }
        pos = run_end.max(run_start + STEP);
    }

    out
}

// ---------------------------------------------------------------------------
// Scanner 2: Sparse / Low-Entropy 16-bit GBA Tilemaps (`gfx.gba-tilemap`)
// ---------------------------------------------------------------------------

const LE_TM_BLOCK_BYTES: usize = 512;
const LE_TM_SCAN_STEP: usize = 256;

fn block_passes_le_tilemap(blk: &[u8], effective_rom_len: usize) -> bool {
    if blk.len() < LE_TM_BLOCK_BYTES || !blk.len().is_multiple_of(2) {
        return false;
    }
    if is_pure_padding_block(blk)
        || le_block_has_code_signature(blk)
        || is_ascii_text_block(blk)
        || has_rom_pointer_cluster(blk, effective_rom_len)
        || looks_like_pcm8_block(blk)
    {
        return false;
    }

    let h = shannon_entropy(blk);
    if !(0.10..4.50).contains(&h) {
        return false;
    }

    let entries = blk.as_chunks::<2>().0;
    let count = entries.len();
    if count < 256 {
        return false;
    }

    let mut pal_nz = [0usize; 16];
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
            if (w & 0x0C00) != 0 {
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

    // Sparse flip bits on non-zero entries
    if flip_nz * 100 > nz_count * 45 {
        return false;
    }

    // Strong palette-bank concentration on non-zero entries (top 2 banks >= 90%)
    pal_nz.sort_unstable();
    let top2 = pal_nz[15] + pal_nz[14];
    if top2 * 100 < nz_count * 90 && hi_le_0f * 100 < count * 92 {
        return false;
    }

    // 1D horizontal coherence OR 2D row-stride coherence (stride 16, 32, or 64 tiles)
    let h_ok = nz_pairs_h >= 8 && coherent_h * 100 >= nz_pairs_h * 45;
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

const LE_T8_BLOCK_BYTES: usize = 1024;
const LE_T8_SCAN_STEP: usize = 256;

fn block_passes_le_8bpp(blk: &[u8], effective_rom_len: usize) -> bool {
    if blk.len() < LE_T8_BLOCK_BYTES || !blk.len().is_multiple_of(64) {
        return false;
    }
    if is_pure_padding_block(blk)
        || is_repeating_fill_pattern(blk)
        || le_block_has_code_signature(blk)
        || is_ascii_text_block(blk)
        || has_rom_pointer_cluster(blk, effective_rom_len)
        || looks_like_pcm8_block(blk)
    {
        return false;
    }

    let h = shannon_entropy(blk);
    if !(0.35..4.50).contains(&h) {
        return false;
    }

    // Reject 16-bit screenblock tilemaps (odd bytes heavily 0x00)
    let odd_zero = blk.iter().skip(1).step_by(2).filter(|&&b| b == 0x00).count();
    let even_zero = blk.iter().step_by(2).filter(|&&b| b == 0x00).count();
    if odd_zero * 100 >= (blk.len() / 2) * 85 && odd_zero > even_zero + blk.len() / 8 {
        return false;
    }

    let mut seen = [false; 256];
    let mut distinct_bytes = 0usize;
    let mut non_zero_bytes = 0usize;
    let mut same_nib_nz = 0usize;
    for &b in blk {
        if !seen[b as usize] {
            seen[b as usize] = true;
            distinct_bytes += 1;
        }
        if b != 0 {
            non_zero_bytes += 1;
            if (b & 0x0F) == (b >> 4) {
                same_nib_nz += 1;
            }
        }
    }
    if distinct_bytes < 4 || non_zero_bytes * 100 < blk.len() * 6 {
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
                if a != 0 || b != 0 {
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
                    if a != 0 || b != 0 {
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
                if r0[c] != 0 || r1[c] != 0 {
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
    let hn = if non_zero_bytes > 0 {
        same_nib_nz as f64 / non_zero_bytes as f64
    } else {
        0.0
    };

    // Estimate 4bpp per-32B unique-nibble count (8bpp uses palette indices spread across nibbles)
    let mut sum_nib32 = 0usize;
    let mut nz_t32 = 0usize;
    for tile in blk.as_chunks::<32>().0 {
        let mut mask = 0u16;
        let mut nz = false;
        for &b in tile {
            if b != 0 {
                nz = true;
            }
            mask |= 1u16 << (b & 0x0F);
            mask |= 1u16 << (b >> 4);
        }
        if nz {
            nz_t32 += 1;
            sum_nib32 += mask.count_ones() as usize;
        }
    }
    let mean_nib32 = if nz_t32 > 0 {
        sum_nib32 as f64 / nz_t32 as f64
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

    // Case B: Linear Mode-4 / bitmap (row stride 240, 160, 128, 120, or 64)
    if hb8 >= 0.34 && (hb8 > hn + 0.06 || distinct_bytes >= 8) {
        for row_stride in [240usize, 160, 128, 120, 64] {
            if blk.len() <= row_stride * 2 {
                continue;
            }
            let mut vr_t = 0usize;
            let mut vr_m = 0usize;
            for i in 0..(blk.len() - row_stride) {
                let a = blk[i];
                let b = blk[i + row_stride];
                if a != 0 || b != 0 {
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
        || has_rom_pointer_cluster(blk, effective_rom_len)
        || looks_like_pcm8_block(blk)
    {
        return false;
    }

    let h = shannon_entropy(blk);
    if !(0.35..4.50).contains(&h) {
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
    for &b in blk {
        if !seen[b as usize] {
            seen[b as usize] = true;
            distinct_bytes += 1;
        }
        block_nib_mask |= 1u16 << (b & 0x0F);
        block_nib_mask |= 1u16 << (b >> 4);
    }
    // Require at least 3 distinct bytes and at least 3 distinct nibble values (rejects 1-bit 0/1 grids)
    if distinct_bytes < 3 || block_nib_mask.count_ones() < 3 {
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
        let mut non_zero = false;
        for &b in tile {
            if b != 0 {
                non_zero = true;
            }
            nib_mask |= 1u16 << (b & 0x0F);
            nib_mask |= 1u16 << (b >> 4);
        }
        if non_zero {
            non_empty_tiles += 1;
            sum_unique_nibbles += nib_mask.count_ones() as usize;
        }

        for r in 0..8 {
            let row = &tile[r * 4..r * 4 + 4];
            for c in 0..4 {
                let b = row[c];
                let lo = b & 0x0F;
                let hi = b >> 4;
                if lo != 0 || hi != 0 {
                    hn_t += 1;
                    if lo == hi {
                        hn_m += 1;
                    }
                }
                if c < 3 {
                    let nlo = row[c + 1] & 0x0F;
                    if hi != 0 || nlo != 0 {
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
                if a != 0 || b != 0 {
                    vb4_t += 1;
                    if a == b {
                        vb4_m += 1;
                    }
                    let a_lo = a & 0x0F;
                    let b_lo = b & 0x0F;
                    if a_lo != 0 || b_lo != 0 {
                        vn_t += 1;
                        if a_lo == b_lo {
                            vn_m += 1;
                        }
                    }
                    let a_hi = a >> 4;
                    let b_hi = b >> 4;
                    if a_hi != 0 || b_hi != 0 {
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

    if hn < 0.16 || vn < 0.20 || vb4 < 0.10 {
        return false;
    }

    // Disambiguate against 8bpp and non-4B-stride data by checking stride 3, 5, and 8
    let stride_match_nz = |stride: usize| -> f64 {
        let mut t = 0usize;
        let mut m = 0usize;
        for i in 0..(blk.len() - stride) {
            let a = blk[i];
            let b = blk[i + stride];
            if a != 0 || b != 0 {
                t += 1;
                if a == b {
                    m += 1;
                }
            }
        }
        if t > 0 { m as f64 / t as f64 } else { 0.0 }
    };

    let vb3 = stride_match_nz(3);
    let vb5 = stride_match_nz(5);
    let vb8 = stride_match_nz(8);
    let hb1 = stride_match_nz(1);

    // Reject if 8bpp dominates
    if hb1 > hn + 0.08 && vb8 > vb4 + 0.08 {
        return false;
    }

    // 4-byte row stride must actually beat off-stride 3 & 5 (rejects 1D runs and 8bpp false hits)
    let off_stride_max = vb3.max(vb5);
    if vb4 < off_stride_max * 1.05 {
        return false;
    }

    // Either strong overall 4bpp correlation OR clear 4-byte row-stride dominance over stride 3 & 5
    let strong_4bpp = hn >= 0.26 && vn >= 0.26 && vb4 >= 0.14;
    let stride4_dominant = vb4 >= vb3 * 1.25 + 0.03 && vb4 >= vb5 * 1.25 + 0.03;

    strong_4bpp || stride4_dominant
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
}
