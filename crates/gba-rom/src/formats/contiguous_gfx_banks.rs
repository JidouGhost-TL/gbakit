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

/// Minimum byte length for a contiguous 4bpp tileset bank (2 KiB = 64 tiles).
pub const MIN_TILES_4BPP_BYTES: usize = 2048;
/// Block size for 4bpp tileset scanning (512 B = 16 tiles).
const TILES_4BPP_BLOCK_BYTES: usize = 512;
/// Step size when scanning for 4bpp tileset blocks (256 B = 8 tiles).
const TILES_4BPP_SCAN_STEP: usize = 256;

/// Minimum byte length for a contiguous BG tilemap bank (1 KiB = 512 `u16` entries).
pub const MIN_TILEMAP_BYTES: usize = 1024;
/// Block size for BG tilemap scanning (512 B = 256 `u16` entries).
const TILEMAP_BLOCK_BYTES: usize = 512;
/// Step size when scanning for BG tilemap blocks (256 B = 128 `u16` entries).
const TILEMAP_SCAN_STEP: usize = 256;

/// Minimum byte length for a contiguous 8bpp tileset / Mode-4 bitmap bank (4 KiB = 64 tiles).
pub const MIN_TILES_8BPP_BYTES: usize = 4096;
/// Block size for 8bpp tileset scanning (1024 B = 16 tiles).
const TILES_8BPP_BLOCK_BYTES: usize = 1024;
/// Step size when scanning for 8bpp tileset blocks (512 B = 8 tiles).
const TILES_8BPP_SCAN_STEP: usize = 512;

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

    // Check ARM32 prologues/epilogues/BX lr and AL-condition density
    let words = blk.as_chunks::<4>().0;
    let mut arm_pro = 0usize;
    let mut arm_epi = 0usize;
    let mut arm_bx = 0usize;
    let mut al_cond = 0usize;
    for &wb in words {
        let w = u32::from_le_bytes(wb);
        if (w & 0xF000_0000) == 0xE000_0000 && w != 0xEEEE_EEEE && w != 0xE000_0000 {
            al_cond += 1;
        }
        if (w & 0xFFFF_4000) == 0xE92D_4000 {
            arm_pro += 1;
        } else if (w & 0xFFFF_8000) == 0xE8BD_8000 {
            arm_epi += 1;
        } else if w == 0xE12F_FF1E {
            arm_bx += 1;
        }
    }
    if arm_pro >= 1 || arm_epi >= 1 || arm_bx >= 1 {
        return true;
    }
    if words.len() >= 16 && al_cond * 100 >= words.len() * 35 {
        return true;
    }

    // Check Thumb16 PUSH {lr}, POP {pc}, BX lr, and BL pairs
    let hws = blk.as_chunks::<2>().0;
    let mut push_lr = 0usize;
    let mut pop_pc = 0usize;
    let mut bx_lr = 0usize;
    let mut bl_pairs = 0usize;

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

    if push_lr >= 1 || pop_pc >= 1 || bx_lr >= 2 || bl_pairs >= 3 {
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
        if mean_dx <= 28.0 && mean_dx <= 0.78 * std && r1 >= 0.65 && (0.005..=0.32).contains(&zcr_rate) {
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
    vert_nib_match_nz: f64,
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
    let mut vn_nz_total = 0usize;
    let mut vn_nz_match = 0usize;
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

        // Horizontal nibble correlation across each 4-byte (8-pixel) row
        for r in 0..8 {
            let row = &tile[r * 4..r * 4 + 4];
            for c in 0..4 {
                let b = row[c];
                let lo = b & 0x0F;
                let hi = b >> 4;
                if lo != 0 || hi != 0 {
                    hn_nz_total += 1;
                    if lo == hi {
                        hn_nz_match += 1;
                    }
                }
                if c < 3 {
                    let next_lo = row[c + 1] & 0x0F;
                    if hi != 0 || next_lo != 0 {
                        hn_nz_total += 1;
                        if hi == next_lo {
                            hn_nz_match += 1;
                        }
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
                        }
                    }
                    let a_hi = a >> 4;
                    let b_hi = b >> 4;
                    if a_hi != 0 || b_hi != 0 {
                        vn_nz_total += 1;
                        if a_hi == b_hi {
                            vn_nz_match += 1;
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
        vert_nib_match_nz: if vn_nz_total > 0 {
            vn_nz_match as f64 / vn_nz_total as f64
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
    if s.total_tiles < 16 || s.non_empty_tiles * 4 < s.total_tiles || s.distinct_bytes < 5 {
        return false;
    }
    // Reject sparse 0x00/0xFF binary bitmasks (collision masks / 1bpp alpha masks)
    let zero_or_ff = blk.iter().filter(|&&b| b == 0x00 || b == 0xFF).count();
    if zero_or_ff * 100 >= blk.len() * 85 {
        return false;
    }
    if !(1.20..6.80).contains(&s.entropy) {
        return false;
    }
    // Per-tile unique-nibble cardinality: random 32B tile has ~15.74 unique nibbles;
    // real 4bpp sprites/BG tiles use bounded subsets of the 16-color palette.
    if s.mean_unique_nibbles > 12.2 {
        return false;
    }
    // Strong 2D 8x8 4bpp spatial correlation (random: hn=6.25%, vn=6.25%, vb4=0.39%)
    if s.horiz_nib_match_nz < 0.28 || s.vert_nib_match_nz < 0.28 || s.vert_byte_match_s4_nz < 0.14 {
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
    if !(1.20..6.80).contains(&overall_h) {
        return Err(format!("4bpp tileset bank entropy {overall_h:.2} out of range"));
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
    if total_blocks < 4 || valid_blocks * 100 < total_blocks * 80 {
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
    let mut pos = (start.saturating_add(31)) & !31;
    if pos >= end || end - pos < MIN_TILES_4BPP_BYTES {
        return Vec::new();
    }

    let mut out = Vec::new();
    while pos + MIN_TILES_4BPP_BYTES <= end {
        if rom[pos..pos + 32].iter().all(|&b| b == 0xFF) {
            pos += 32;
            continue;
        }
        if !block_passes_4bpp(&rom[pos..pos + TILES_4BPP_BLOCK_BYTES], effective_len) {
            pos += TILES_4BPP_SCAN_STEP;
            continue;
        }

        // Extend forward in 512B blocks (allowing at most 1 non-code transition/blank
        // block bridged by a valid 4bpp block).
        // Snap `run_start` past any leading 0xFF/0x00 padding inside the seed block
        // so forward 512B extension aligns cleanly with the true tileset start.
        let (snapped_start, _) = trim_gfx_padding(&rom[pos..pos + TILES_4BPP_BLOCK_BYTES], pos, 32);
        let run_start = if snapped_start > pos
            && snapped_start + TILES_4BPP_BLOCK_BYTES <= end
            && block_passes_4bpp(
                &rom[snapped_start..snapped_start + TILES_4BPP_BLOCK_BYTES],
                effective_len,
            ) {
            snapped_start
        } else {
            pos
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
                pos = (run_end.saturating_add(31)) & !31;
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

    // Reject trivial / constant / 0x00-0xFF bitmasks / pure-identity ramp blocks
    if distinct.len() < 6
        || zero_count * 100 >= count * 80
        || ffff_count * 100 >= count * 5
        || non_trivial_entries * 100 < count * 25
        || identity_count * 100 >= count * 92
    {
        return false;
    }
    // Flip bits (bits 10..11) are sparse in real GBA BG tilemaps (random = 75%)
    if flip_count * 100 > count * 40 {
        return false;
    }
    // Strong palette-bank concentration: top 3 banks >= 85% (random = 18.75%)
    pal_counts.sort_unstable();
    let top3 = pal_counts[15] + pal_counts[14] + pal_counts[13];
    if top3 * 100 < count * 85 {
        return false;
    }
    // Coherent 2D tile-index progression on non-trivial pairs (excluding 0x0000/0xFFFF runs)
    if non_trivial_pairs < 48
        || coherent_pairs * 100 < non_trivial_pairs * 48
        || step1_or_same * 100 < non_trivial_pairs * 38
    {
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
    if total_blocks < 2 || valid_blocks * 100 < total_blocks * 80 {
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
    let mut pos = (start.saturating_add(3)) & !3;
    if pos >= end || end - pos < MIN_TILEMAP_BYTES {
        return Vec::new();
    }

    let mut out = Vec::new();
    while pos + MIN_TILEMAP_BYTES <= end {
        if rom[pos..pos + 4].iter().all(|&b| b == 0xFF) {
            pos += 4;
            continue;
        }
        if !block_passes_tilemap(&rom[pos..pos + TILEMAP_BLOCK_BYTES], effective_len) {
            pos += TILEMAP_SCAN_STEP;
            continue;
        }

        let (snapped_start, _) = trim_gfx_padding(&rom[pos..pos + TILEMAP_BLOCK_BYTES], pos, 4);
        let run_start = if snapped_start > pos
            && snapped_start + TILEMAP_BLOCK_BYTES <= end
            && block_passes_tilemap(
                &rom[snapped_start..snapped_start + TILEMAP_BLOCK_BYTES],
                effective_len,
            ) {
            snapped_start
        } else {
            pos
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

        let (trim_start, trim_end) = trim_gfx_padding(&rom[run_start..run_end], run_start, 4);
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
                pos = (run_end.saturating_add(3)) & !3;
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
    vert_byte_match_s8_nz: f64,
    vert_byte_match_s240_nz: f64,
    vert_byte_match_s4_nz: f64,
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
    let mut vb8_nz_total = 0usize;
    let mut vb8_nz_match = 0usize;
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

    // Mode-4 bitmap vertical stride (240 bytes/row)
    let mut vb240_nz_total = 0usize;
    let mut vb240_nz_match = 0usize;
    if sample.len() >= 480 {
        for i in 0..(sample.len() - 240) {
            let a = sample[i];
            let b = sample[i + 240];
            if a != 0 || b != 0 {
                vb240_nz_total += 1;
                if a == b {
                    vb240_nz_match += 1;
                }
            }
        }
    }

    // 4bpp stride-4 comparison to disambiguate 8bpp from 4bpp
    let mut vb4_nz_total = 0usize;
    let mut vb4_nz_match = 0usize;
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
        vert_byte_match_s8_nz: if vb8_nz_total > 0 {
            vb8_nz_match as f64 / vb8_nz_total as f64
        } else {
            0.0
        },
        vert_byte_match_s240_nz: if vb240_nz_total > 0 {
            vb240_nz_match as f64 / vb240_nz_total as f64
        } else {
            0.0
        },
        vert_byte_match_s4_nz: if vb4_nz_total > 0 {
            vb4_nz_match as f64 / vb4_nz_total as f64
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

    let s = compute_8bpp_block_stats(blk);
    if s.total_bytes == 0 || s.distinct_bytes < 10 || s.non_zero_bytes * 10 < s.total_bytes {
        return None;
    }
    if !(1.00..=6.50).contains(&s.entropy) {
        return None;
    }

    // Case A: GBA Mode-4 linear 240x160 8bpp bitmap (240B vertical stride beats 8B tile stride)
    let is_mode4 = s.horiz_byte_match_nz >= 0.30
        && s.vert_byte_match_s240_nz >= 0.26
        && s.vert_byte_match_s240_nz > s.vert_byte_match_s8_nz + 0.10
        && s.horiz_byte_match_nz > s.horiz_nib_match_nz + 0.06;

    if is_mode4 {
        return Some(Tiles8bppLayout::Mode4Bitmap);
    }

    // Case B: 8bpp 8x8 tiled graphics (strong 8-byte row-to-row & horizontal byte match)
    let is_tiled_8bpp = s.horiz_byte_match_nz >= 0.24
        && s.vert_byte_match_s8_nz >= 0.24
        && (s.vert_byte_match_s8_nz > s.vert_byte_match_s4_nz + 0.03
            || s.horiz_byte_match_nz > s.horiz_nib_match_nz + 0.06);

    if is_tiled_8bpp {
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
    if !(1.00..=6.50).contains(&overall_h) {
        return Err(format!("8bpp tileset bank entropy {overall_h:.2} out of range"));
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
    if total_blocks < 4 || valid_blocks * 100 < total_blocks * 80 {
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
    let mut pos = (start.saturating_add(63)) & !63;
    if pos >= end || end - pos < MIN_TILES_8BPP_BYTES {
        return Vec::new();
    }

    let mut out = Vec::new();
    while pos + MIN_TILES_8BPP_BYTES <= end {
        if rom[pos..pos + 64].iter().all(|&b| b == 0xFF) {
            pos += 64;
            continue;
        }
        if classify_8bpp_block(&rom[pos..pos + TILES_8BPP_BLOCK_BYTES], effective_len).is_none() {
            pos += TILES_8BPP_SCAN_STEP;
            continue;
        }

        let (snapped_start, _) =
            trim_gfx_padding(&rom[pos..pos + TILES_8BPP_BLOCK_BYTES], pos, 64);
        let run_start = if snapped_start > pos
            && snapped_start + TILES_8BPP_BLOCK_BYTES <= end
            && classify_8bpp_block(
                &rom[snapped_start..snapped_start + TILES_8BPP_BLOCK_BYTES],
                effective_len,
            )
            .is_some()
        {
            snapped_start
        } else {
            pos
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
                pos = (run_end.saturating_add(63)) & !63;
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
}
