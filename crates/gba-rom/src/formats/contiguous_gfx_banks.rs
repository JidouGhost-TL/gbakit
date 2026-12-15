//! Contiguous unclaimed-gap raw graphics & tilemap structural scanners for GBA ROMs.
//!
//! Recovers three clean, strictly validated uncompressed graphics asset classes in
//! unclaimed ROM gaps after all specialized studio, archive, audio, compression,
//! PPU, pointer-table (D1), and contiguous text/PCM8/table (D3) scanners have run:
//!
//! 1. **`gfx.gba-tiles-4bpp`** — Contiguous uncompressed 4bpp 8×8 tileset banks
//!    (32B-aligned, `>= 2 KiB` / `>= 64` tiles) validated via 2D intra-tile
//!    row-to-row 4-byte spatial correlation, horizontal & vertical nibble
//!    coherence, bounded per-tile unique-nibble cardinality, entropy (`H < 6.8`),
//!    and strict ARM/Thumb code, text, PCM8, and 8bpp rejection.
//! 2. **`gfx.gba-tilemap`** — Contiguous GBA BG screenblock tilemap banks
//!    (4B-aligned, `>= 1 KiB` / `>= 512` `u16` entries) validated via strong
//!    palette-bank concentration (top 1–3 banks `>= 85%`), sparse flip bits,
//!    coherent adjacent tile-index progression, and strict code/text/constant
//!    rejection.
//! 3. **`gfx.gba-tiles-8bpp`** — Contiguous uncompressed 8bpp 8×8 tileset and
//!    Mode-4 bitmap banks (64B-aligned, `>= 4 KiB` / `>= 64` tiles) validated via
//!    strong 2D byte-level horizontal and 8-byte (or 240-byte Mode-4) row-to-row
//!    correlation, bounded palette-index entropy (`H in 1.0..6.5`), 8bpp-over-4bpp
//!    disambiguation, and strict code/text/PCM8 rejection.

#![forbid(unsafe_code)]

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::formats::contiguous_typed_banks::{region_has_code_signature, window_has_code_signature};
use crate::{HEADER_SIZE, MAX_ROM_SIZE, ROM_BUS_BASE};

/// Minimum byte length for a contiguous 4bpp tileset bank (256 B = 8 tiles).
pub const MIN_TILES_4BPP_BYTES: usize = 256;
/// Block size for 4bpp tileset scanning (512 B = 16 tiles).
const TILES_4BPP_BLOCK_BYTES: usize = 512;
/// Step size when scanning for 4bpp tileset blocks (128 B = 4 tiles).
const TILES_4BPP_SCAN_STEP: usize = 128;

/// Minimum byte length for a contiguous BG tilemap bank (256 B = 128 `u16` entries).
pub const MIN_TILEMAP_BYTES: usize = 256;
/// Block size for BG tilemap scanning (512 B = 256 `u16` entries).
const TILEMAP_BLOCK_BYTES: usize = 512;
/// Step size when scanning for BG tilemap blocks (128 B = 64 `u16` entries).
const TILEMAP_SCAN_STEP: usize = 128;

/// Minimum byte length for a contiguous 8bpp tileset / Mode-4 bitmap bank (256 B = 4 tiles).
pub const MIN_TILES_8BPP_BYTES: usize = 256;
/// Block size for 8bpp tileset scanning (512 B = 8 tiles).
const TILES_8BPP_BLOCK_BYTES: usize = 512;
/// Step size when scanning for 8bpp tileset blocks (128 B = 2 tiles).
const TILES_8BPP_SCAN_STEP: usize = 128;

/// Minimum byte length for a contiguous 15-bit RGB555 direct-color bitmap bank (512 B = 256 pixels).
pub const MIN_BITMAP_RGB555_BYTES: usize = 512;
/// Block size for RGB555 bitmap scanning (512 B = 256 pixels).
const BITMAP_RGB555_BLOCK_BYTES: usize = 512;
/// Step size when scanning for RGB555 bitmap blocks (256 B = 128 pixels).
const BITMAP_RGB555_SCAN_STEP: usize = 256;

/// A discovered contiguous uncompressed 4bpp tileset bank (`gfx.gba-tiles-4bpp`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContiguousTiles4bppBank {
    /// ROM file offset where the tileset begins (32-byte aligned).
    pub offset: usize,
    /// Exact byte length of the tileset (`>= 2048`, multiple of 32 bytes).
    pub size: usize,
    /// Number of 8×8 4bpp tiles (`size / 32`).
    pub tile_count: usize,
}

/// A discovered contiguous GBA BG screenblock tilemap bank (`gfx.gba-tilemap`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContiguousTilemapBank {
    /// ROM file offset where the tilemap begins (4-byte aligned).
    pub offset: usize,
    /// Exact byte length of the tilemap (`>= 1024`, multiple of 2 bytes).
    pub size: usize,
    /// Number of 16-bit screenblock entries (`size / 2`).
    pub entry_count: usize,
}

/// Layout flavor of a contiguous 8bpp graphics bank.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tiles8bppLayout {
    /// 8×8 tiled 8bpp character data (64 bytes per tile, 8-byte row stride).
    Tiled8x8,
    /// GBA Mode-4 linear 240×160 8bpp bitmap frame(s) (240-byte row stride).
    Mode4Bitmap,
}

/// Minimum byte length for a contiguous 1bpp bitmap font bank (1 KiB = 128 8×8 glyphs).
pub const MIN_FONT_1BPP_BANK_BYTES: usize = 1024;
/// Block size for 1bpp font scanning (512 B).
const FONT_1BPP_BLOCK_BYTES: usize = 512;
/// Step size when scanning for 1bpp font blocks (256 B).
const FONT_1BPP_SCAN_STEP: usize = 256;

/// A discovered contiguous 1bpp bitmap font bank (`gfx.gba-font-1bpp`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContiguousFont1bppBank {
    /// ROM file offset where the font begins (4-byte aligned).
    pub offset: usize,
    /// Exact byte length of the font (`>= 512`, multiple of 8 bytes).
    pub size: usize,
    /// Number of 8-byte glyph units (`size / 8`).
    pub glyph_count: usize,
}

/// A discovered contiguous 15-bit RGB555 direct-color bitmap bank (`gfx.gba-bitmap-rgb555`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContiguousBitmapRgb555Bank {
    /// ROM file offset where the bitmap begins (4-byte aligned).
    pub offset: usize,
    /// Exact byte length of the bitmap (`>= 2048`, multiple of 2 bytes).
    pub size: usize,
    /// Number of 15-bit RGB555 pixels (`size / 2`).
    pub pixel_count: usize,
}

/// A discovered contiguous uncompressed 8bpp tileset / Mode-4 bitmap bank (`gfx.gba-tiles-8bpp`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContiguousTiles8bppBank {
    /// ROM file offset where the bank begins (64-byte aligned).
    pub offset: usize,
    /// Exact byte length of the bank (`>= 4096`, multiple of 64 bytes).
    pub size: usize,
    /// Number of 64-byte tile units (`size / 64`).
    pub tile_count: usize,
    /// Detected 8bpp layout (`Tiled8x8` or `Mode4Bitmap`).
    pub layout: Tiles8bppLayout,
}

// ---------------------------------------------------------------------------
// Shared Rejection & Statistics Helpers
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

/// Strict ARM32/Thumb16 code rejection for raw graphics/tilemap gaps.
///
/// Combines `window_has_code_signature` with explicit single-prologue/epilogue
/// and Thumb literal-load/branch-table rejection so genuine ARM/Thumb functions
/// are never claimed as graphics or tilemaps.
fn gfx_block_has_code_signature(blk: &[u8]) -> bool {
    if window_has_code_signature(blk) {
        return true;
    }
    if blk.len() < 32 {
        return false;
    }

    // Check ARM32 prologues/epilogues/BX lr and AL-condition density (requiring genuine
    // ARM32 opcode diversity so Palette-14 0xE0xx tilemaps and 0xE0..0xEF 8bpp tilesets
    // are not falsely rejected as ARM32 code).
    let words = blk.as_chunks::<4>().0;
    let mut arm_pro = 0usize;
    let mut arm_epi = 0usize;
    let mut arm_bx = 0usize;
    let mut al_cond = 0usize;
    let mut arm_strong = 0usize;
    for &wb in words {
        if wb[0] == wb[1] && wb[1] == wb[2] && wb[2] == wb[3] {
            continue;
        }
        let w = u32::from_le_bytes(wb);
        if (w & 0xF000_0000) == 0xE000_0000 && w != 0xE000_0000 {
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
        if (w & 0xFFFF_4000) == 0xE92D_4000 {
            arm_pro += 1;
        } else if (w & 0xFFFF_8000) == 0xE8BD_8000 {
            arm_epi += 1;
        } else if w == 0xE12F_FF1E || (w & 0x0FFF_FF00) == 0x079F_F100 {
            arm_bx += 1;
        }
    }
    if arm_pro >= 1 || arm_epi >= 1 || arm_bx >= 1 {
        return true;
    }
    if words.len() >= 16 && al_cond * 100 >= words.len() * 35 && arm_strong >= 2 {
        return true;
    }

    // Check Thumb16 PUSH {lr}, POP {pc}, BX lr, BL pairs, and unrolled Thumb-16 function bodies.
    let hws = blk.as_chunks::<2>().0;
    let mut push_lr = 0usize;
    let mut pop_pc = 0usize;
    let mut bx_lr = 0usize;
    let mut bl_pairs = 0usize;
    let mut mov_reg = 0usize;
    let mut pc_ldr = 0usize;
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
        } else if hw == 0x4770 {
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
                return true;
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

    if push_lr >= 1 || pop_pc >= 1 || bx_lr >= 2 || bl_pairs >= 2 || unrolled_thumb {
        return true;
    }
    false
}

/// Sliding-window strict code check over an entire candidate graphics/tilemap region.
fn gfx_region_has_code_signature(slice: &[u8]) -> bool {
    if region_has_code_signature(slice) {
        return true;
    }
    let win = 512usize;
    if slice.len() <= win {
        return gfx_block_has_code_signature(slice);
    }
    let mut pos = 0usize;
    while pos < slice.len() {
        let end = (pos + win).min(slice.len());
        if gfx_block_has_code_signature(&slice[pos..end]) {
            return true;
        }
        if end == slice.len() {
            break;
        }
        pos += win / 2;
    }
    false
}

/// Returns `true` if `blk` is mostly printable ASCII or NUL-separated ASCII text.
///
/// Rejects 16-bit structured data (such as BG tilemaps with palette bank 2 = `0x20`
/// or palette bank 7 = `0x70` in every odd byte) by requiring odd-byte diversity.
fn is_text_like_block(blk: &[u8]) -> bool {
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
    if max_odd * 100 >= odd_total * 65 || same_adj * 100 >= blk.len() * 25 {
        return false;
    }
    printable * 100 >= blk.len() * 82
        && alnum_space * 100 >= blk.len() * 55
        && alpha * 100 >= blk.len() * 35
        && word_sep * 100 >= blk.len() * 4
}

/// Returns `true` if `blk` is constant or dominated by a single padding byte (`>= 94%`).
fn is_constant_or_padding_block(blk: &[u8]) -> bool {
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
    max_c * 100 >= blk.len() * 94
}

/// Returns `true` if `blk` contains a significant density of Wait State 0 (`0x08xxxxxx`) ROM pointers
/// at either 4-byte phase 0 or 2-byte phase 2 (preventing shifted pointer tables from mimicking tiles).
fn has_rom_pointer_cluster(blk: &[u8], effective_rom_len: usize) -> bool {
    let min_bus = ROM_BUS_BASE.saturating_add(HEADER_SIZE as u32);
    let max_bus = ROM_BUS_BASE.saturating_add(effective_rom_len as u32);
    for phase in [0usize, 2] {
        if blk.len() < phase + 64 {
            continue;
        }
        let words = blk[phase..].as_chunks::<4>().0;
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
        // Quiet low-amplitude unsigned PCM8 waveform oscillating tightly around 0x80
        // (e.g. 0x78..0x88) so quiet audio tails are not misclassified as 8bpp graphics.
        if !signed && (4..=32).contains(&distinct) && same_adj * 100 < n * 55 {
            let nf = n as f64;
            let mean = sum_x / nf;
            let var = (sum_x2 / nf) - mean * mean;
            let pairs = (n - 1) as f64;
            let mean_dx = sum_abs_dx / pairs;
            if mean.abs() <= 8.0 && var > 1.0 && var <= 144.0 && mean_dx <= 4.5 {
                let near_80 = blk.iter().filter(|&&b| b.abs_diff(0x80) <= 16).count();
                if near_80 * 100 >= n * 80 {
                    return true;
                }
            }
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
        if var <= 4.0 {
            continue;
        }
        let std = var.sqrt();
        let pairs = (n - 1) as f64;
        let mean_dx = sum_abs_dx / pairs;
        let r1 = ((sum_prev_curr / pairs) - mean * mean) / var;
        let zcr_rate = zcr as f64 / pairs;
        // Normal signed/unsigned PCM8 waveform
        if var > 144.0
            && mean_dx <= 28.0
            && mean_dx <= 0.78 * std
            && r1 >= 0.65
            && (0.005..=0.32).contains(&zcr_rate)
        {
            return true;
        }
        // Quiet low-amplitude unsigned PCM8 waveform oscillating tightly around 0x80
        // (e.g. 0x78..0x88) so quiet audio tails are not misclassified as 8bpp graphics.
        if !signed
            && mean.abs() <= 6.0
            && var <= 144.0
            && mean_dx <= 4.0
            && r1 >= 0.45
            && (0.01..=0.45).contains(&zcr_rate)
        {
            return true;
        }
    }
    false
}

/// Trim leading/trailing uniform `0xFF` padding (any `>= align`) and large
/// uniform `0x00` padding runs (`>= 256 B`) while preserving `align`-byte boundaries.
fn trim_gfx_padding(slice: &[u8], base_offset: usize, align: usize) -> (usize, usize) {
    let mut start = 0usize;
    let mut end = slice.len() - (slice.len() % align);

    // Trim leading 0xFF blocks (any multiple of `align`)
    while start + align <= end && slice[start..start + align].iter().all(|&b| b == 0xFF) {
        start += align;
    }
    // Trim leading 0x00 runs >= 256 B (keeping at most 1 blank tile if smaller)
    let zero_thresh = 256usize.max(align);
    while start + zero_thresh <= end && slice[start..start + zero_thresh].iter().all(|&b| b == 0x00)
    {
        start += align;
    }

    // Trim trailing 0xFF blocks
    while end >= start + align && slice[end - align..end].iter().all(|&b| b == 0xFF) {
        end -= align;
    }
    // Trim trailing 0x00 runs >= 256 B
    while end >= start + zero_thresh && slice[end - zero_thresh..end].iter().all(|&b| b == 0x00) {
        end -= align;
    }

    (base_offset + start, base_offset + end)
}

// ---------------------------------------------------------------------------
// Scanner 1: `gfx.gba-tiles-4bpp` (Contiguous Uncompressed 4bpp Tileset Banks)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
struct Tiles4bppBlockStats {
    non_empty_tiles: usize,
    total_tiles: usize,
    distinct_bytes: usize,
    horiz_nib_match_nz: f64,
    horiz_nib_near_nz: f64,
    vert_nib_match_nz: f64,
    vert_nib_near_nz: f64,
    vert_byte_match_s4_nz: f64,
    vert_byte_match_s8_nz: f64,
    horiz_byte_match_nz: f64,
    mean_unique_nibbles: f64,
    entropy: f64,
}

fn compute_4bpp_block_stats(blk: &[u8]) -> Tiles4bppBlockStats {
    let len32 = blk.len() & !31;
    let sample = &blk[..len32];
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

    let mut hn_nz_total = 0usize;
    let mut hn_nz_match = 0usize;
    let mut hn_nz_near = 0usize;
    let mut vn_nz_total = 0usize;
    let mut vn_nz_match = 0usize;
    let mut vn_nz_near = 0usize;
    let mut vb4_nz_total = 0usize;
    let mut vb4_nz_match = 0usize;

    for tile in sample.as_chunks::<32>().0 {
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

        // Horizontal nibble correlation (exact + near/dither) across each 4-byte (8-pixel) row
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
                    hn_nz_total += 1;
                    if a == b {
                        hn_nz_match += 1;
                        hn_nz_near += 1;
                    } else if a.abs_diff(b) == 1 || (c + 2 < 8 && a == pix[c + 2]) {
                        hn_nz_near += 1;
                    }
                }
            }
        }

        // Vertical 4-byte row-to-row correlation inside each 32B tile
        for r in 0..7 {
            let row0 = &tile[r * 4..r * 4 + 4];
            let row1 = &tile[(r + 1) * 4..(r + 1) * 4 + 4];
            for c in 0..4 {
                let a = row0[c];
                let b = row1[c];
                if a != 0 || b != 0 {
                    vb4_nz_total += 1;
                    if a == b {
                        vb4_nz_match += 1;
                    }
                    let a_lo = a & 0x0F;
                    let b_lo = b & 0x0F;
                    if a_lo != 0 || b_lo != 0 {
                        vn_nz_total += 1;
                        if a_lo == b_lo {
                            vn_nz_match += 1;
                            vn_nz_near += 1;
                        } else if a_lo.abs_diff(b_lo) == 1 {
                            vn_nz_near += 1;
                        }
                    }
                    let a_hi = a >> 4;
                    let b_hi = b >> 4;
                    if a_hi != 0 || b_hi != 0 {
                        vn_nz_total += 1;
                        if a_hi == b_hi {
                            vn_nz_match += 1;
                            vn_nz_near += 1;
                        } else if a_hi.abs_diff(b_hi) == 1 {
                            vn_nz_near += 1;
                        }
                    }
                }
            }
        }
    }

    // 8bpp comparison metrics (stride 8 vertical & byte-level horizontal) to disambiguate 8bpp vs 4bpp
    let len64 = len32 & !63;
    let mut hb8_nz_total = 0usize;
    let mut hb8_nz_match = 0usize;
    let mut vb8_nz_total = 0usize;
    let mut vb8_nz_match = 0usize;
    for tile in sample[..len64].as_chunks::<64>().0 {
        for r in 0..8 {
            let row = &tile[r * 8..r * 8 + 8];
            for c in 0..7 {
                let a = row[c];
                let b = row[c + 1];
                if a != 0 || b != 0 {
                    hb8_nz_total += 1;
                    if a == b {
                        hb8_nz_match += 1;
                    }
                }
            }
            if r < 7 {
                let next_row = &tile[(r + 1) * 8..(r + 1) * 8 + 8];
                for c in 0..8 {
                    let a = row[c];
                    let b = next_row[c];
                    if a != 0 || b != 0 {
                        vb8_nz_total += 1;
                        if a == b {
                            vb8_nz_match += 1;
                        }
                    }
                }
            }
        }
    }

    Tiles4bppBlockStats {
        non_empty_tiles,
        total_tiles,
        distinct_bytes,
        horiz_nib_match_nz: if hn_nz_total > 0 {
            hn_nz_match as f64 / hn_nz_total as f64
        } else {
            0.0
        },
        horiz_nib_near_nz: if hn_nz_total > 0 {
            hn_nz_near as f64 / hn_nz_total as f64
        } else {
            0.0
        },
        vert_nib_match_nz: if vn_nz_total > 0 {
            vn_nz_match as f64 / vn_nz_total as f64
        } else {
            0.0
        },
        vert_nib_near_nz: if vn_nz_total > 0 {
            vn_nz_near as f64 / vn_nz_total as f64
        } else {
            0.0
        },
        vert_byte_match_s4_nz: if vb4_nz_total > 0 {
            vb4_nz_match as f64 / vb4_nz_total as f64
        } else {
            0.0
        },
        vert_byte_match_s8_nz: if vb8_nz_total > 0 {
            vb8_nz_match as f64 / vb8_nz_total as f64
        } else {
            0.0
        },
        horiz_byte_match_nz: if hb8_nz_total > 0 {
            hb8_nz_match as f64 / hb8_nz_total as f64
        } else {
            0.0
        },
        mean_unique_nibbles: if non_empty_tiles > 0 {
            sum_unique_nibbles as f64 / non_empty_tiles as f64
        } else {
            16.0
        },
        entropy: shannon_entropy(sample),
    }
}

fn block_passes_4bpp(blk: &[u8], effective_rom_len: usize) -> bool {
    if blk.len() < TILES_4BPP_BLOCK_BYTES || !blk.len().is_multiple_of(32) {
        return false;
    }
    if is_constant_or_padding_block(blk)
        || gfx_block_has_code_signature(blk)
        || is_text_like_block(blk)
        || has_rom_pointer_cluster(blk, effective_rom_len)
        || looks_like_pcm8_block(blk)
    {
        return false;
    }
    let s = compute_4bpp_block_stats(blk);
    if s.total_tiles < 16 || s.non_empty_tiles * 5 < s.total_tiles || s.distinct_bytes < 5 {
        return false;
    }
    // Reject 2-byte / 4-byte repeating debug/padding fills (e.g. 0xDEADBEEF, 0xAA55AA55)
    // only when distinct byte cardinality is low (<= 8), so vertically-flat 4bpp tilesets
    // (where 4-byte rows repeat inside each tile) are never falsely rejected.
    if s.distinct_bytes <= 8 && blk.len() >= 32 {
        let rep4 = blk.windows(5).filter(|w| w[0] == w[4]).count();
        if rep4 * 100 >= (blk.len() - 4) * 85 {
            return false;
        }
    }
    // Reject sparse 0x00/0xFF binary bitmasks (collision masks / 1bpp alpha masks),
    // single non-zero fill-byte dominated blocks (e.g. 75% 0x5A/0xAA fill boundaries),
    // and 16-bit/32-bit signed-int tables (odd bytes or upper 16 bits dominated by 0x00/0xFF).
    let zero_or_ff = blk.iter().filter(|&&b| b == 0x00 || b == 0xFF).count();
    if zero_or_ff * 100 >= blk.len() * 82 {
        return false;
    }
    let mut nz_counts = [0usize; 256];
    let mut max_nz = 0usize;
    for &b in blk {
        if b != 0 {
            let c = &mut nz_counts[b as usize];
            *c += 1;
            if *c > max_nz {
                max_nz = *c;
            }
        }
    }
    if max_nz * 100 >= blk.len() * 72 {
        return false;
    }
    let odd_00_ff = blk
        .iter()
        .skip(1)
        .step_by(2)
        .filter(|&&b| b == 0x00 || b == 0xFF)
        .count();
    let even_00_ff = blk
        .iter()
        .step_by(2)
        .filter(|&&b| b == 0x00 || b == 0xFF)
        .count();
    if odd_00_ff * 100 >= (blk.len() / 2) * 85 && even_00_ff * 100 < (blk.len() / 2) * 45 {
        return false;
    }
    // Reject 16-bit BG tilemaps / constant-high-byte 16-bit tables where one odd byte dominates
    // (e.g., palette bank 0x02/0x04/0x10/0x20) while even bytes vary freely.
    let mut odd_counts = [0usize; 256];
    let mut even_counts = [0usize; 256];
    let mut max_odd = 0usize;
    let mut max_even = 0usize;
    let half = blk.len() / 2;
    for pair in blk.as_chunks::<2>().0 {
        let ce = &mut even_counts[pair[0] as usize];
        *ce += 1;
        if *ce > max_even {
            max_even = *ce;
        }
        let co = &mut odd_counts[pair[1] as usize];
        *co += 1;
        if *co > max_odd {
            max_odd = *co;
        }
    }
    if (max_odd * 100 >= half * 70 && max_even * 100 < half * 45)
        || (max_even * 100 >= half * 70 && max_odd * 100 < half * 45)
    {
        return false;
    }
    // Reject Shift-JIS Japanese/full-width text (lead bytes 0x81..=0x84, trail 0x40..=0xFC)
    // and UTF-16LE ASCII text (odd bytes 0x00, even bytes printable ASCII).
    let sjis_pairs = blk
        .as_chunks::<2>()
        .0
        .iter()
        .filter(|&&p| {
            ((0x81..=0x84).contains(&p[0]) && (0x40..=0xFC).contains(&p[1]))
                || ((0x81..=0x84).contains(&p[1]) && (0x40..=0xFC).contains(&p[0]))
        })
        .count();
    if sjis_pairs * 100 >= half * 45 {
        return false;
    }
    let utf16_hi0 = blk.as_chunks::<2>().0.iter().filter(|&&p| p[1] == 0x00).count();
    let utf16_print = blk
        .as_chunks::<2>()
        .0
        .iter()
        .filter(|&&p| p[1] == 0x00 && ((0x20..=0x7E).contains(&p[0]) || p[0] == 0x00))
        .count();
    if utf16_hi0 * 100 >= half * 70 && utf16_print * 100 >= utf16_hi0 * 80 {
        return false;
    }
    // Reject big-endian / coordinate ramp tables like (0x0f02, 0x0f03, 0x0f04, ...)
    if half >= 16 {
        let pairs = blk.as_chunks::<2>().0;
        let mut even_eq = 0usize;
        let mut odd_step1 = 0usize;
        for w in pairs.windows(2) {
            if w[0][0] == w[1][0] {
                even_eq += 1;
            }
            if w[0][1].abs_diff(w[1][1]) == 1 {
                odd_step1 += 1;
            }
        }
        let np = pairs.len() - 1;
        if even_eq * 100 >= np * 65 && odd_step1 * 100 >= np * 55 {
            return false;
        }
    }
    if !(0.85..6.96).contains(&s.entropy) {
        return false;
    }
    // Per-tile unique-nibble cardinality: random 32B tile has ~15.74 unique nibbles;
    // real 4bpp sprites/BG tiles use bounded subsets of the 16-color palette.
    if s.mean_unique_nibbles > 14.3 {
        return false;
    }
    // Strong 2D 8x8 4bpp spatial correlation (random: hn=6.25%, vn=6.25%, vb4=0.39%)
    let strong_4bpp = s.horiz_nib_match_nz >= 0.26
        && s.vert_nib_match_nz >= 0.26
        && s.vert_byte_match_s4_nz >= 0.12
        && s.mean_unique_nibbles <= 13.2;
    // Detailed/dithered 4bpp sprites & BG tiles (moderate 2D correlation with clear 4bpp geometry)
    let moderate_4bpp = s.horiz_nib_match_nz >= 0.18
        && s.vert_nib_match_nz >= 0.18
        && s.vert_byte_match_s4_nz >= 0.06
        && s.mean_unique_nibbles <= 13.8
        && s.entropy <= 6.85
        && (s.vert_byte_match_s4_nz >= s.vert_byte_match_s8_nz
            || s.horiz_nib_match_nz >= s.horiz_byte_match_nz + 0.04);
    // Shaded / horizontal-gradient / vertical-stroke 4bpp tiles (strong 4-byte vertical tile
    // geometry over 8-byte stride + bounded per-tile palette subset, even when exact hn is lower)
    let vertical_shaded_4bpp = s.vert_nib_match_nz >= 0.25
        && s.vert_byte_match_s4_nz >= 0.11
        && s.mean_unique_nibbles <= 12.2
        && s.entropy <= 6.85
        && s.vert_byte_match_s4_nz >= s.vert_byte_match_s8_nz + 0.03;
    // Dithered / anti-aliased 4bpp textures (strong ±1 / checkerboard horizontal nibble coherence
    // paired with 4-byte vertical tile geometry)
    let dithered_4bpp = s.horiz_nib_near_nz >= 0.34
        && s.vert_nib_match_nz >= 0.20
        && s.vert_byte_match_s4_nz >= 0.07
        && s.mean_unique_nibbles <= 13.0
        && s.entropy <= 6.85
        && s.vert_byte_match_s4_nz >= s.vert_byte_match_s8_nz;
    // Horizontally-banded / vertically-dithered 4bpp tiles
    let horizontal_shaded_4bpp = s.horiz_nib_match_nz >= 0.30
        && s.vert_nib_match_nz >= 0.14
        && s.vert_byte_match_s4_nz >= 0.05
        && s.mean_unique_nibbles <= 11.5
        && s.entropy <= 6.80
        && s.vert_byte_match_s4_nz >= s.vert_byte_match_s8_nz;
    // Colorful / smooth-gradient 4bpp sprites & BG tiles (strong 2D ±1 nibble coherence
    // in BOTH horizontal & vertical directions + clear 4-byte stride dominance over 8-byte)
    let detailed_gradient_4bpp = s.horiz_nib_near_nz >= 0.40
        && s.vert_nib_near_nz >= 0.38
        && s.vert_byte_match_s4_nz >= 0.05
        && s.mean_unique_nibbles <= 14.3
        && s.entropy <= 6.95
        && s.vert_byte_match_s4_nz >= s.vert_byte_match_s8_nz + 0.015;
    // Detailed shaded 4bpp textures with moderate exact nibble match + strong ±1 2D coherence
    // and clear 4-byte row stride dominance over 8-byte stride
    let detailed_shaded_4bpp = s.horiz_nib_match_nz >= 0.16
        && s.vert_nib_match_nz >= 0.16
        && s.horiz_nib_near_nz >= 0.30
        && s.vert_nib_near_nz >= 0.28
        && s.vert_byte_match_s4_nz >= 0.04
        && s.mean_unique_nibbles <= 13.8
        && s.entropy <= 6.85
        && s.vert_byte_match_s4_nz >= s.vert_byte_match_s8_nz + 0.01;
    if !strong_4bpp
        && !moderate_4bpp
        && !vertical_shaded_4bpp
        && !dithered_4bpp
        && !horizontal_shaded_4bpp
        && !detailed_gradient_4bpp
        && !detailed_shaded_4bpp
    {
        return false;
    }
    // Disambiguate from 8bpp: if 8bpp byte-level correlation clearly dominates, let 8bpp claim it.
    if s.horiz_byte_match_nz > s.horiz_nib_match_nz + 0.08
        && s.vert_byte_match_s8_nz > s.vert_byte_match_s4_nz + 0.08
    {
        return false;
    }
    true
}

fn compact_block_passes_4bpp(blk: &[u8], effective_rom_len: usize) -> bool {
    if blk.len() < MIN_TILES_4BPP_BYTES || !blk.len().is_multiple_of(32) {
        return false;
    }
    if is_constant_or_padding_block(blk)
        || gfx_block_has_code_signature(blk)
        || is_text_like_block(blk)
        || has_rom_pointer_cluster(blk, effective_rom_len)
        || looks_like_pcm8_block(blk)
    {
        return false;
    }
    let zero_or_ff = blk.iter().filter(|&&b| b == 0x00 || b == 0xFF).count();
    if zero_or_ff * 100 >= blk.len() * 82 {
        return false;
    }
    let half = blk.len() / 2;
    let mut odd_counts = [0usize; 256];
    let mut even_counts = [0usize; 256];
    let mut max_odd = 0usize;
    let mut max_even = 0usize;
    for pair in blk.as_chunks::<2>().0 {
        let ce = &mut even_counts[pair[0] as usize];
        *ce += 1;
        if *ce > max_even {
            max_even = *ce;
        }
        let co = &mut odd_counts[pair[1] as usize];
        *co += 1;
        if *co > max_odd {
            max_odd = *co;
        }
    }
    if (max_odd * 100 >= half * 70 && max_even * 100 < half * 45)
        || (max_even * 100 >= half * 70 && max_odd * 100 < half * 45)
    {
        return false;
    }
    // Reject Shift-JIS Japanese/full-width text (lead bytes 0x81..=0x84, trail 0x40..=0xFC)
    // and UTF-16LE ASCII text (odd bytes 0x00, even bytes printable ASCII).
    let sjis_pairs = blk
        .as_chunks::<2>()
        .0
        .iter()
        .filter(|&&p| {
            ((0x81..=0x84).contains(&p[0]) && (0x40..=0xFC).contains(&p[1]))
                || ((0x81..=0x84).contains(&p[1]) && (0x40..=0xFC).contains(&p[0]))
        })
        .count();
    if sjis_pairs * 100 >= half * 45 {
        return false;
    }
    let utf16_hi0 = blk.as_chunks::<2>().0.iter().filter(|&&p| p[1] == 0x00).count();
    let utf16_print = blk
        .as_chunks::<2>()
        .0
        .iter()
        .filter(|&&p| p[1] == 0x00 && ((0x20..=0x7E).contains(&p[0]) || p[0] == 0x00))
        .count();
    if utf16_hi0 * 100 >= half * 70 && utf16_print * 100 >= utf16_hi0 * 80 {
        return false;
    }
    let s = compute_4bpp_block_stats(blk);
    if s.total_tiles < 8
        || s.non_empty_tiles < 4
        || s.distinct_bytes < 6
        || !(1.10..6.80).contains(&s.entropy)
        || s.mean_unique_nibbles > 12.0
    {
        return false;
    }
    if s.distinct_bytes <= 8 {
        let rep4 = blk.windows(5).filter(|w| w[0] == w[4]).count();
        if rep4 * 100 >= (blk.len() - 4) * 85 {
            return false;
        }
    }
    if s.horiz_byte_match_nz > s.horiz_nib_match_nz + 0.08
        && s.vert_byte_match_s8_nz > s.vert_byte_match_s4_nz + 0.08
    {
        return false;
    }
    s.horiz_nib_match_nz >= 0.30
        && s.vert_nib_match_nz >= 0.30
        && s.vert_byte_match_s4_nz >= 0.16
        && s.vert_byte_match_s4_nz >= s.vert_byte_match_s8_nz + 0.05
}

fn validate_4bpp_bank_slice(slice: &[u8], effective_rom_len: usize) -> Result<usize, String> {
    if slice.len() < MIN_TILES_4BPP_BYTES || !slice.len().is_multiple_of(32) {
        return Err(format!(
            "4bpp tileset bank size {} invalid (< {} or not 32B-aligned)",
            slice.len(),
            MIN_TILES_4BPP_BYTES
        ));
    }
    if gfx_region_has_code_signature(slice) {
        return Err("4bpp tileset bank contains ARM/Thumb code signatures".to_string());
    }
    let overall_h = shannon_entropy(slice);
    if !(0.85..6.96).contains(&overall_h) {
        return Err(format!("4bpp tileset bank entropy {overall_h:.2} out of range"));
    }
    // Compact 256..511 B (8..15 tile) sprite sheet / icon bank
    if slice.len() < TILES_4BPP_BLOCK_BYTES {
        if compact_block_passes_4bpp(slice, effective_rom_len) {
            return Ok(slice.len() / 32);
        }
        return Err("compact 4bpp sprite bank failed strict threshold".to_string());
    }

    let mut total_blocks = 0usize;
    let mut valid_blocks = 0usize;
    let mut pos = 0usize;
    while pos + TILES_4BPP_BLOCK_BYTES <= slice.len() {
        total_blocks += 1;
        if block_passes_4bpp(&slice[pos..pos + TILES_4BPP_BLOCK_BYTES], effective_rom_len) {
            valid_blocks += 1;
        }
        pos += TILES_4BPP_BLOCK_BYTES;
    }
    // Single-block (512B) banks require strong 2D correlation; multi-block banks use normal consistency.
    if total_blocks == 1 {
        let s = compute_4bpp_block_stats(&slice[..TILES_4BPP_BLOCK_BYTES]);
        let single_strong = (s.horiz_nib_match_nz >= 0.28
            && s.vert_nib_match_nz >= 0.28
            && s.vert_byte_match_s4_nz >= 0.14
            && s.mean_unique_nibbles <= 12.8)
            || (s.vert_nib_match_nz >= 0.32
                && s.vert_byte_match_s4_nz >= 0.16
                && s.mean_unique_nibbles <= 11.5
                && s.vert_byte_match_s4_nz >= s.vert_byte_match_s8_nz + 0.05);
        if valid_blocks == 1 && single_strong {
            return Ok(slice.len() / 32);
        }
        return Err("512B 4bpp tileset bank failed strong single-block threshold".to_string());
    }
    let min_pct = if total_blocks < 4 {
        100
    } else if total_blocks < 6 {
        80
    } else {
        75
    };
    if total_blocks < 2 || valid_blocks * 100 < total_blocks * min_pct {
        return Err("4bpp tileset bank failed contiguous block consistency".to_string());
    }
    Ok(slice.len() / 32)
}

/// Scan an unclaimed byte range `[range_start, range_end)` of `rom` for
/// contiguous uncompressed 4bpp tileset banks (`gfx.gba-tiles-4bpp`).
#[must_use]
pub fn scan_contiguous_tiles_4bpp_in_range(
    rom: &[u8],
    range_start: usize,
    range_end: usize,
) -> Vec<ContiguousTiles4bppBank> {
    let effective_len = rom.len().min(MAX_ROM_SIZE);
    let end = range_end.min(effective_len);
    let start = range_start.max(HEADER_SIZE);
    // Start at 2-byte alignment so tilesets following 2B/4B/6B/8B/12B/16B headers
    // or palettes are scanned in-phase.
    let mut pos = (start.saturating_add(1)) & !1;
    if pos >= end || end - pos < MIN_TILES_4BPP_BYTES {
        return Vec::new();
    }

    let mut out: Vec<ContiguousTiles4bppBank> = Vec::new();
    while pos + MIN_TILES_4BPP_BYTES <= end {
        if rom[pos..pos + 4].iter().all(|&b| b == 0xFF) {
            pos += 4;
            continue;
        }
        // Probe current phase first; if it fails cheap-prefiltered, probe 4-byte phases
        // then 2-byte odd-halfword phases within `[pos..pos+32)` so unaligned tileset banks lock onto phase.
        let mut seed_pos: Option<usize> = None;
        let mut is_compact_seed = false;
        if pos + TILES_4BPP_BLOCK_BYTES <= end {
            if block_passes_4bpp(&rom[pos..pos + TILES_4BPP_BLOCK_BYTES], effective_len) {
                seed_pos = Some(pos);
            } else {
                let probe = &rom[pos..pos + TILES_4BPP_BLOCK_BYTES];
                if !is_constant_or_padding_block(probe)
                    && !gfx_block_has_code_signature(probe)
                    && !is_text_like_block(probe)
                    && !has_rom_pointer_cluster(probe, effective_len)
                    && !looks_like_pcm8_block(probe)
                {
                    for ph in (4..32).step_by(4).chain((2..32).step_by(4)) {
                        let cand = pos + ph;
                        if cand + TILES_4BPP_BLOCK_BYTES <= end
                            && block_passes_4bpp(
                                &rom[cand..cand + TILES_4BPP_BLOCK_BYTES],
                                effective_len,
                            )
                        {
                            seed_pos = Some(cand);
                            break;
                        }
                    }
                }
            }
        }
        if seed_pos.is_none()
            && pos + MIN_TILES_4BPP_BYTES <= end
            && compact_block_passes_4bpp(&rom[pos..pos + MIN_TILES_4BPP_BYTES], effective_len)
        {
            seed_pos = Some(pos);
            is_compact_seed = true;
        }
        let Some(sp) = seed_pos else {
            pos += TILES_4BPP_SCAN_STEP;
            continue;
        };

        if is_compact_seed {
            let mut run_end = sp + MIN_TILES_4BPP_BYTES;
            while run_end + 64 <= end
                && run_end - sp < TILES_4BPP_BLOCK_BYTES
                && compact_block_passes_4bpp(&rom[run_end - 192..run_end + 64], effective_len)
            {
                run_end += 64;
            }
            let (trim_start, trim_end) = trim_gfx_padding(&rom[sp..run_end], sp, 32);
            let run_len = trim_end.saturating_sub(trim_start);
            if run_len >= MIN_TILES_4BPP_BYTES {
                if let Ok(tile_count) =
                    validate_4bpp_bank_slice(&rom[trim_start..trim_end], effective_len)
                {
                    if let Some(prev) = out.last_mut() {
                        if prev.offset + prev.size == trim_start {
                            prev.size += run_len;
                            prev.tile_count += tile_count;
                            pos = (run_end.saturating_add(1)) & !1;
                            continue;
                        }
                    }
                    out.push(ContiguousTiles4bppBank {
                        offset: trim_start,
                        size: run_len,
                        tile_count,
                    });
                    pos = (run_end.saturating_add(1)) & !1;
                    continue;
                }
            }
            pos = run_end.max(sp + TILES_4BPP_SCAN_STEP);
            continue;
        }

        // Snap `run_start` past any leading 0xFF/0x00 padding inside the seed block
        // while preserving 32-byte tile alignment relative to `sp`.
        let (snapped_start, _) = trim_gfx_padding(&rom[sp..sp + TILES_4BPP_BLOCK_BYTES], sp, 32);
        let run_start = if snapped_start > sp
            && snapped_start + TILES_4BPP_BLOCK_BYTES <= end
            && block_passes_4bpp(
                &rom[snapped_start..snapped_start + TILES_4BPP_BLOCK_BYTES],
                effective_len,
            ) {
            snapped_start
        } else {
            sp
        };
        let mut run_end = run_start + TILES_4BPP_BLOCK_BYTES;
        let mut cursor = run_end;
        while cursor + TILES_4BPP_BLOCK_BYTES <= end {
            let blk = &rom[cursor..cursor + TILES_4BPP_BLOCK_BYTES];
            if block_passes_4bpp(blk, effective_len) {
                run_end = cursor + TILES_4BPP_BLOCK_BYTES;
                cursor = run_end;
            } else if !gfx_block_has_code_signature(blk)
                && !is_text_like_block(blk)
                && cursor + 2 * TILES_4BPP_BLOCK_BYTES <= end
                && block_passes_4bpp(
                    &rom[cursor + TILES_4BPP_BLOCK_BYTES..cursor + 2 * TILES_4BPP_BLOCK_BYTES],
                    effective_len,
                )
            {
                run_end = cursor + 2 * TILES_4BPP_BLOCK_BYTES;
                cursor = run_end;
            } else {
                break;
            }
        }
        // Tail-extend in 128B (4-tile) then 64B (2-tile) steps when the remaining tail matches 4bpp
        while run_end + 128 <= end && run_end >= run_start + TILES_4BPP_BLOCK_BYTES {
            let tail = &rom[run_end..run_end + 128];
            let overlap_blk = &rom[run_end + 128 - TILES_4BPP_BLOCK_BYTES..run_end + 128];
            if !is_constant_or_padding_block(tail)
                && !gfx_block_has_code_signature(tail)
                && !is_text_like_block(tail)
                && !has_rom_pointer_cluster(tail, effective_len)
                && block_passes_4bpp(overlap_blk, effective_len)
            {
                run_end += 128;
            } else {
                break;
            }
        }
        while run_end + 64 <= end && run_end >= run_start + TILES_4BPP_BLOCK_BYTES {
            let tail = &rom[run_end..run_end + 64];
            let overlap_blk = &rom[run_end + 64 - TILES_4BPP_BLOCK_BYTES..run_end + 64];
            if !is_constant_or_padding_block(tail)
                && !gfx_block_has_code_signature(tail)
                && !is_text_like_block(tail)
                && !has_rom_pointer_cluster(tail, effective_len)
                && block_passes_4bpp(overlap_blk, effective_len)
            {
                run_end += 64;
            } else {
                break;
            }
        }

        let (trim_start, trim_end) = trim_gfx_padding(&rom[run_start..run_end], run_start, 32);
        let run_len = trim_end.saturating_sub(trim_start);
        if run_len >= MIN_TILES_4BPP_BYTES {
            if let Ok(tile_count) =
                validate_4bpp_bank_slice(&rom[trim_start..trim_end], effective_len)
            {
                out.push(ContiguousTiles4bppBank {
                    offset: trim_start,
                    size: run_len,
                    tile_count,
                });
                pos = (run_end.saturating_add(1)) & !1;
                continue;
            }
        }
        pos = run_end.max(run_start + TILES_4BPP_SCAN_STEP);
    }

    out
}

/// Scan an entire ROM (past `0xC0`) for contiguous 4bpp tileset banks.
#[must_use]
pub fn scan_contiguous_tiles_4bpp(rom: &[u8]) -> Vec<ContiguousTiles4bppBank> {
    scan_contiguous_tiles_4bpp_in_range(rom, HEADER_SIZE, rom.len().min(MAX_ROM_SIZE))
}

// ---------------------------------------------------------------------------
// Scanner 2: `gfx.gba-tilemap` (Contiguous BG Screenblock Tilemap Banks)
// ---------------------------------------------------------------------------

fn block_passes_tilemap(blk: &[u8], effective_rom_len: usize) -> bool {
    if blk.len() < TILEMAP_BLOCK_BYTES || !blk.len().is_multiple_of(2) {
        return false;
    }
    if is_constant_or_padding_block(blk)
        || gfx_block_has_code_signature(blk)
        || is_text_like_block(blk)
        || has_rom_pointer_cluster(blk, effective_rom_len)
        || looks_like_pcm8_block(blk)
    {
        return false;
    }
    // Reject 2-byte / 4-byte repeating debug/padding fills (e.g. 0xDEADBEEF, 0xAA55AA55)
    if blk.len() >= 32 {
        let rep4 = blk.windows(5).filter(|w| w[0] == w[4]).count();
        if rep4 * 100 >= (blk.len() - 4) * 85 {
            return false;
        }
    }

    // Reject space-padded printable ASCII banners/strings (e.g. "   DEMO ENGINE   ")
    // Require spaces in BOTH even and odd byte positions so Palette-2 (0x20xx) tilemaps are never rejected.
    let ascii_print = blk.iter().filter(|&&b| (0x20..=0x7E).contains(&b)).count();
    let even_space = blk.iter().step_by(2).filter(|&&b| b == b' ').count();
    let odd_space = blk.iter().skip(1).step_by(2).filter(|&&b| b == b' ').count();
    let half_b = blk.len() / 2;
    if ascii_print * 100 >= blk.len() * 80
        && even_space * 100 >= half_b * 30
        && odd_space * 100 >= half_b * 30
    {
        return false;
    }
    let entries = blk.as_chunks::<2>().0;
    let count = entries.len();
    if count < 256 {
        return false;
    }

    let mut pal_counts = [0usize; 16];
    let mut flip_count = 0usize;
    let mut zero_count = 0usize;
    let mut ffff_count = 0usize;
    let mut non_trivial_entries = 0usize;
    let mut non_trivial_pairs = 0usize;
    let mut coherent_pairs = 0usize;
    let mut step1_or_same = 0usize;
    let mut identity_count = 0usize;
    let mut distinct: HashSet<u16> = HashSet::new();

    let mut prev_w: Option<u16> = None;
    for (i, &pair) in entries.iter().enumerate() {
        let w = u16::from_le_bytes(pair);
        let is_trivial = w == 0x0000 || w == 0xFFFF;
        if w == 0x0000 {
            zero_count += 1;
        } else if w == 0xFFFF {
            ffff_count += 1;
        } else {
            non_trivial_entries += 1;
            if distinct.len() < 128 {
                distinct.insert(w);
            }
        }
        if w == i as u16 {
            identity_count += 1;
        }
        if (w & 0x0C00) != 0 {
            flip_count += 1;
        }
        pal_counts[(w >> 12) as usize] += 1;

        let tile_idx = w & 0x03FF;
        if let Some(pw) = prev_w {
            let prev_trivial = pw == 0x0000 || pw == 0xFFFF;
            if !(is_trivial && prev_trivial) {
                non_trivial_pairs += 1;
                let diff = tile_idx.abs_diff(pw & 0x03FF);
                if diff <= 2 {
                    coherent_pairs += 1;
                }
                if diff <= 1 {
                    step1_or_same += 1;
                }
            }
        }
        prev_w = Some(w);
    }

    // Reject 8-bit small-index grids (e.g. 0x00..0x0F in BOTH even and odd bytes)
    // masquerading as 16-bit GBA BG screenblock tilemaps.
    let small_both = entries
        .iter()
        .filter(|&&p| p[0] <= 0x0F && p[1] <= 0x0F)
        .count();
    if small_both * 100 >= count * 85 {
        return false;
    }
    // Reject trivial / constant / 0x00-0xFF bitmasks / pure-identity ramp blocks
    if distinct.len() < 6
        || zero_count * 100 >= count * 85
        || ffff_count * 100 >= count * 5
        || non_trivial_entries * 100 < count * 15
        || identity_count * 100 >= count * 92
    {
        return false;
    }
    // Flip bits (bits 10..11) are sparse in real GBA BG tilemaps (random = 75%)
    if flip_count * 100 > count * 50 {
        return false;
    }
    // Strong palette-bank concentration: top 3 banks >= 75% (random = 18.75%)
    pal_counts.sort_unstable();
    let top3 = pal_counts[15] + pal_counts[14] + pal_counts[13];
    if top3 * 100 < count * 75 {
        return false;
    }
    // Coherent 2D tile-index progression on non-trivial pairs (excluding 0x0000/0xFFFF runs),
    // 2x2 metatile even-pair coherence ([TL, TR, BL, BR]), or screenblock row-stride coherence.
    let horiz_ok = non_trivial_pairs >= 48
        && coherent_pairs * 100 >= non_trivial_pairs * 38
        && step1_or_same * 100 >= non_trivial_pairs * 28;
    let metatile_ok = if !horiz_ok && non_trivial_entries * 100 >= count * 30 {
        let mut mt_tot = 0usize;
        let mut mt_coh = 0usize;
        for pair2 in entries.as_chunks::<2>().0 {
            let a = u16::from_le_bytes(pair2[0]);
            let b = u16::from_le_bytes(pair2[1]);
            let ta = a == 0x0000 || a == 0xFFFF;
            let tb = b == 0x0000 || b == 0xFFFF;
            if !(ta && tb) {
                mt_tot += 1;
                if (a & 0x03FF).abs_diff(b & 0x03FF) <= 2 && (a >> 12) == (b >> 12) {
                    mt_coh += 1;
                }
            }
        }
        mt_tot >= 32 && mt_coh * 100 >= mt_tot * 58
    } else {
        false
    };
    let vert_ok = if !horiz_ok
        && !metatile_ok
        && non_trivial_pairs >= 48
        && coherent_pairs * 100 >= non_trivial_pairs * 26
        && count >= 128
    {
        let mut found_v = false;
        for &row_stride in &[32usize, 16] {
            if count >= row_stride * 2 {
                let mut v_tot = 0usize;
                let mut v_coh = 0usize;
                for i in 0..(count - row_stride) {
                    let a = u16::from_le_bytes(entries[i]);
                    let b = u16::from_le_bytes(entries[i + row_stride]);
                    let ta = a == 0x0000 || a == 0xFFFF;
                    let tb = b == 0x0000 || b == 0xFFFF;
                    if !(ta && tb) {
                        v_tot += 1;
                        if (a & 0x03FF).abs_diff(b & 0x03FF) <= 32 && (a >> 12) == (b >> 12) {
                            v_coh += 1;
                        }
                    }
                }
                if v_tot >= 32 && v_coh * 100 >= v_tot * 55 {
                    found_v = true;
                    break;
                }
            }
        }
        found_v
    } else {
        false
    };
    if !horiz_ok && !metatile_ok && !vert_ok {
        return false;
    }

    // Reject 16-bit signed audio/lookup tables where values oscillate around 0
    // (0xFxxx and 0x0xxx both heavy with flip bits in 0xFC00..0xFFFF)
    let neg_wrap = entries
        .iter()
        .filter(|&&p| {
            let w = u16::from_le_bytes(p);
            w >= 0xF800
        })
        .count();
    if neg_wrap * 100 >= count * 20 {
        return false;
    }

    true
}

fn validate_tilemap_bank_slice(slice: &[u8], effective_rom_len: usize) -> Result<usize, String> {
    if slice.len() < MIN_TILEMAP_BYTES || !slice.len().is_multiple_of(2) {
        return Err(format!(
            "tilemap bank size {} invalid (< {} or odd)",
            slice.len(),
            MIN_TILEMAP_BYTES
        ));
    }
    if gfx_region_has_code_signature(slice) {
        return Err("tilemap bank contains ARM/Thumb code signatures".to_string());
    }

    let mut total_blocks = 0usize;
    let mut valid_blocks = 0usize;
    let mut pos = 0usize;
    while pos + TILEMAP_BLOCK_BYTES <= slice.len() {
        total_blocks += 1;
        if block_passes_tilemap(&slice[pos..pos + TILEMAP_BLOCK_BYTES], effective_rom_len) {
            valid_blocks += 1;
        }
        pos += TILEMAP_BLOCK_BYTES;
    }
    let min_pct = if total_blocks < 3 { 100 } else { 80 };
    if total_blocks < 1 || valid_blocks * 100 < total_blocks * min_pct {
        return Err("tilemap bank failed contiguous block consistency".to_string());
    }
    Ok(slice.len() / 2)
}

/// Scan an unclaimed byte range `[range_start, range_end)` of `rom` for
/// contiguous GBA BG screenblock tilemap banks (`gfx.gba-tilemap`).
#[must_use]
pub fn scan_contiguous_tilemaps_in_range(
    rom: &[u8],
    range_start: usize,
    range_end: usize,
) -> Vec<ContiguousTilemapBank> {
    let effective_len = rom.len().min(MAX_ROM_SIZE);
    let end = range_end.min(effective_len);
    let start = range_start.max(HEADER_SIZE);
    let mut pos = (start.saturating_add(1)) & !1;
    if pos >= end || end - pos < TILEMAP_BLOCK_BYTES {
        return Vec::new();
    }

    let mut out = Vec::new();
    while pos + TILEMAP_BLOCK_BYTES <= end {
        if rom[pos..pos + 4].iter().all(|&b| b == 0xFF) {
            pos += 4;
            continue;
        }
        let seed_pos = if block_passes_tilemap(&rom[pos..pos + TILEMAP_BLOCK_BYTES], effective_len)
        {
            Some(pos)
        } else if pos + 2 + TILEMAP_BLOCK_BYTES <= end
            && block_passes_tilemap(&rom[pos + 2..pos + 2 + TILEMAP_BLOCK_BYTES], effective_len)
        {
            Some(pos + 2)
        } else {
            None
        };
        let Some(sp) = seed_pos else {
            pos += TILEMAP_SCAN_STEP;
            continue;
        };

        let (snapped_start, _) = trim_gfx_padding(&rom[sp..sp + TILEMAP_BLOCK_BYTES], sp, 2);
        let run_start = if snapped_start > sp
            && snapped_start + TILEMAP_BLOCK_BYTES <= end
            && block_passes_tilemap(
                &rom[snapped_start..snapped_start + TILEMAP_BLOCK_BYTES],
                effective_len,
            ) {
            snapped_start
        } else {
            sp
        };
        let mut run_end = run_start + TILEMAP_BLOCK_BYTES;
        let mut cursor = run_end;
        while cursor + TILEMAP_BLOCK_BYTES <= end {
            let blk = &rom[cursor..cursor + TILEMAP_BLOCK_BYTES];
            if block_passes_tilemap(blk, effective_len) {
                run_end = cursor + TILEMAP_BLOCK_BYTES;
                cursor = run_end;
            } else if !gfx_block_has_code_signature(blk)
                && !is_text_like_block(blk)
                && cursor + 2 * TILEMAP_BLOCK_BYTES <= end
                && block_passes_tilemap(
                    &rom[cursor + TILEMAP_BLOCK_BYTES..cursor + 2 * TILEMAP_BLOCK_BYTES],
                    effective_len,
                )
            {
                run_end = cursor + 2 * TILEMAP_BLOCK_BYTES;
                cursor = run_end;
            } else {
                break;
            }
        }
        // Tail-extend in 128B steps when the remaining tail stays valid tilemap data
        while run_end + 128 <= end && run_end >= run_start + TILEMAP_BLOCK_BYTES {
            let tail = &rom[run_end..run_end + 128];
            let overlap_blk = &rom[run_end + 128 - TILEMAP_BLOCK_BYTES..run_end + 128];
            if !is_constant_or_padding_block(tail)
                && !gfx_block_has_code_signature(tail)
                && !is_text_like_block(tail)
                && !has_rom_pointer_cluster(tail, effective_len)
                && block_passes_tilemap(overlap_blk, effective_len)
            {
                run_end += 128;
            } else {
                break;
            }
        }

        let (trim_start, trim_end) = trim_gfx_padding(&rom[run_start..run_end], run_start, 2);
        let run_len = trim_end.saturating_sub(trim_start);
        if run_len >= MIN_TILEMAP_BYTES {
            if let Ok(entry_count) =
                validate_tilemap_bank_slice(&rom[trim_start..trim_end], effective_len)
            {
                out.push(ContiguousTilemapBank {
                    offset: trim_start,
                    size: run_len,
                    entry_count,
                });
                pos = (run_end.saturating_add(1)) & !1;
                continue;
            }
        }
        pos = run_end.max(run_start + TILEMAP_SCAN_STEP);
    }

    out
}

/// Scan an entire ROM (past `0xC0`) for contiguous BG screenblock tilemap banks.
#[must_use]
pub fn scan_contiguous_tilemaps(rom: &[u8]) -> Vec<ContiguousTilemapBank> {
    scan_contiguous_tilemaps_in_range(rom, HEADER_SIZE, rom.len().min(MAX_ROM_SIZE))
}

// ---------------------------------------------------------------------------
// Scanner 3: `gfx.gba-tiles-8bpp` (Contiguous 8bpp Tileset / Mode-4 Bitmap Banks)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
struct Tiles8bppBlockStats {
    distinct_bytes: usize,
    non_zero_bytes: usize,
    total_bytes: usize,
    horiz_byte_match_nz: f64,
    horiz_byte_near_nz: f64,
    vert_byte_match_s8_nz: f64,
    vert_byte_near_s8_nz: f64,
    vert_byte_match_linear_nz: f64,
    vert_byte_near_linear_nz: f64,
    vert_byte_match_s4_nz: f64,
    vert_byte_near_s4_nz: f64,
    horiz_nib_match_nz: f64,
    entropy: f64,
}

fn compute_8bpp_block_stats(blk: &[u8]) -> Tiles8bppBlockStats {
    let len64 = blk.len() & !63;
    let sample = &blk[..len64];
    let mut seen = [false; 256];
    let mut distinct_bytes = 0usize;
    let mut non_zero_bytes = 0usize;
    let mut hn_nz_match = 0usize;

    for &b in sample {
        if !seen[b as usize] {
            seen[b as usize] = true;
            distinct_bytes += 1;
        }
        if b != 0 {
            non_zero_bytes += 1;
            if (b & 0x0F) == (b >> 4) {
                hn_nz_match += 1;
            }
        }
    }

    let mut hb8_nz_total = 0usize;
    let mut hb8_nz_match = 0usize;
    let mut hb8_nz_near = 0usize;
    let mut vb8_nz_total = 0usize;
    let mut vb8_nz_match = 0usize;
    let mut vb8_nz_near = 0usize;
    for tile in sample.as_chunks::<64>().0 {
        for r in 0..8 {
            let row = &tile[r * 8..r * 8 + 8];
            for c in 0..7 {
                let a = row[c];
                let b = row[c + 1];
                if a != 0 || b != 0 {
                    hb8_nz_total += 1;
                    if a == b {
                        hb8_nz_match += 1;
                        hb8_nz_near += 1;
                    } else if a.abs_diff(b) <= 2 {
                        hb8_nz_near += 1;
                    }
                }
            }
            if r < 7 {
                let next_row = &tile[(r + 1) * 8..(r + 1) * 8 + 8];
                for c in 0..8 {
                    let a = row[c];
                    let b = next_row[c];
                    if a != 0 || b != 0 {
                        vb8_nz_total += 1;
                        if a == b {
                            vb8_nz_match += 1;
                            vb8_nz_near += 1;
                        } else if a.abs_diff(b) <= 2 {
                            vb8_nz_near += 1;
                        }
                    }
                }
            }
        }
    }

    // Linear 8bpp bitmap vertical strides (Mode-4 240B/row, plus common sprite/texture widths)
    let mut best_linear_v = 0.0f64;
    let mut best_linear_v_near = 0.0f64;
    for &stride in &[256usize, 240, 160, 128, 120, 96, 80, 64, 48, 32, 24, 16] {
        if sample.len() >= stride * 2 {
            let mut tot = 0usize;
            let mut mat = 0usize;
            let mut near = 0usize;
            for i in 0..(sample.len() - stride) {
                let a = sample[i];
                let b = sample[i + stride];
                if a != 0 || b != 0 {
                    tot += 1;
                    if a == b {
                        mat += 1;
                        near += 1;
                    } else if a.abs_diff(b) <= 2 {
                        near += 1;
                    }
                }
            }
            if tot > 0 {
                let r = mat as f64 / tot as f64;
                if r > best_linear_v {
                    best_linear_v = r;
                }
                let rn = near as f64 / tot as f64;
                if rn > best_linear_v_near {
                    best_linear_v_near = rn;
                }
            }
        }
    }

    // 4bpp stride-4 comparison to disambiguate 8bpp from 4bpp
    let mut vb4_nz_total = 0usize;
    let mut vb4_nz_match = 0usize;
    let mut vb4_nz_near = 0usize;
    for tile in sample.as_chunks::<32>().0 {
        for r in 0..7 {
            let row0 = &tile[r * 4..r * 4 + 4];
            let row1 = &tile[(r + 1) * 4..(r + 1) * 4 + 4];
            for c in 0..4 {
                let a = row0[c];
                let b = row1[c];
                if a != 0 || b != 0 {
                    vb4_nz_total += 1;
                    if a == b {
                        vb4_nz_match += 1;
                        vb4_nz_near += 1;
                    } else if a.abs_diff(b) <= 2 {
                        vb4_nz_near += 1;
                    }
                }
            }
        }
    }

    Tiles8bppBlockStats {
        distinct_bytes,
        non_zero_bytes,
        total_bytes: len64,
        horiz_byte_match_nz: if hb8_nz_total > 0 {
            hb8_nz_match as f64 / hb8_nz_total as f64
        } else {
            0.0
        },
        horiz_byte_near_nz: if hb8_nz_total > 0 {
            hb8_nz_near as f64 / hb8_nz_total as f64
        } else {
            0.0
        },
        vert_byte_match_s8_nz: if vb8_nz_total > 0 {
            vb8_nz_match as f64 / vb8_nz_total as f64
        } else {
            0.0
        },
        vert_byte_near_s8_nz: if vb8_nz_total > 0 {
            vb8_nz_near as f64 / vb8_nz_total as f64
        } else {
            0.0
        },
        vert_byte_match_linear_nz: best_linear_v,
        vert_byte_near_linear_nz: best_linear_v_near,
        vert_byte_match_s4_nz: if vb4_nz_total > 0 {
            vb4_nz_match as f64 / vb4_nz_total as f64
        } else {
            0.0
        },
        vert_byte_near_s4_nz: if vb4_nz_total > 0 {
            vb4_nz_near as f64 / vb4_nz_total as f64
        } else {
            0.0
        },
        horiz_nib_match_nz: if non_zero_bytes > 0 {
            hn_nz_match as f64 / non_zero_bytes as f64
        } else {
            0.0
        },
        entropy: shannon_entropy(sample),
    }
}

fn classify_8bpp_block(blk: &[u8], effective_rom_len: usize) -> Option<Tiles8bppLayout> {
    if blk.len() < TILES_8BPP_BLOCK_BYTES || !blk.len().is_multiple_of(64) {
        return None;
    }
    if is_constant_or_padding_block(blk)
        || gfx_block_has_code_signature(blk)
        || is_text_like_block(blk)
        || has_rom_pointer_cluster(blk, effective_rom_len)
        || looks_like_pcm8_block(blk)
    {
        return None;
    }
    // Reject trivial 4-byte / 8-byte repeating table fills (e.g. repeated 8B struct records),
    // erased-flash 0xFF-heavy noisy padding pages, and single non-zero fill-byte boundaries.
    let mut nz_counts = [0usize; 256];
    let mut max_nz = 0usize;
    for &b in blk {
        if b != 0 {
            let c = &mut nz_counts[b as usize];
            *c += 1;
            if *c > max_nz {
                max_nz = *c;
            }
        }
    }
    if max_nz * 100 >= blk.len() * 68 {
        return None;
    }
    // Reject blocks straddling a constant non-zero fill boundary (e.g., 0x5A/0xFF fill in one half)
    // or where one 256B half has zero horizontal pixel coherence (synthetic arithmetic ramps).
    if blk.len() >= 512 {
        for half in [&blk[..256], &blk[blk.len() - 256..]] {
            let mut hc = [0usize; 256];
            let mut hmax = 0usize;
            let mut h_eq = 0usize;
            for (i, &b) in half.iter().enumerate() {
                if b != 0 {
                    let c = &mut hc[b as usize];
                    *c += 1;
                    if *c > hmax {
                        hmax = *c;
                    }
                }
                if i > 0 && b == half[i - 1] && b != 0 {
                    h_eq += 1;
                }
            }
            if hmax * 100 >= 256 * 85 || h_eq * 100 < 255 * 3 {
                return None;
            }
        }
    }
    if blk.len() >= 32 {
        let rep4 = blk.windows(5).filter(|w| w[0] == w[4]).count();
        let rep8 = blk.windows(9).filter(|w| w[0] == w[8]).count();
        if rep4 * 100 >= (blk.len() - 4) * 85 || rep8 * 100 >= (blk.len() - 8) * 75 {
            return None;
        }
    }

    let s = compute_8bpp_block_stats(blk);
    if s.total_bytes == 0 || s.distinct_bytes < 10 || s.non_zero_bytes * 10 < s.total_bytes {
        return None;
    }
    if !(0.90..=6.98).contains(&s.entropy) {
        return None;
    }

    // Case A: GBA Mode-4 (240B/row) or linear 8bpp bitmap (16..240B/row)
    let is_mode4 = (s.horiz_byte_match_nz >= 0.24
        && s.vert_byte_match_linear_nz >= 0.24
        && s.vert_byte_match_linear_nz > s.vert_byte_match_s8_nz + 0.06
        && s.horiz_byte_match_nz > s.horiz_nib_match_nz + 0.05)
        || (s.horiz_byte_match_nz >= 0.16
            && s.vert_byte_match_linear_nz >= 0.13
            && s.vert_byte_match_linear_nz > s.vert_byte_match_s8_nz + 0.04
            && s.horiz_byte_match_nz > s.horiz_nib_match_nz + 0.06
            && s.distinct_bytes >= 12)
        || (s.horiz_byte_match_nz >= 0.06
            && s.horiz_byte_near_nz >= 0.30
            && s.vert_byte_near_linear_nz >= 0.28
            && s.vert_byte_near_linear_nz > s.vert_byte_near_s8_nz + 0.05
            && s.horiz_byte_near_nz > s.horiz_nib_match_nz + 0.12
            && s.distinct_bytes >= 16);

    if is_mode4 {
        return Some(Tiles8bppLayout::Mode4Bitmap);
    }

    // Case B: 8bpp 8x8 tiled graphics (strong, high-run, moderate/dithered, or smooth-ramp 8bpp)
    let is_tiled_8bpp = (s.horiz_byte_match_nz >= 0.20
        && s.vert_byte_match_s8_nz >= 0.20
        && (s.vert_byte_match_s8_nz > s.vert_byte_match_s4_nz + 0.03
            || s.horiz_byte_match_nz > s.horiz_nib_match_nz + 0.05))
        || (s.horiz_byte_match_nz >= 0.28
            && s.vert_byte_match_s8_nz >= 0.14
            && s.horiz_byte_match_nz >= s.horiz_nib_match_nz + 0.12)
        || (s.horiz_byte_match_nz >= 0.14
            && s.vert_byte_match_s8_nz >= 0.14
            && s.vert_byte_match_s8_nz > s.vert_byte_match_s4_nz + 0.03
            && s.horiz_byte_match_nz > s.horiz_nib_match_nz + 0.06
            && s.distinct_bytes >= 12)
        || (s.horiz_byte_match_nz >= 0.06
            && s.horiz_byte_near_nz >= 0.32
            && s.vert_byte_near_s8_nz >= 0.32
            && s.vert_byte_near_s8_nz > s.vert_byte_near_s4_nz + 0.03
            && s.horiz_byte_near_nz > s.horiz_nib_match_nz + 0.12
            && s.distinct_bytes >= 16);

    if is_tiled_8bpp {
        return Some(Tiles8bppLayout::Tiled8x8);
    }

    None
}

fn compact_classify_8bpp_block(blk: &[u8], effective_rom_len: usize) -> Option<Tiles8bppLayout> {
    if blk.len() < MIN_TILES_8BPP_BYTES || !blk.len().is_multiple_of(64) {
        return None;
    }
    if is_constant_or_padding_block(blk)
        || gfx_block_has_code_signature(blk)
        || is_text_like_block(blk)
        || has_rom_pointer_cluster(blk, effective_rom_len)
        || looks_like_pcm8_block(blk)
    {
        return None;
    }
    let rep4 = blk.windows(5).filter(|w| w[0] == w[4]).count();
    let rep8 = blk.windows(9).filter(|w| w[0] == w[8]).count();
    if rep4 * 100 >= (blk.len() - 4) * 85 || rep8 * 100 >= (blk.len() - 8) * 75 {
        return None;
    }
    let s = compute_8bpp_block_stats(blk);
    if s.total_bytes == 0
        || s.distinct_bytes < 10
        || s.non_zero_bytes * 10 < s.total_bytes
        || !(1.20..=6.80).contains(&s.entropy)
    {
        return None;
    }
    if s.horiz_byte_match_nz >= 0.28
        && s.vert_byte_match_linear_nz >= 0.30
        && s.vert_byte_match_linear_nz > s.vert_byte_match_s8_nz + 0.06
        && s.horiz_byte_match_nz > s.horiz_nib_match_nz + 0.08
    {
        return Some(Tiles8bppLayout::Mode4Bitmap);
    }
    if s.horiz_byte_match_nz >= 0.28
        && s.vert_byte_match_s8_nz >= 0.28
        && s.vert_byte_match_s8_nz > s.vert_byte_match_s4_nz + 0.05
        && s.horiz_byte_match_nz > s.horiz_nib_match_nz + 0.08
    {
        return Some(Tiles8bppLayout::Tiled8x8);
    }
    None
}

fn validate_8bpp_bank_slice(
    slice: &[u8],
    effective_rom_len: usize,
) -> Result<(usize, Tiles8bppLayout), String> {
    if slice.len() < MIN_TILES_8BPP_BYTES || !slice.len().is_multiple_of(64) {
        return Err(format!(
            "8bpp tileset bank size {} invalid (< {} or not 64B-aligned)",
            slice.len(),
            MIN_TILES_8BPP_BYTES
        ));
    }
    if gfx_region_has_code_signature(slice) {
        return Err("8bpp tileset bank contains ARM/Thumb code signatures".to_string());
    }
    let overall_h = shannon_entropy(slice);
    if !(0.90..=6.98).contains(&overall_h) {
        return Err(format!("8bpp tileset bank entropy {overall_h:.2} out of range"));
    }
    if slice.len() < TILES_8BPP_BLOCK_BYTES {
        if let Some(layout) = compact_classify_8bpp_block(slice, effective_rom_len) {
            return Ok((slice.len() / 64, layout));
        }
        return Err("compact 8bpp sprite bank failed strict threshold".to_string());
    }

    let mut total_blocks = 0usize;
    let mut tiled_blocks = 0usize;
    let mut mode4_blocks = 0usize;
    let mut pos = 0usize;
    while pos + TILES_8BPP_BLOCK_BYTES <= slice.len() {
        total_blocks += 1;
        match classify_8bpp_block(&slice[pos..pos + TILES_8BPP_BLOCK_BYTES], effective_rom_len) {
            Some(Tiles8bppLayout::Tiled8x8) => tiled_blocks += 1,
            Some(Tiles8bppLayout::Mode4Bitmap) => mode4_blocks += 1,
            None => {}
        }
        pos += TILES_8BPP_BLOCK_BYTES;
    }
    let valid_blocks = tiled_blocks + mode4_blocks;
    if total_blocks == 1 {
        let s = compute_8bpp_block_stats(&slice[..TILES_8BPP_BLOCK_BYTES]);
        if valid_blocks == 1
            && ((s.horiz_byte_match_nz >= 0.24 && s.vert_byte_match_s8_nz >= 0.24)
                || (s.horiz_byte_match_nz >= 0.24
                    && s.vert_byte_match_linear_nz >= 0.24
                    && s.vert_byte_match_linear_nz > s.vert_byte_match_s8_nz + 0.06))
        {
            let layout = if mode4_blocks > tiled_blocks {
                Tiles8bppLayout::Mode4Bitmap
            } else {
                Tiles8bppLayout::Tiled8x8
            };
            return Ok((slice.len() / 64, layout));
        }
        return Err("512B 8bpp tileset bank failed strong single-block threshold".to_string());
    }
    let min_pct = if total_blocks < 4 {
        100
    } else if total_blocks < 6 {
        80
    } else {
        75
    };
    if total_blocks < 2 || valid_blocks * 100 < total_blocks * min_pct {
        return Err("8bpp tileset bank failed contiguous block consistency".to_string());
    }
    let layout = if mode4_blocks > tiled_blocks {
        Tiles8bppLayout::Mode4Bitmap
    } else {
        Tiles8bppLayout::Tiled8x8
    };
    Ok((slice.len() / 64, layout))
}

/// Scan an unclaimed byte range `[range_start, range_end)` of `rom` for
/// contiguous uncompressed 8bpp tileset / Mode-4 bitmap banks (`gfx.gba-tiles-8bpp`).
#[must_use]
pub fn scan_contiguous_tiles_8bpp_in_range(
    rom: &[u8],
    range_start: usize,
    range_end: usize,
) -> Vec<ContiguousTiles8bppBank> {
    let effective_len = rom.len().min(MAX_ROM_SIZE);
    let end = range_end.min(effective_len);
    let start = range_start.max(HEADER_SIZE);
    // Start at 2-byte alignment so 8bpp tilesets following 2B/4B/8B/12B/16B/32B
    // headers or palettes are scanned in-phase.
    let mut pos = (start.saturating_add(1)) & !1;
    if pos >= end || end - pos < MIN_TILES_8BPP_BYTES {
        return Vec::new();
    }

    let mut out: Vec<ContiguousTiles8bppBank> = Vec::new();
    while pos + MIN_TILES_8BPP_BYTES <= end {
        if rom[pos..pos + 4].iter().all(|&b| b == 0xFF) {
            pos += 4;
            continue;
        }
        // Probe current 4-byte phase first; if it fails cheap-prefiltered, probe 8-byte phases
        // within `[pos..pos+64)` (plus `pos+4`) to lock onto unaligned 64B tile boundaries.
        let mut seed_pos: Option<usize> = None;
        let mut is_compact_seed = false;
        if pos + TILES_8BPP_BLOCK_BYTES <= end {
            if classify_8bpp_block(&rom[pos..pos + TILES_8BPP_BLOCK_BYTES], effective_len).is_some()
            {
                seed_pos = Some(pos);
            } else {
                let probe = &rom[pos..pos + TILES_8BPP_BLOCK_BYTES];
                if !is_constant_or_padding_block(probe)
                    && !gfx_block_has_code_signature(probe)
                    && !is_text_like_block(probe)
                    && !has_rom_pointer_cluster(probe, effective_len)
                    && !looks_like_pcm8_block(probe)
                {
                    for &ph in &[
                        8usize, 16, 24, 32, 40, 48, 56, 4, 12, 20, 28, 36, 44, 52, 60, 2, 6, 10, 14,
                    ] {
                        let cand = pos + ph;
                        if cand + TILES_8BPP_BLOCK_BYTES <= end
                            && classify_8bpp_block(
                                &rom[cand..cand + TILES_8BPP_BLOCK_BYTES],
                                effective_len,
                            )
                            .is_some()
                        {
                            seed_pos = Some(cand);
                            break;
                        }
                    }
                }
            }
        }
        if seed_pos.is_none()
            && pos + MIN_TILES_8BPP_BYTES <= end
            && out
                .last()
                .is_none_or(|prev| pos >= prev.offset + prev.size + TILES_8BPP_BLOCK_BYTES)
            && compact_classify_8bpp_block(&rom[pos..pos + MIN_TILES_8BPP_BYTES], effective_len)
                .is_some()
        {
            seed_pos = Some(pos);
            is_compact_seed = true;
        }
        let Some(sp) = seed_pos else {
            pos += TILES_8BPP_SCAN_STEP;
            continue;
        };

        if is_compact_seed {
            let mut run_end = sp + MIN_TILES_8BPP_BYTES;
            while run_end + 64 <= end
                && run_end - sp < TILES_8BPP_BLOCK_BYTES
                && compact_classify_8bpp_block(&rom[run_end - 192..run_end + 64], effective_len)
                    .is_some()
            {
                run_end += 64;
            }
            let (trim_start, trim_end) = trim_gfx_padding(&rom[sp..run_end], sp, 64);
            let run_len = trim_end.saturating_sub(trim_start);
            if run_len >= MIN_TILES_8BPP_BYTES {
                if let Ok((tile_count, layout)) =
                    validate_8bpp_bank_slice(&rom[trim_start..trim_end], effective_len)
                {
                    if let Some(prev) = out.last_mut() {
                        if prev.offset + prev.size == trim_start {
                            prev.size += run_len;
                            prev.tile_count += tile_count;
                            pos = (run_end.saturating_add(1)) & !1;
                            continue;
                        }
                    }
                    out.push(ContiguousTiles8bppBank {
                        offset: trim_start,
                        size: run_len,
                        tile_count,
                        layout,
                    });
                    pos = (run_end.saturating_add(1)) & !1;
                    continue;
                }
            }
            pos = run_end.max(sp + TILES_8BPP_SCAN_STEP);
            continue;
        }

        let (snapped_start, _) =
            trim_gfx_padding(&rom[sp..sp + TILES_8BPP_BLOCK_BYTES], sp, 64);
        let run_start = if snapped_start > sp
            && snapped_start + TILES_8BPP_BLOCK_BYTES <= end
            && classify_8bpp_block(
                &rom[snapped_start..snapped_start + TILES_8BPP_BLOCK_BYTES],
                effective_len,
            )
            .is_some()
        {
            snapped_start
        } else {
            sp
        };
        let mut run_end = run_start + TILES_8BPP_BLOCK_BYTES;
        let mut cursor = run_end;
        while cursor + TILES_8BPP_BLOCK_BYTES <= end {
            let blk = &rom[cursor..cursor + TILES_8BPP_BLOCK_BYTES];
            if classify_8bpp_block(blk, effective_len).is_some() {
                run_end = cursor + TILES_8BPP_BLOCK_BYTES;
                cursor = run_end;
            } else if !gfx_block_has_code_signature(blk)
                && !is_text_like_block(blk)
                && cursor + 2 * TILES_8BPP_BLOCK_BYTES <= end
                && classify_8bpp_block(
                    &rom[cursor + TILES_8BPP_BLOCK_BYTES..cursor + 2 * TILES_8BPP_BLOCK_BYTES],
                    effective_len,
                )
                .is_some()
            {
                run_end = cursor + 2 * TILES_8BPP_BLOCK_BYTES;
                cursor = run_end;
            } else {
                break;
            }
        }
        // Tail-extend in 128B (2-tile) then 64B (1-tile) steps when the remaining tail stays valid 8bpp
        while run_end + 128 <= end && run_end >= run_start + TILES_8BPP_BLOCK_BYTES {
            let tail = &rom[run_end..run_end + 128];
            let overlap_blk = &rom[run_end + 128 - TILES_8BPP_BLOCK_BYTES..run_end + 128];
            if !is_constant_or_padding_block(tail)
                && !gfx_block_has_code_signature(tail)
                && !is_text_like_block(tail)
                && !has_rom_pointer_cluster(tail, effective_len)
                && classify_8bpp_block(overlap_blk, effective_len).is_some()
            {
                run_end += 128;
            } else {
                break;
            }
        }
        while run_end + 64 <= end && run_end >= run_start + TILES_8BPP_BLOCK_BYTES {
            let tail = &rom[run_end..run_end + 64];
            let overlap_blk = &rom[run_end + 64 - TILES_8BPP_BLOCK_BYTES..run_end + 64];
            if !is_constant_or_padding_block(tail)
                && !gfx_block_has_code_signature(tail)
                && !is_text_like_block(tail)
                && !has_rom_pointer_cluster(tail, effective_len)
                && classify_8bpp_block(overlap_blk, effective_len).is_some()
            {
                run_end += 64;
            } else {
                break;
            }
        }

        let (trim_start, trim_end) = trim_gfx_padding(&rom[run_start..run_end], run_start, 64);
        let run_len = trim_end.saturating_sub(trim_start);
        if run_len >= MIN_TILES_8BPP_BYTES {
            if let Ok((tile_count, layout)) =
                validate_8bpp_bank_slice(&rom[trim_start..trim_end], effective_len)
            {
                out.push(ContiguousTiles8bppBank {
                    offset: trim_start,
                    size: run_len,
                    tile_count,
                    layout,
                });
                pos = (run_end.saturating_add(1)) & !1;
                continue;
            }
        }
        pos = run_end.max(run_start + TILES_8BPP_SCAN_STEP);
    }

    out
}

/// Scan an entire ROM (past `0xC0`) for contiguous 8bpp tileset / Mode-4 bitmap banks.
#[must_use]
pub fn scan_contiguous_tiles_8bpp(rom: &[u8]) -> Vec<ContiguousTiles8bppBank> {
    scan_contiguous_tiles_8bpp_in_range(rom, HEADER_SIZE, rom.len().min(MAX_ROM_SIZE))
}

// ---------------------------------------------------------------------------
// Scanner 4: `gfx.gba-bitmap-rgb555` (Contiguous 15-bit RGB555 Direct-Color Bitmaps)
// ---------------------------------------------------------------------------

#[inline]
fn rgb555_manhattan(a: u16, b: u16) -> u32 {
    let dr = (a & 0x1F).abs_diff(b & 0x1F);
    let dg = ((a >> 5) & 0x1F).abs_diff((b >> 5) & 0x1F);
    let db = ((a >> 10) & 0x1F).abs_diff((b >> 10) & 0x1F);
    u32::from(dr) + u32::from(dg) + u32::from(db)
}

/// Validate a `gfx.gba-bitmap-rgb555` slice for `gbakit map verify`.
pub fn validate_bitmap_rgb555_slice(slice: &[u8]) -> Result<(), String> {
    if slice.len() < 128 || !slice.len().is_multiple_of(2) {
        return Err(format!(
            "gfx.gba-bitmap-rgb555 slice {} bytes is not a >= 128-byte even pixel multiple",
            slice.len()
        ));
    }
    if is_constant_or_padding_block(slice) {
        return Err("gfx.gba-bitmap-rgb555 slice is constant/padding".to_string());
    }
    let pixels = slice.as_chunks::<2>().0;
    let bit15_clear = pixels
        .iter()
        .filter(|&&p| (u16::from_le_bytes(p) & 0x8000) == 0)
        .count();
    if bit15_clear * 100 < pixels.len() * 96 {
        return Err(format!(
            "gfx.gba-bitmap-rgb555 bit-15 clear ratio ({bit15_clear}/{}) below 96%",
            pixels.len()
        ));
    }
    Ok(())
}

/// Returns `true` if `blk` (`>= 256` bytes, even) has the statistical signature of a
/// 15-bit RGB555 direct-color bitmap (bit-15 clear `>= 98.5%`, full 15-bit RGB color
/// usage, strong 2D horizontal & vertical RGB channel smoothness, and non-tilemap/code).
pub(crate) fn block_passes_bitmap_rgb555(blk: &[u8], effective_rom_len: usize) -> bool {
    if blk.len() < 256 || !blk.len().is_multiple_of(2) {
        return false;
    }
    if is_constant_or_padding_block(blk)
        || gfx_block_has_code_signature(blk)
        || is_text_like_block(blk)
        || has_rom_pointer_cluster(blk, effective_rom_len)
        || looks_like_pcm8_block(blk)
    {
        return false;
    }
    // Reject 2-byte / 4-byte repeating debug/padding fills (e.g. 0xDEADBEEF, 0xAA55AA55)
    if blk.len() >= 32 {
        let rep4 = blk.windows(5).filter(|w| w[0] == w[4]).count();
        if rep4 * 100 >= (blk.len() - 4) * 85 {
            return false;
        }
    }

    let pixels = blk.as_chunks::<2>().0;
    let n = pixels.len();
    if n < 128 {
        return false;
    }

    let mut bit15_clear = 0usize;
    let mut non_zero = 0usize;
    let mut high_rgb = 0usize; // >= 0x0400 (uses green/blue channels, not small-int/tilemap index)
    let mut r_mask = 0u32;
    let mut g_mask = 0u32;
    let mut b_mask = 0u32;
    let mut distinct: HashSet<u16> = HashSet::new();
    let mut sum_h_diff = 0u64;
    let mut exact_h = 0usize;
    let mut near_h = 0usize;
    let mut small_u16_step = 0usize;
    let mut prev: Option<u16> = None;

    for &pair in pixels {
        let w = u16::from_le_bytes(pair);
        if (w & 0x8000) == 0 {
            bit15_clear += 1;
        }
        if w != 0 {
            non_zero += 1;
            if w >= 0x0400 {
                high_rgb += 1;
            }
            r_mask |= 1u32 << (w & 0x1F);
            g_mask |= 1u32 << ((w >> 5) & 0x1F);
            b_mask |= 1u32 << ((w >> 10) & 0x1F);
        }
        if distinct.len() < 128 {
            distinct.insert(w);
        }
        if let Some(p) = prev {
            let d = rgb555_manhattan(p, w);
            sum_h_diff += u64::from(d);
            if p == w {
                exact_h += 1;
            }
            if d <= 6 {
                near_h += 1;
            }
            let raw_diff = w.abs_diff(p);
            if (1..=4).contains(&raw_diff) {
                small_u16_step += 1;
            }
        }
        prev = Some(w);
    }

    // Strict bit-15 clear check (>= 98.5%)
    if bit15_clear * 1000 < n * 985 {
        return false;
    }
    // Reject 16-bit numeric/trig/projection LUT ramps (e.g. 0x1201, 0x1203, 0x1205...)
    // where adjacent u16s step by 1..=4 without flat pixel runs.
    if small_u16_step * 100 >= (n - 1) * 45 && exact_h * 100 < (n - 1) * 15 {
        return false;
    }
    // Require genuine multi-channel RGB555 color diversity (rejects 0x0400/0x0800 bitflags/tilemaps)
    let r_cnt = r_mask.count_ones();
    let g_cnt = g_mask.count_ones();
    let b_cnt = b_mask.count_ones();
    if r_cnt < 2 || g_cnt < 2 || b_cnt < 2 || (r_cnt + g_cnt + b_cnt) < 10 {
        return false;
    }
    // Reject sparse/zero-heavy/small-int tables and low-color LUTs
    if distinct.len() < 16 || non_zero * 100 < n * 25 || high_rgb * 100 < non_zero * 30 {
        return false;
    }

    let pairs = (n - 1) as f64;
    let mean_h_diff = sum_h_diff as f64 / pairs;
    // Uniform random RGB555 has mean Manhattan distance ~31.0; smooth 15-bit imagery is <= 12.0
    if mean_h_diff > 12.0 {
        return false;
    }
    if exact_h * 100 < (n - 1) * 8 && near_h * 100 < (n - 1) * 48 {
        return false;
    }

    // Reject 16-bit BG tilemaps masquerading as RGB555: tilemaps have top-3 palette banks
    // (bits 12..15) >= 85% AND low-10-bit sequential tile-index steps.
    let mut top4_counts = [0usize; 16];
    let mut step1_tile = 0usize;
    for i in 0..n {
        let w = u16::from_le_bytes(pixels[i]);
        top4_counts[(w >> 12) as usize] += 1;
        if i > 0 {
            let pw = u16::from_le_bytes(pixels[i - 1]);
            if (w & 0x03FF).abs_diff(pw & 0x03FF) <= 1 && (w & 0x03FF) != (pw & 0x03FF) {
                step1_tile += 1;
            }
        }
    }
    top4_counts.sort_unstable();
    let top2_hi = top4_counts[15] + top4_counts[14];
    if top2_hi * 100 >= n * 85 && step1_tile * 100 >= (n - 1) * 20 {
        return false;
    }

    // Require 2D vertical RGB smoothness at a common GBA bitmap width (8..240 px)
    let mut best_v_diff = f64::MAX;
    for &stride in &[240usize, 160, 128, 120, 96, 80, 64, 56, 48, 40, 32, 24, 16, 12, 8] {
        if n >= stride * 2 {
            let mut sum_v = 0u64;
            let v_pairs = n - stride;
            for i in 0..v_pairs {
                let a = u16::from_le_bytes(pixels[i]);
                let b = u16::from_le_bytes(pixels[i + stride]);
                sum_v += u64::from(rgb555_manhattan(a, b));
            }
            let mv = sum_v as f64 / v_pairs as f64;
            if mv < best_v_diff {
                best_v_diff = mv;
            }
        }
    }
    best_v_diff <= 13.0
}

fn validate_bitmap_rgb555_bank_slice(
    slice: &[u8],
    effective_rom_len: usize,
) -> Result<usize, String> {
    if slice.len() < MIN_BITMAP_RGB555_BYTES || !slice.len().is_multiple_of(2) {
        return Err(format!(
            "RGB555 bitmap bank size {} invalid (< {} or odd)",
            slice.len(),
            MIN_BITMAP_RGB555_BYTES
        ));
    }
    if gfx_region_has_code_signature(slice) {
        return Err("RGB555 bitmap bank contains ARM/Thumb code signatures".to_string());
    }
    validate_bitmap_rgb555_slice(slice)?;

    let mut total_blocks = 0usize;
    let mut valid_blocks = 0usize;
    let mut pos = 0usize;
    while pos + BITMAP_RGB555_BLOCK_BYTES <= slice.len() {
        total_blocks += 1;
        if block_passes_bitmap_rgb555(
            &slice[pos..pos + BITMAP_RGB555_BLOCK_BYTES],
            effective_rom_len,
        ) {
            valid_blocks += 1;
        }
        pos += BITMAP_RGB555_BLOCK_BYTES;
    }
    if total_blocks == 1 {
        // Strict single-block (512..1023 B) RGB555 bitmap check: require unmistakable 2D smoothness,
        // non-trivial horizontal flat pixel runs (rejecting 1D arithmetic/XOR ramps), and non-zero
        // vertical variation (rejecting exact 1D periodic patterns).
        if valid_blocks == 1 {
            let pixels = slice[..BITMAP_RGB555_BLOCK_BYTES].as_chunks::<2>().0;
            let n = pixels.len();
            let mut sum_h = 0u64;
            let mut exact_h = 0usize;
            let mut distinct: HashSet<u16> = HashSet::new();
            for i in 0..n {
                let w = u16::from_le_bytes(pixels[i]);
                if distinct.len() < 32 {
                    distinct.insert(w);
                }
                if i > 0 {
                    let p = u16::from_le_bytes(pixels[i - 1]);
                    if p == w {
                        exact_h += 1;
                    }
                    sum_h += u64::from(rgb555_manhattan(p, w));
                }
            }
            let mean_h = sum_h as f64 / (n - 1) as f64;
            let mut best_v = f64::MAX;
            for &stride in &[128usize, 96, 80, 64, 48, 32, 24, 16, 8] {
                if n >= stride * 2 {
                    let mut sv = 0u64;
                    let vp = n - stride;
                    for i in 0..vp {
                        sv += u64::from(rgb555_manhattan(
                            u16::from_le_bytes(pixels[i]),
                            u16::from_le_bytes(pixels[i + stride]),
                        ));
                    }
                    best_v = best_v.min(sv as f64 / vp as f64);
                }
            }
            if distinct.len() >= 20
                && exact_h * 100 >= (n - 1) * 12
                && mean_h <= 9.5
                && (0.05..=10.5).contains(&best_v)
            {
                return Ok(slice.len() / 2);
            }
        }
        return Err("512B RGB555 bitmap bank failed strict single-block threshold".to_string());
    }
    let min_pct = if total_blocks < 4 { 100 } else { 80 };
    if total_blocks < 2 || valid_blocks * 100 < total_blocks * min_pct {
        return Err("RGB555 bitmap bank failed contiguous block consistency".to_string());
    }
    Ok(slice.len() / 2)
}

/// Scan an unclaimed byte range `[range_start, range_end)` of `rom` for
/// contiguous 15-bit RGB555 direct-color bitmap banks (`gfx.gba-bitmap-rgb555`).
#[must_use]
pub fn scan_contiguous_bitmaps_rgb555_in_range(
    rom: &[u8],
    range_start: usize,
    range_end: usize,
) -> Vec<ContiguousBitmapRgb555Bank> {
    let effective_len = rom.len().min(MAX_ROM_SIZE);
    let end = range_end.min(effective_len);
    let start = range_start.max(HEADER_SIZE);
    let mut pos = (start.saturating_add(3)) & !3;
    if pos >= end || end - pos < MIN_BITMAP_RGB555_BYTES {
        return Vec::new();
    }

    let mut out = Vec::new();
    while pos + MIN_BITMAP_RGB555_BYTES <= end {
        if rom[pos..pos + 4].iter().all(|&b| b == 0xFF) {
            pos += 4;
            continue;
        }
        if !block_passes_bitmap_rgb555(
            &rom[pos..pos + BITMAP_RGB555_BLOCK_BYTES],
            effective_len,
        ) {
            pos += BITMAP_RGB555_SCAN_STEP;
            continue;
        }

        let (snapped_start, _) =
            trim_gfx_padding(&rom[pos..pos + BITMAP_RGB555_BLOCK_BYTES], pos, 4);
        let run_start = if snapped_start > pos
            && snapped_start + BITMAP_RGB555_BLOCK_BYTES <= end
            && block_passes_bitmap_rgb555(
                &rom[snapped_start..snapped_start + BITMAP_RGB555_BLOCK_BYTES],
                effective_len,
            ) {
            snapped_start
        } else {
            pos
        };
        let mut run_end = run_start + BITMAP_RGB555_BLOCK_BYTES;
        let mut cursor = run_end;
        while cursor + BITMAP_RGB555_BLOCK_BYTES <= end {
            let blk = &rom[cursor..cursor + BITMAP_RGB555_BLOCK_BYTES];
            if block_passes_bitmap_rgb555(blk, effective_len) {
                run_end = cursor + BITMAP_RGB555_BLOCK_BYTES;
                cursor = run_end;
            } else if !gfx_block_has_code_signature(blk)
                && !is_text_like_block(blk)
                && cursor + 2 * BITMAP_RGB555_BLOCK_BYTES <= end
                && block_passes_bitmap_rgb555(
                    &rom[cursor + BITMAP_RGB555_BLOCK_BYTES
                        ..cursor + 2 * BITMAP_RGB555_BLOCK_BYTES],
                    effective_len,
                )
            {
                run_end = cursor + 2 * BITMAP_RGB555_BLOCK_BYTES;
                cursor = run_end;
            } else {
                break;
            }
        }

        let (trim_start, trim_end) = trim_gfx_padding(&rom[run_start..run_end], run_start, 4);
        let run_len = trim_end.saturating_sub(trim_start);
        if run_len >= MIN_BITMAP_RGB555_BYTES {
            if let Ok(pixel_count) =
                validate_bitmap_rgb555_bank_slice(&rom[trim_start..trim_end], effective_len)
            {
                out.push(ContiguousBitmapRgb555Bank {
                    offset: trim_start,
                    size: run_len,
                    pixel_count,
                });
                pos = (run_end.saturating_add(3)) & !3;
                continue;
            }
        }
        pos = run_end.max(run_start + BITMAP_RGB555_SCAN_STEP);
    }

    out
}

/// Scan an entire ROM (past `0xC0`) for contiguous 15-bit RGB555 bitmap banks.
#[must_use]
pub fn scan_contiguous_bitmaps_rgb555(rom: &[u8]) -> Vec<ContiguousBitmapRgb555Bank> {
    scan_contiguous_bitmaps_rgb555_in_range(rom, HEADER_SIZE, rom.len().min(MAX_ROM_SIZE))
}

// ---------------------------------------------------------------------------
// Scanner 5: `gfx.gba-font-1bpp` (Contiguous 1bpp Bitmap Font Banks)
// ---------------------------------------------------------------------------

fn block_passes_font_1bpp(blk: &[u8], effective_rom_len: usize) -> bool {
    if blk.len() < FONT_1BPP_BLOCK_BYTES || !blk.len().is_multiple_of(8) {
        return false;
    }
    if is_constant_or_padding_block(blk)
        || gfx_block_has_code_signature(blk)
        || is_text_like_block(blk)
        || has_rom_pointer_cluster(blk, effective_rom_len)
        || looks_like_pcm8_block(blk)
    {
        return false;
    }
    // Reject 2-byte / 4-byte repeating debug/padding fills (e.g. 0xDEADBEEF, 0xAA55AA55)
    if blk.len() >= 32 {
        let rep4 = blk.windows(5).filter(|w| w[0] == w[4]).count();
        if rep4 * 100 >= (blk.len() - 4) * 85 {
            return false;
        }
    }
    super::sorted_ptr_slicer::chunk_passes_font_1bpp(blk)
}

/// Scan an unclaimed byte range `[range_start, range_end)` of `rom` for
/// contiguous 1bpp bitmap font banks (`gfx.gba-font-1bpp`).
#[must_use]
pub fn scan_contiguous_fonts_1bpp_in_range(
    rom: &[u8],
    range_start: usize,
    range_end: usize,
) -> Vec<ContiguousFont1bppBank> {
    let effective_len = rom.len().min(MAX_ROM_SIZE);
    let end = range_end.min(effective_len);
    let start = range_start.max(HEADER_SIZE);
    let mut pos = (start.saturating_add(3)) & !3;
    if pos >= end || end - pos < MIN_FONT_1BPP_BANK_BYTES {
        return Vec::new();
    }

    let mut out = Vec::new();
    while pos + MIN_FONT_1BPP_BANK_BYTES <= end {
        if rom[pos..pos + 8].iter().all(|&b| b == 0xFF) {
            pos += 8;
            continue;
        }
        if !block_passes_font_1bpp(&rom[pos..pos + FONT_1BPP_BLOCK_BYTES], effective_len) {
            pos += FONT_1BPP_SCAN_STEP;
            continue;
        }
        let run_start = pos;
        let mut run_end = run_start + FONT_1BPP_BLOCK_BYTES;
        let mut cursor = run_end;
        while cursor + FONT_1BPP_BLOCK_BYTES <= end {
            let blk = &rom[cursor..cursor + FONT_1BPP_BLOCK_BYTES];
            if block_passes_font_1bpp(blk, effective_len) {
                run_end = cursor + FONT_1BPP_BLOCK_BYTES;
                cursor = run_end;
            } else {
                break;
            }
        }
        let (trim_start, trim_end) = trim_gfx_padding(&rom[run_start..run_end], run_start, 8);
        let run_len = trim_end.saturating_sub(trim_start);
        if run_len >= MIN_FONT_1BPP_BANK_BYTES
            && !gfx_region_has_code_signature(&rom[trim_start..trim_end])
            && super::sorted_ptr_slicer::validate_font_1bpp_slice(&rom[trim_start..trim_end])
                .is_ok()
        {
            out.push(ContiguousFont1bppBank {
                offset: trim_start,
                size: run_len,
                glyph_count: run_len / 8,
            });
            pos = (run_end.saturating_add(3)) & !3;
            continue;
        }
        pos = run_end.max(run_start + FONT_1BPP_SCAN_STEP);
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_synthetic_4bpp_tileset(tile_count: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(tile_count * 32);
        for t in 0..tile_count {
            let c1 = ((t % 6) + 1) as u8;
            let c2 = (((t + 2) % 6) + 1) as u8;
            let c3 = (((t + 4) % 6) + 1) as u8;
            for r in 0..8 {
                let row = if r == 0 || r == 7 {
                    [0x00, (c1 << 4) | c1, (c1 << 4) | c1, 0x00]
                } else if r < 4 {
                    [(c1 << 4), (c2 << 4) | c2, (c2 << 4) | c2, c1]
                } else {
                    [(c1 << 4), (c3 << 4) | c3, (c3 << 4) | c3, c1]
                };
                out.extend_from_slice(&row);
            }
        }
        out
    }

    fn make_synthetic_8bpp_tileset(tile_count: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(tile_count * 64);
        for t in 0..tile_count {
            let base = (16 + (t % 20) * 7) as u8;
            let hi = base.wrapping_add(3);
            let mid = base.wrapping_add(11);
            for r in 0..8 {
                let mut row = [0u8; 8];
                for (c, px) in row.iter_mut().enumerate() {
                    *px = if r == 0 || r == 7 || c == 0 || c == 7 {
                        base
                    } else if r < 4 {
                        hi
                    } else {
                        mid
                    };
                }
                out.extend_from_slice(&row);
            }
        }
        out
    }

    fn make_synthetic_tilemap(entries: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(entries * 2);
        for i in 0..entries {
            let row = i / 32;
            let col = i % 32;
            let pal = if row % 4 == 0 { 1u16 } else { 2u16 };
            let tile_idx = ((row * 4 + col / 2) % 400) as u16;
            let flip = if col == 31 { 0x0400u16 } else { 0 };
            let entry = (pal << 12) | flip | tile_idx;
            out.extend_from_slice(&entry.to_le_bytes());
        }
        out
    }

    fn make_synthetic_thumb_code(bytes: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(bytes);
        let pattern: &[u16] = &[
            0xB5F0, // push {r4-r7, lr}
            0x4804, // ldr r0, [pc, #16]
            0x2101, // mov r1, #1
            0x6001, // str r1, [r0]
            0xF000, 0xF810, // bl +0x20
            0xBDF0, // pop {r4-r7, pc}
            0x4770, // bx lr
        ];
        while out.len() + 2 <= bytes {
            for &hw in pattern {
                if out.len() + 2 > bytes {
                    break;
                }
                out.extend_from_slice(&hw.to_le_bytes());
            }
        }
        out.resize(bytes, 0);
        out
    }

    fn make_synthetic_prng_noise(bytes: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(bytes);
        let mut state: u32 = 0x1234_5678;
        for _ in 0..bytes {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            out.push((state >> 24) as u8);
        }
        out
    }

    fn make_synthetic_pcm8_sine(bytes: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(bytes);
        for i in 0..bytes {
            let angle = (i as f64) * 2.0 * std::f64::consts::PI / 32.0;
            let s = (angle.sin() * 90.0).round() as i8;
            out.push(s as u8);
        }
        out
    }

    #[test]
    fn detects_synthetic_4bpp_tileset() {
        let mut rom = vec![0xFFu8; 0x1000];
        let tiles = make_synthetic_4bpp_tileset(96); // 3 KiB
        rom.extend_from_slice(&tiles);
        rom.extend_from_slice(&vec![0xFFu8; 0x1000]);

        let found = scan_contiguous_tiles_4bpp(&rom);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].offset, 0x1000);
        assert_eq!(found[0].size, 96 * 32);
        assert_eq!(found[0].tile_count, 96);
    }

    #[test]
    fn detects_synthetic_8bpp_tileset() {
        let mut rom = vec![0xFFu8; 0x1000];
        let tiles = make_synthetic_8bpp_tileset(80); // 5 KiB
        rom.extend_from_slice(&tiles);
        rom.extend_from_slice(&vec![0xFFu8; 0x1000]);

        let found = scan_contiguous_tiles_8bpp(&rom);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].offset, 0x1000);
        assert_eq!(found[0].size, 80 * 64);
        assert_eq!(found[0].tile_count, 80);
        assert_eq!(found[0].layout, Tiles8bppLayout::Tiled8x8);
    }

    #[test]
    fn detects_synthetic_bg_tilemap() {
        let mut rom = vec![0xFFu8; 0x1000];
        let map = make_synthetic_tilemap(1024); // 2 KiB screenblock
        rom.extend_from_slice(&map);
        rom.extend_from_slice(&vec![0xFFu8; 0x1000]);

        let found = scan_contiguous_tilemaps(&rom);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].offset, 0x1000);
        assert_eq!(found[0].size, 2048);
        assert_eq!(found[0].entry_count, 1024);
    }

    #[test]
    fn rejects_thumb_code_noise_text_and_pcm8() {
        let mut rom = vec![0xFFu8; 0x1000];
        rom.extend_from_slice(&make_synthetic_thumb_code(0x2000));
        rom.extend_from_slice(&vec![0xFFu8; 0x400]);
        rom.extend_from_slice(&make_synthetic_prng_noise(0x2000));
        rom.extend_from_slice(&vec![0xFFu8; 0x400]);
        // ASCII text block
        let text = b"The quick brown fox jumps over the lazy dog.\0".repeat(200);
        rom.extend_from_slice(&text[..0x2000]);
        rom.extend_from_slice(&vec![0xFFu8; 0x400]);
        rom.extend_from_slice(&make_synthetic_pcm8_sine(0x2000));
        rom.extend_from_slice(&vec![0xFFu8; 0x400]);

        assert!(scan_contiguous_tiles_4bpp(&rom).is_empty());
        assert!(scan_contiguous_tiles_8bpp(&rom).is_empty());
        assert!(scan_contiguous_tilemaps(&rom).is_empty());
    }

    #[test]
    fn rejects_arm32_code_and_binary_bitmasks() {
        let mut rom = vec![0xFFu8; 0x1000];
        // Synthetic ARM32 function bank
        let arm_words: &[u32] = &[
            0xE92D_40F0, // stmfd sp!, {r4-r7, lr}
            0xE3A0_0001, // mov r0, #1
            0xE59F_1008, // ldr r1, [pc, #8]
            0xE581_0000, // str r0, [r1]
            0xE8BD_80F0, // ldmfd sp!, {r4-r7, pc}
            0xE12F_FF1E, // bx lr
        ];
        for _ in 0..350 {
            for &w in arm_words {
                rom.extend_from_slice(&w.to_le_bytes());
            }
        }
        rom.extend_from_slice(&vec![0xFFu8; 0x400]);

        // Synthetic 0x00/0xFF collision bitmask (85% 0x00, 14% 0xFF, 1% edge bits)
        let mut mask = vec![0u8; 0x3000];
        for blk in mask.chunks_mut(256) {
            for b in &mut blk[100..136] {
                *b = 0xFF;
            }
            blk[99] = 0xFE;
            blk[136] = 0x7F;
        }
        rom.extend_from_slice(&mask);
        rom.extend_from_slice(&vec![0xFFu8; 0x400]);

        assert!(scan_contiguous_tiles_4bpp(&rom).is_empty());
        assert!(scan_contiguous_tiles_8bpp(&rom).is_empty());
        assert!(scan_contiguous_tilemaps(&rom).is_empty());
    }

    #[test]
    fn detects_synthetic_mode4_bitmap() {
        let mut rom = vec![0xFFu8; 0x1000];
        // 240x64 Mode-4 stripe (15,360 bytes, multiple of 64)
        let mut bmp = Vec::with_capacity(240 * 64);
        for y in 0..64 {
            for x in 0..240 {
                let band = (x / 16) as u8;
                let shade = ((y / 16) as u8).wrapping_mul(3);
                bmp.push(20u8.wrapping_add(band * 5).wrapping_add(shade));
            }
        }
        rom.extend_from_slice(&bmp);
        rom.extend_from_slice(&vec![0xFFu8; 0x1000]);

        let found = scan_contiguous_tiles_8bpp(&rom);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].offset, 0x1000);
        assert_eq!(found[0].layout, Tiles8bppLayout::Mode4Bitmap);
        assert!(found[0].size >= 14336);
    }

    #[test]
    fn detects_unaligned_4bpp_and_8bpp_tilesets() {
        let mut rom = vec![0xFFu8; 0x100C]; // offset 0x100C (mod 32 == 12)
        let tiles4 = make_synthetic_4bpp_tileset(48); // 1.5 KiB
        rom.extend_from_slice(&tiles4);
        rom.extend_from_slice(&vec![0xFFu8; 0x1008]); // next at 0x2614 (mod 64 == 20)
        let tiles8_off = rom.len();
        let tiles8 = make_synthetic_8bpp_tileset(48); // 3 KiB
        rom.extend_from_slice(&tiles8);
        rom.extend_from_slice(&vec![0xFFu8; 0x1000]);

        let found4 = scan_contiguous_tiles_4bpp(&rom);
        assert!(
            found4.iter().any(|b| b.offset == 0x100C && b.size == 48 * 32),
            "expected unaligned 4bpp bank at 0x100C, got {found4:?}"
        );

        let found8 = scan_contiguous_tiles_8bpp(&rom);
        assert!(
            found8.iter().any(|b| b.offset == tiles8_off && b.size == 48 * 64),
            "expected unaligned 8bpp bank at 0x{tiles8_off:X}, got {found8:?}"
        );
    }

    #[test]
    fn detects_synthetic_mode3_rgb555_bitmap() {
        let mut rom = vec![0xFFu8; 0x1000];
        // 64x64 RGB555 smooth gradient bitmap (8192 bytes)
        let mut bmp = Vec::with_capacity(64 * 64 * 2);
        for y in 0..64u16 {
            for x in 0..64u16 {
                let r = (x / 2) & 0x1F;
                let g = (y / 2) & 0x1F;
                let b = ((x + y) / 4) & 0x1F;
                let px = r | (g << 5) | (b << 10);
                bmp.extend_from_slice(&px.to_le_bytes());
            }
        }
        rom.extend_from_slice(&bmp);
        rom.extend_from_slice(&vec![0xFFu8; 0x1000]);

        let found = scan_contiguous_bitmaps_rgb555(&rom);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].offset, 0x1000);
        assert_eq!(found[0].size, 8192);
        assert_eq!(found[0].pixel_count, 4096);
    }

    #[test]
    fn detects_vertical_shaded_4bpp_and_2byte_aligned_tiles() {
        let mut rom = vec![0xFFu8; 0x1002]; // 2-byte aligned offset 0x1002
        // 32 shaded 4bpp tiles with horizontal gradient (low exact hn, high vn/vb4)
        for t in 0..32u8 {
            let base = (t % 5) + 1;
            let top = [0x00, base | ((base + 1) << 4), (base + 2) | ((base + 3) << 4), 0x00];
            let mid = [
                base | ((base + 1) << 4),
                (base + 2) | ((base + 3) << 4),
                (base + 4) | ((base + 5) << 4),
                (base + 6) | ((base + 7) << 4),
            ];
            let bot = [
                (base + 1) | ((base + 2) << 4),
                (base + 3) | ((base + 4) << 4),
                (base + 5) | ((base + 6) << 4),
                (base + 7) | (base << 4),
            ];
            rom.extend_from_slice(&top);
            for _ in 0..4 {
                rom.extend_from_slice(&mid);
            }
            for _ in 0..2 {
                rom.extend_from_slice(&bot);
            }
            rom.extend_from_slice(&top);
        }
        rom.extend_from_slice(&vec![0xFFu8; 0x400]);

        let found = scan_contiguous_tiles_4bpp(&rom);
        assert!(
            found.iter().any(|b| (0x1000..=0x1002).contains(&b.offset) && b.size == 32 * 32),
            "expected shaded 4bpp bank at 0x1000..=0x1002, got {found:?}"
        );
    }

    #[test]
    fn rejects_thumb_interworking_epilogue_and_be_coord_ramp() {
        let mut rom = vec![0xFFu8; 0x1000];
        // Thumb interworking epilogue stub (POP {r0}; BX r0)
        for _ in 0..128 {
            rom.extend_from_slice(&0xBC01u16.to_le_bytes());
            rom.extend_from_slice(&0x4700u16.to_le_bytes());
            rom.extend_from_slice(&0x2001u16.to_le_bytes());
            rom.extend_from_slice(&0x6001u16.to_le_bytes());
        }
        rom.extend_from_slice(&vec![0xFFu8; 0x400]);
        // Big-endian coordinate ramp (0x0f02, 0x0f03, 0x0f04...)
        for hi in 0x04u8..0x14 {
            for lo in 0u8..32 {
                rom.push(hi);
                rom.push(lo);
            }
        }
        rom.extend_from_slice(&vec![0xFFu8; 0x400]);

        assert!(scan_contiguous_tiles_4bpp(&rom).is_empty());
        assert!(scan_contiguous_tiles_8bpp(&rom).is_empty());
        assert!(scan_contiguous_tilemaps(&rom).is_empty());
    }

    #[test]
    fn detects_compact_256b_4bpp_and_512b_rgb555() {
        // Compact 8-tile (256 B) 4bpp sprite sheet
        let mut rom = vec![0xFFu8; 0x1000];
        let sprite = make_synthetic_4bpp_tileset(8);
        assert_eq!(sprite.len(), 256);
        rom.extend_from_slice(&sprite);
        rom.extend_from_slice(&vec![0xFFu8; 0x400]);

        let found4 = scan_contiguous_tiles_4bpp(&rom);
        assert_eq!(found4.len(), 1);
        assert_eq!(found4[0].offset, 0x1000);
        assert_eq!(found4[0].size, 256);

        // Compact 512 B (16x16) smooth 15-bit RGB555 direct-color icon bitmap
        let mut rom_rgb = vec![0xFFu8; 0x1000];
        for y in 0u16..16 {
            for x in 0u16..16 {
                let r = (x / 2 + 2) & 0x1F;
                let g = (y / 2 + 4) & 0x1F;
                let b = ((x + y) / 2 + 2) & 0x1F;
                let px = r | (g << 5) | (b << 10);
                rom_rgb.extend_from_slice(&px.to_le_bytes());
            }
        }
        rom_rgb.extend_from_slice(&vec![0xFFu8; 0x400]);
        let found_rgb = scan_contiguous_bitmaps_rgb555(&rom_rgb);
        assert_eq!(found_rgb.len(), 1);
        assert_eq!(found_rgb[0].offset, 0x1000);
        assert_eq!(found_rgb[0].size, 512);
    }
}
