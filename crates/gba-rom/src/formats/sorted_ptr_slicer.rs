//! Sorted-Target Non-Monotonic & Struct/Literal-Pool `0x08xxxxxx` Pointer Span Slicer.
//!
//! Recovers pointer-referenced typed assets missed by monotonic pointer-table
//! scanners (`ptr_typed_bank`), including:
//! - Non-monotonic pointer tables (entries out of ROM order),
//! - Struct descriptor arrays (`(ptr, size, w, h, flags)` / `(tiles, map, pal)`), and
//! - ARM/Thumb code literal pools (`LDR rD, [pc, #imm]`).
//!
//! # Algorithm
//! 1. Harvest valid 4-byte-aligned non-code `0x08xxxxxx` Wait State 0 ROM pointers
//!    from (a) ARM/Thumb code literal pools & existing `rom.pointer-table` extents,
//!    and (b) 4-byte-aligned clusters (`>= 3` valid ROM pointers within a 64-byte
//!    window, `>= 2` distinct targets, rejecting uniform-byte fills).
//! 2. Reject Thumb odd-bit code pointers (`addr | 1`) and targets beginning with
//!    ARM/Thumb function prologues (`PUSH {..,lr}`, `STMFD sp!`, `BX lr`, `POP {..,pc}`).
//! 3. Sort & deduplicate all unique targets `T_0 < T_1 < ... < T_k`. For each target
//!    `T_i` falling inside an unclaimed ROM gap `[gap_start, gap_end)`, form the
//!    deterministic candidate span `[T_i, min(T_{i+1}, gap_end, T_i + 256 KiB))`
//!    (trimming trailing `0x00`/`0xFF` alignment padding `>= 16 B`).
//! 4. Classify each span ONLY when it passes one of seven strict, zero-FP structural
//!    validators with full-span ARM/Thumb code rejection (never emitting `asset_opaque`):
//!    - `text.gba-string-pool` (`>= 32 B`, NUL-terminated ASCII / JIS X 0208 Shift-JIS)
//!    - `gfx.gba-tiles-8bpp` (`>= 128 B`, `% 64 == 0`, 2D 8×8 8bpp tile autocorrelation)
//!    - `gfx.gba-tiles-4bpp` (`>= 64 B`, `% 32 == 0`, 2D 8×8 4bpp tile autocorrelation)
//!    - `gfx.gba-tilemap` (`>= 64 B`, `% 2 == 0`, 10-bit BG screenblock coherence)
//!    - `gfx.gba-font-1bpp` (`>= 256 B`, `% 8 == 0`, 1bpp bitmap glyph density & row periodicity)
//!    - `audio.gba-pcm8` (`>= 512 B`, smooth 8-bit signed/unsigned PCM waveform)
//!    - `rom.data-table` (`>= 128 B`, `% 4 == 0`, fixed-stride coprime entropy drop)

#![forbid(unsafe_code)]

use std::collections::HashSet;

use formatkit_core::text::{
    is_halfwidth_katakana, is_jis0208_lead, is_shift_jis_trail, shift_jis_to_ku_ten,
};
use formatkit_layout::RuntimeFixedRecords;
use serde::{Deserialize, Serialize};

use crate::{HEADER_SIZE, MAX_ROM_SIZE, ROM_BUS_BASE};

use super::contiguous_gfx_banks::{block_passes_bitmap_rgb555, validate_bitmap_rgb555_slice};
use super::contiguous_typed_banks::{region_has_code_signature, window_has_code_signature};
use super::ptr_typed_bank::{
    looks_like_arm_or_thumb_code, passes_sibling_consensus, shannon_entropy,
    validate_data_table_slice, validate_pcm8_slice, validate_string_pool_slice,
    validate_tilemap_slice, validate_tiles_4bpp_slice, validate_tiles_8bpp_slice,
};
use super::{
    FORMAT_ID_AUDIO_PCM8, FORMAT_ID_GFX_BITMAP_RGB555, FORMAT_ID_GFX_FONT_1BPP,
    FORMAT_ID_GFX_PALETTE, FORMAT_ID_GFX_TILEMAP, FORMAT_ID_GFX_TILES_4BPP,
    FORMAT_ID_GFX_TILES_8BPP, FORMAT_ID_ROM_DATA_TABLE, FORMAT_ID_TEXT_STRING_POOL,
};

/// Maximum candidate span length bounded by sorted targets (`256 KiB`).
pub const MAX_SORTED_PTR_SPAN_BYTES: usize = 256 * 1024;
/// Minimum trailing `0x00`/`0xFF` alignment pad run length to trim (`16` bytes).
const MIN_TRAILING_PAD_RUN: usize = 16;
/// Sliding window size (in 4-byte words) for pointer-cluster harvesting (`32` words = `128 B`).
const PTR_CLUSTER_WINDOW_WORDS: usize = 32;
/// Minimum valid ROM pointers in a 64-byte window to qualify as a pointer cluster.
const MIN_CLUSTER_PTRS: usize = 3;
/// Block size for precomputing ARM/Thumb code regions when harvesting literal pools.
const CODE_BLOCK_BYTES: usize = 512;

/// Minimum byte length for a `gfx.gba-font-1bpp` span (`256` bytes = 32 8×8 glyphs).
pub const MIN_FONT_1BPP_BYTES: usize = 256;
/// Maximum byte length for a `gfx.gba-font-1bpp` span (`128 KiB`).
pub const MAX_FONT_1BPP_BYTES: usize = 128 * 1024;
/// Maximum byte length for a `gfx.gba-tilemap` span (`64 KiB`).
pub const MAX_TILEMAP_SPAN_BYTES: usize = 64 * 1024;
/// Minimum byte length for a `text.gba-string-pool` span (`32` bytes).
pub const MIN_STRING_POOL_SPAN_BYTES: usize = 32;
/// Minimum byte length for an `audio.gba-pcm8` span (`512` bytes).
pub const MIN_PCM8_SPAN_BYTES: usize = 512;
/// Minimum byte length for a `rom.data-table` span (`128` bytes).
pub const MIN_DATA_TABLE_SPAN_BYTES: usize = 128;

/// Candidate even strides tested for pointer-referenced `rom.data-table` spans.
const DATA_TABLE_STRIDES: &[usize] = &[
    4, 6, 8, 10, 12, 14, 16, 20, 24, 28, 32, 36, 40, 44, 48, 56, 64, 72, 80, 96, 128,
];

/// Typed asset classification produced by the sorted-target pointer span slicer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum SortedPtrSpanKind {
    /// NUL-terminated printable ASCII or Shift-JIS string pool (`text.gba-string-pool`).
    StringPool,
    /// 8bpp 8×8 GBA tile data (`gfx.gba-tiles-8bpp`).
    Tiles8bpp,
    /// 4bpp 8×8 GBA tile data (`gfx.gba-tiles-4bpp`).
    Tiles4bpp,
    /// GBA BG screenblock tilemap (`gfx.gba-tilemap`).
    Tilemap,
    /// 15-bit RGB555 direct-color bitmap (`gfx.gba-bitmap-rgb555`).
    BitmapRgb555,
    /// 15-bit BGR555 GBA palette bank (`gfx.gba-palette`).
    Palette,
    /// 1bpp bitmap font glyph bank (`gfx.gba-font-1bpp`).
    Font1bpp,
    /// Smooth 8-bit signed/unsigned PCM waveform (`audio.gba-pcm8`).
    Pcm8,
    /// Fixed-stride structured data record table (`rom.data-table`).
    DataTable,
}

impl SortedPtrSpanKind {
    /// Canonical `formatkit.asset-map.v1` format identifier.
    #[must_use]
    pub const fn format_id(self) -> &'static str {
        match self {
            Self::StringPool => FORMAT_ID_TEXT_STRING_POOL,
            Self::Tiles8bpp => FORMAT_ID_GFX_TILES_8BPP,
            Self::Tiles4bpp => FORMAT_ID_GFX_TILES_4BPP,
            Self::Tilemap => FORMAT_ID_GFX_TILEMAP,
            Self::BitmapRgb555 => FORMAT_ID_GFX_BITMAP_RGB555,
            Self::Palette => FORMAT_ID_GFX_PALETTE,
            Self::Font1bpp => FORMAT_ID_GFX_FONT_1BPP,
            Self::Pcm8 => FORMAT_ID_AUDIO_PCM8,
            Self::DataTable => FORMAT_ID_ROM_DATA_TABLE,
        }
    }

    /// Short ID prefix used in generated asset map entry identifiers.
    #[must_use]
    pub const fn id_prefix(self) -> &'static str {
        match self {
            Self::StringPool => "sptr_strings",
            Self::Tiles8bpp => "sptr_tiles8",
            Self::Tiles4bpp => "sptr_tiles4",
            Self::Tilemap => "sptr_tilemap",
            Self::BitmapRgb555 => "sptr_bmp555",
            Self::Palette => "sptr_pal",
            Self::Font1bpp => "sptr_font1bpp",
            Self::Pcm8 => "sptr_pcm8",
            Self::DataTable => "sptr_datatable",
        }
    }
}

/// A validated, sorted-pointer-bounded typed asset span `[offset .. offset + size)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SortedPtrSpan {
    /// Classified asset format kind.
    pub kind: SortedPtrSpanKind,
    /// 4-byte-aligned ROM start offset (`T_i`).
    pub offset: usize,
    /// Exact validated byte length (`bound_i - T_i`).
    pub size: usize,
}

impl SortedPtrSpan {
    /// Canonical `formatkit.asset-map.v1` format identifier.
    #[must_use]
    pub const fn format_id(&self) -> &'static str {
        self.kind.format_id()
    }
}

// -----------------------------------------------------------------------------
// Step 1: Valid 4-byte-aligned `0x08xxxxxx` pointer harvesting & prologue filter
// -----------------------------------------------------------------------------

#[inline]
fn decode_aligned4_data_ptr(raw_bytes: [u8; 4], effective_len: usize) -> Option<usize> {
    // Reject uniform-byte fills such as 0x08080808.
    if raw_bytes[0] == raw_bytes[1]
        && raw_bytes[1] == raw_bytes[2]
        && raw_bytes[2] == raw_bytes[3]
    {
        return None;
    }
    let raw = u32::from_le_bytes(raw_bytes);
    let min_bus = ROM_BUS_BASE.checked_add(HEADER_SIZE as u32)?;
    if raw < min_bus {
        return None;
    }
    let off = (raw - ROM_BUS_BASE) as usize;
    // Reject Thumb odd-bit code pointers (`addr | 1`) and 2-byte-only targets (Thumb code).
    if off < effective_len && (off & 3) == 0 {
        Some(off)
    } else {
        None
    }
}

#[inline]
fn is_valid_thumb_push_pop_rlist(lo: u8) -> bool {
    matches!(
        lo,
        0x00 | 0x01 | 0x02 | 0x03 | 0x04 | 0x06 | 0x07 | 0x08 | 0x0C | 0x0E | 0x0F | 0x10 | 0x18
            | 0x1C | 0x1E | 0x1F | 0x30 | 0x38 | 0x3C | 0x3E | 0x3F | 0x70 | 0x78 | 0x7C | 0x7E
            | 0x7F | 0xF0 | 0xF8 | 0xFC | 0xFE | 0xFF
    )
}

/// Returns `true` if the bytes at `target` begin with an ARM32 or Thumb16 function
/// prologue or return instruction (`PUSH {..,lr}`, `STMFD sp!`, `BX lr`, `POP {..,pc}`).
#[must_use]
pub fn target_has_code_prologue(rom: &[u8], target: usize) -> bool {
    let Some(head) = rom.get(target..target.saturating_add(4).min(rom.len())) else {
        return true;
    };
    if head.len() >= 2 {
        let hw = u16::from_le_bytes([head[0], head[1]]);
        let lo = (hw & 0xFF) as u8;
        // Thumb PUSH {.., lr} (0xB5xx), PUSH {..} (0xB4xx), POP {.., pc} (0xBDxx), BX lr (0x4770)
        if ((hw & 0xFF00) == 0xB500 || (hw & 0xFF00) == 0xB400 || (hw & 0xFF00) == 0xBD00)
            && is_valid_thumb_push_pop_rlist(lo)
        {
            return true;
        }
        if hw == 0x4770 {
            return true;
        }
    }
    if head.len() == 4 {
        let uniform = head[0] == head[1] && head[1] == head[2] && head[2] == head[3];
        if !uniform {
            let w = u32::from_le_bytes([head[0], head[1], head[2], head[3]]);
            let top16 = w >> 16;
            if top16 == 0xE92D // STMFD sp!, ...
                || top16 == 0xE8BD // LDMFD sp!, ...
                || w == 0xE12F_FF1E // BX lr
                || w == 0xE1A0_F00E // MOV pc, lr
            {
                return true;
            }
        }
    }
    false
}

/// Harvest all unique, sorted, 4-byte-aligned non-code `0x08xxxxxx` target ROM offsets
/// from:
/// 1. Existing `rom.pointer-table` ranges (if provided),
/// 2. ARM/Thumb code literal pools (`LDR rD, [pc, #imm]` inside detected code blocks), and
/// 3. 4-byte-aligned pointer clusters (`>= 3` valid ROM pointers within a 64-byte window).
#[must_use]
pub fn harvest_sorted_rom_targets(
    rom: &[u8],
    pointer_table_ranges: &[(usize, usize)],
) -> Vec<usize> {
    let effective_len = rom.len().min(MAX_ROM_SIZE);
    if effective_len <= HEADER_SIZE + 16 {
        return Vec::new();
    }

    let mut targets: Vec<usize> = Vec::new();

    // Source 1: Existing `rom.pointer-table` entries.
    for &(ts, te) in pointer_table_ranges {
        let s = ts.max(HEADER_SIZE) & !3;
        let e = te.min(effective_len) & !3;
        if s >= e {
            continue;
        }
        for chunk in rom[s..e].as_chunks::<4>().0 {
            if let Some(off) = decode_aligned4_data_ptr(*chunk, effective_len) {
                targets.push(off);
            }
        }
    }

    // Source 2: 4-byte-aligned pointer clusters (>= 3 valid ROM pointers in 128-byte window).
    let scan_start = HEADER_SIZE;
    let scan_end = effective_len & !3;
    let words = rom[scan_start..scan_end].as_chunks::<4>().0;
    let mut ring: [Option<usize>; PTR_CLUSTER_WINDOW_WORDS] = [None; PTR_CLUSTER_WINDOW_WORDS];
    let mut ring_count = 0usize;
    let mut emitted_up_to = 0usize;
    let mut last_ptr_idx: Option<(usize, usize)> = None;

    for (wi, &chunk) in words.iter().enumerate() {
        let slot = wi % PTR_CLUSTER_WINDOW_WORDS;
        if ring[slot].is_some() {
            ring_count -= 1;
        }
        let decoded = decode_aligned4_data_ptr(chunk, effective_len);
        ring[slot] = decoded;
        if let Some(t) = decoded {
            ring_count += 1;
            // 2-pointer struct pair within 32 bytes (8 words) on 4-byte alignment
            if let Some((prev_wi, prev_t)) = last_ptr_idx {
                if wi - prev_wi <= 8 && prev_t != t {
                    targets.push(prev_t);
                    targets.push(t);
                }
            }
            last_ptr_idx = Some((wi, t));
        }

        if ring_count >= MIN_CLUSTER_PTRS {
            // Require at least 2 distinct targets in the window to reject repeating constants.
            let mut first_t: Option<usize> = None;
            let mut distinct_two = false;
            for t in ring.iter().flatten() {
                match first_t {
                    None => first_t = Some(*t),
                    Some(prev) if prev != *t => {
                        distinct_two = true;
                        break;
                    }
                    _ => {}
                }
            }
            if distinct_two {
                let win_start = wi.saturating_add(1).saturating_sub(PTR_CLUSTER_WINDOW_WORDS);
                let emit_from = win_start.max(emitted_up_to);
                for j in emit_from..=wi {
                    if let Some(t) = ring[j % PTR_CLUSTER_WINDOW_WORDS] {
                        targets.push(t);
                    }
                }
                emitted_up_to = wi + 1;
            }
        }
    }

    // Source 3: ARM/Thumb code literal pools (`LDR rD, [pc, #imm]`).
    let num_blocks = effective_len.div_ceil(CODE_BLOCK_BYTES);
    let mut is_code_block = vec![false; num_blocks];
    for (bi, flag) in is_code_block.iter_mut().enumerate() {
        let bs = (bi * CODE_BLOCK_BYTES).max(HEADER_SIZE);
        let be = ((bi + 1) * CODE_BLOCK_BYTES).min(effective_len);
        if be > bs + 16 && window_has_code_signature(&rom[bs..be]) {
            *flag = true;
        }
    }

    for (bi, &is_code) in is_code_block.iter().enumerate() {
        if !is_code {
            continue;
        }
        let bs = (bi * CODE_BLOCK_BYTES).max(HEADER_SIZE) & !1;
        let be = ((bi + 1) * CODE_BLOCK_BYTES).min(effective_len) & !1;
        if be <= bs + 2 {
            continue;
        }

        // Thumb `LDR rD, [pc, #imm8*4]` (0x4800..0x4FFF)
        let mut pos = bs;
        while pos + 2 <= be {
            let hw = u16::from_le_bytes([rom[pos], rom[pos + 1]]);
            if (hw & 0xF800) == 0x4800 {
                let pool_off = ((pos + 4) & !3) + usize::from(hw & 0xFF) * 4;
                if pool_off + 4 <= effective_len {
                    let bytes = [
                        rom[pool_off],
                        rom[pool_off + 1],
                        rom[pool_off + 2],
                        rom[pool_off + 3],
                    ];
                    if let Some(t) = decode_aligned4_data_ptr(bytes, effective_len) {
                        targets.push(t);
                    }
                }
            }
            pos += 2;
        }

        // ARM `LDR rD, [pc, #+/-imm12]` (cond=0xE: 0xE51Fxxxx / 0xE59Fxxxx)
        let mut apos = (bs + 3) & !3;
        while apos + 4 <= be {
            let w = u32::from_le_bytes([rom[apos], rom[apos + 1], rom[apos + 2], rom[apos + 3]]);
            if (w & 0xFF7F_0000) == 0xE51F_0000 {
                let imm = (w & 0x0FFF) as usize;
                let u_bit = (w & 0x0080_0000) != 0;
                let pool_opt = if u_bit {
                    apos.checked_add(8).and_then(|v| v.checked_add(imm))
                } else {
                    apos.checked_add(8).and_then(|v| v.checked_sub(imm))
                };
                if let Some(pool_off) = pool_opt {
                    if (pool_off & 3) == 0 && pool_off + 4 <= effective_len {
                        let bytes = [
                            rom[pool_off],
                            rom[pool_off + 1],
                            rom[pool_off + 2],
                            rom[pool_off + 3],
                        ];
                        if let Some(t) = decode_aligned4_data_ptr(bytes, effective_len) {
                            targets.push(t);
                        }
                    }
                }
            }
            apos += 4;
        }
    }

    targets.sort_unstable();
    targets.dedup();
    targets.retain(|&t| !target_has_code_prologue(rom, t));
    targets
}

// -----------------------------------------------------------------------------
// Shared guards (padding, ASCII, pointer-array, strict code rejection)
// -----------------------------------------------------------------------------

#[must_use]
fn is_constant_or_padding(slice: &[u8]) -> bool {
    if slice.is_empty() {
        return true;
    }
    let b0 = slice[0];
    if slice.iter().all(|&b| b == b0) {
        return true;
    }
    if slice.len() >= 4 && slice.len().is_multiple_of(2) {
        let p0 = [slice[0], slice[1]];
        if slice.as_chunks::<2>().0.iter().all(|&c| c == p0) {
            return true;
        }
    }
    if slice.len() >= 8 && slice.len().is_multiple_of(4) {
        let w0 = [slice[0], slice[1], slice[2], slice[3]];
        if slice.as_chunks::<4>().0.iter().all(|&c| c == w0) {
            return true;
        }
    }
    false
}

#[inline]
fn is_allowed_ascii_byte(b: u8) -> bool {
    (0x20..=0x7E).contains(&b) || b == b'\n' || b == b'\r' || b == b'\t'
}

fn is_mostly_ascii(slice: &[u8]) -> bool {
    if slice.len() < 16 {
        return false;
    }
    let sample = &slice[..slice.len().min(2048)];
    let mut printable_non_nul = 0usize;
    let mut nul_count = 0usize;
    let mut letters = 0usize;
    let mut spaces = 0usize;
    let mut repeated_non_space = 0usize;
    for (i, &b) in sample.iter().enumerate() {
        if b == 0 {
            nul_count += 1;
        } else if is_allowed_ascii_byte(b) {
            printable_non_nul += 1;
            if b.is_ascii_alphabetic() {
                letters += 1;
            }
            if b == b' ' {
                spaces += 1;
            } else if i > 0 && sample[i - 1] == b {
                repeated_non_space += 1;
            }
        }
    }
    nul_count * 100 < sample.len() * 20
        && printable_non_nul * 100 >= sample.len() * 75
        && letters * 100 >= sample.len() * 25
        && (spaces > 0 || repeated_non_space * 100 < sample.len() * 35)
}

fn looks_like_pointer_array(slice: &[u8]) -> bool {
    if slice.len() < 16 {
        return false;
    }
    let sample = &slice[..slice.len().min(2048)];
    for phase in [0usize, 2] {
        if sample.len() < phase + 16 {
            continue;
        }
        let words = sample[phase..].as_chunks::<4>().0;
        if words.len() < 4 {
            continue;
        }
        let mut ptr_hits = 0usize;
        for &chunk in words {
            let w = u32::from_le_bytes(chunk);
            if (0x0800_00C0..0x0A00_0000).contains(&w) {
                ptr_hits += 1;
            }
        }
        if ptr_hits * 100 >= words.len() * 25 {
            return true;
        }
    }
    false
}

/// Strict ARM32/Thumb16 code rejection for structured spans (tiles, tilemaps,
/// fonts, strings, data tables). Rejects any function prologue/epilogue, BL
/// clusters, ARM AL-condition clusters, and Thumb switch-case jump tables.
fn span_has_code_signature(slice: &[u8]) -> bool {
    if region_has_code_signature(slice) {
        return true;
    }
    let hws = slice.as_chunks::<2>().0;
    if hws.len() < 8 {
        return false;
    }
    let mut push_lr = 0usize;
    let mut pop_pc = 0usize;
    let mut bx_lr = 0usize;
    let mut bl_pairs = 0usize;
    for i in 0..hws.len() {
        let hw = u16::from_le_bytes(hws[i]);
        let lo = (hw & 0xFF) as u8;
        if (hw & 0xFF00) == 0xB500 && is_valid_thumb_push_pop_rlist(lo) {
            push_lr += 1;
        } else if (hw & 0xFF00) == 0xBD00 && is_valid_thumb_push_pop_rlist(lo) {
            pop_pc += 1;
        } else if hw == 0x4770 {
            bx_lr += 1;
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
    if push_lr >= 1 || pop_pc >= 1 || (bx_lr >= 1 && bl_pairs >= 1) || bl_pairs >= 3 {
        return true;
    }

    // Explicit ARM32 function prologue/epilogue/return & switch-table dispatch check
    // at BOTH 4-byte phase 0 and phase 2 (catches 2-byte-shifted ARM32 code too),
    // plus localized 16-word (64 B) ARM AL-condition stub detection.
    for phase in [0usize, 2] {
        if slice.len() < phase + 16 {
            continue;
        }
        let words = slice[phase..].as_chunks::<4>().0;
        for &wb in words {
            if wb[0] == wb[1] && wb[1] == wb[2] && wb[2] == wb[3] {
                continue;
            }
            let w = u32::from_le_bytes(wb);
            if (w & 0xFFFF_4000) == 0xE92D_4000 // STMFD sp!, {..., lr}
                || (w & 0xFFFF_8000) == 0xE8BD_8000 // LDMFD sp!, {..., pc}
                || (w & 0xFFFF_FFF0) == 0xE12F_FF10 // BX r0..r14 (__call_via_rN / BX lr)
                || (w & 0x0FFF_FF00) == 0x079F_F100 // LDRxx pc, [pc, rX, lsl #2] switch dispatch
            {
                return true;
            }
        }
    }
    let words = slice.as_chunks::<4>().0;
    if words.len() >= 8 {
        let win_w = 16usize.min(words.len());
        let step_w = 8usize;
        let mut ws = 0usize;
        while ws < words.len() {
            let we = (ws + win_w).min(words.len());
            let wslice = &words[ws..we];
            if wslice.len() >= 8 {
                let mut al_cond = 0usize;
                let mut arm_strong = 0usize;
                for &wb in wslice {
                    if wb[0] == wb[1] && wb[1] == wb[2] && wb[2] == wb[3] {
                        continue;
                    }
                    let w = u32::from_le_bytes(wb);
                    if (w >> 28) == 0xE {
                        al_cond += 1;
                        let top8 = w >> 24;
                        if w == 0xE1A0_F00E
                            || top8 == 0xEA
                            || top8 == 0xEB
                            || (w & 0xFF7F_0000) == 0xE51F_0000
                        {
                            arm_strong += 1;
                        }
                    }
                }
                if (arm_strong >= 1 && al_cond * 100 >= wslice.len() * 50)
                    || al_cond * 100 >= wslice.len() * 75
                {
                    return true;
                }
            }
            if we == words.len() {
                break;
            }
            ws += step_w;
        }
    }

    // Consecutive Thumb `LDR rD, [pc, #imm]` run (>= 3 in a row = unrolled Thumb code loop).
    let mut consec_pc_ldr = 0usize;
    for &hb in hws {
        let hw = u16::from_le_bytes(hb);
        if (hw & 0xF800) == 0x4800 {
            consec_pc_ldr += 1;
            if consec_pc_ldr >= 3 {
                return true;
            }
        } else {
            consec_pc_ldr = 0;
        }
    }

    // Localized 256-byte window check for Thumb switch-case / literal-load blocks.
    let win_hws = 128usize;
    let step_hws = 64usize;
    let mut start = 0usize;
    while start < hws.len() {
        let end = (start + win_hws).min(hws.len());
        let mut uncond_b = 0usize;
        let mut pc_ldr = 0usize;
        let mut thumb_ctrl = 0usize;
        for &hb in &hws[start..end] {
            let hw = u16::from_le_bytes(hb);
            if (hw & 0xF800) == 0xE000 && hw != 0xE000 && hw != 0xE7FF {
                uncond_b += 1;
            } else if (hw & 0xF800) == 0x4800 {
                pc_ldr += 1;
            } else if (hw & 0xF000) == 0xD000
                || (hw & 0xE000) == 0x2000
                || (hw & 0xF800) == 0x6000
            {
                thumb_ctrl += 1;
            }
        }
        if uncond_b >= 10 || (pc_ldr >= 6 && thumb_ctrl >= 6) {
            return true;
        }
        if end == hws.len() {
            break;
        }
        start += step_hws;
    }

    // Unrolled Thumb load/store loop check (e.g., repeated LDRB/LDRH/STRH + ADD/LSL sequences
    // with no PUSH/POP inside the loop body).
    if hws.len() >= 24 {
        let mut ldr_str_bh = 0usize;
        let mut ldrb_cnt = 0usize;
        let mut ldrh_cnt = 0usize;
        let mut strh_cnt = 0usize;
        let mut alu_cnt = 0usize;
        for &hb in hws {
            let hw = u16::from_le_bytes(hb);
            let top4 = hw >> 12;
            if top4 == 0x7 || top4 == 0x8 {
                ldr_str_bh += 1;
                match hw >> 11 {
                    0x0F => ldrb_cnt += 1, // LDRB rD, [rN, #imm] (0x7800..0x7FFF)
                    0x10 => strh_cnt += 1, // STRH rD, [rN, #imm] (0x8000..0x87FF)
                    0x11 => ldrh_cnt += 1, // LDRH rD, [rN, #imm] (0x8800..0x8FFF)
                    _ => {}
                }
            } else if (hw & 0xF800) == 0x1800
                || (hw & 0xE000) == 0x2000
                || (hw & 0xF800) == 0x0000
            {
                alu_cnt += 1;
            }
        }
        let distinct_classes = usize::from(ldrb_cnt * 100 >= hws.len() * 8)
            + usize::from(ldrh_cnt * 100 >= hws.len() * 8)
            + usize::from(strh_cnt * 100 >= hws.len() * 8);
        if ldr_str_bh * 100 >= hws.len() * 35
            && distinct_classes >= 2
            && alu_cnt * 100 >= hws.len() * 25
        {
            return true;
        }
    }

    // Small-span ARM check (< 64 B) where `window_has_code_signature` needs >= 16 words.
    let words = slice.as_chunks::<4>().0;
    if words.len() >= 4 && words.len() < 16 {
        let mut al_cond = 0usize;
        let mut arm_strong = 0usize;
        for &wb in words {
            if wb[0] == wb[1] && wb[1] == wb[2] && wb[2] == wb[3] {
                continue;
            }
            let w = u32::from_le_bytes(wb);
            if (w >> 28) == 0xE {
                al_cond += 1;
                let top16 = w >> 16;
                let top8 = w >> 24;
                if top16 == 0xE92D
                    || top16 == 0xE8BD
                    || w == 0xE12F_FF1E
                    || w == 0xE1A0_F00E
                    || top8 == 0xEA
                    || top8 == 0xEB
                    || (w & 0xFF7F_0000) == 0xE51F_0000
                {
                    arm_strong += 1;
                }
            }
        }
        if arm_strong >= 1 && al_cond * 100 >= words.len() * 40 {
            return true;
        }
        if al_cond * 100 >= words.len() * 75 {
            return true;
        }
    }

    false
}

/// Strict ARM32/Thumb16 code rejection for raw graphics spans (tiles, tilemaps,
/// RGB555 bitmaps, palettes), while avoiding false ARM32 AL-cond rejections on
/// Palette-14 (`0xE0xx`) tilemaps and `0xE0..0xEF` 8bpp tilesets.
fn gfx_span_has_code_signature(slice: &[u8]) -> bool {
    if region_has_code_signature(slice) {
        return true;
    }
    for phase in [0usize, 2] {
        if slice.len() < phase + 16 {
            continue;
        }
        let words = slice[phase..].as_chunks::<4>().0;
        for &wb in words {
            if wb[0] == wb[1] && wb[1] == wb[2] && wb[2] == wb[3] {
                continue;
            }
            let w = u32::from_le_bytes(wb);
            if (w & 0xFFFF_4000) == 0xE92D_4000
                || (w & 0xFFFF_8000) == 0xE8BD_8000
                || (w & 0xFFFF_FFF0) == 0xE12F_FF10
                || (w & 0x0FFF_FF00) == 0x079F_F100
            {
                return true;
            }
        }
    }
    let words = slice.as_chunks::<4>().0;
    // Localized 16-word (64 B) ARM32 AL-condition stub detection (requires strong ARM opcodes
    // so Palette-14 tilemaps / 0xE0..0xEF 8bpp tilesets are never falsely rejected).
    if words.len() >= 8 {
        let win_w = 16usize.min(words.len());
        let step_w = 8usize;
        let mut ws = 0usize;
        while ws < words.len() {
            let we = (ws + win_w).min(words.len());
            let wslice = &words[ws..we];
            if wslice.len() >= 8 {
                let mut al_cond = 0usize;
                let mut arm_strong = 0usize;
                for &wb in wslice {
                    if wb[0] == wb[1] && wb[1] == wb[2] && wb[2] == wb[3] {
                        continue;
                    }
                    let w = u32::from_le_bytes(wb);
                    if (w >> 28) == 0xE {
                        al_cond += 1;
                        let top8 = w >> 24;
                        let top16 = w >> 16;
                        if w == 0xE1A0_F00E
                            || top8 == 0xEA
                            || top8 == 0xEB
                            || (w & 0xFF7F_0000) == 0xE51F_0000
                            || top16 == 0xE3A0
                            || top16 == 0xE1A0
                            || top16 == 0xE590
                            || top16 == 0xE580
                        {
                            arm_strong += 1;
                        }
                    }
                }
                if arm_strong >= 2 && al_cond * 100 >= wslice.len() * 45 {
                    return true;
                }
            }
            if we == words.len() {
                break;
            }
            ws += step_w;
        }
    }
    // Check 512-byte sliding windows for Thumb function structure
    let win = 512usize;
    let mut pos = 0usize;
    while pos < slice.len() {
        let end = (pos + win).min(slice.len());
        let blk = &slice[pos..end];
        let hws = blk.as_chunks::<2>().0;
        if hws.len() >= 8 {
            let mut push_lr = 0usize;
            let mut pop_pc = 0usize;
            let mut bx_lr = 0usize;
            let mut bl_pairs = 0usize;
            let mut pc_ldr = 0usize;
            let mut thumb_ctrl = 0usize;
            let mut consec_pc_ldr = 0usize;
            for i in 0..hws.len() {
                let hw = u16::from_le_bytes(hws[i]);
                let lo = (hw & 0xFF) as u8;
                if (hw & 0xFF00) == 0xB500 && is_valid_thumb_push_pop_rlist(lo) {
                    push_lr += 1;
                } else if (hw & 0xFF00) == 0xBD00 && is_valid_thumb_push_pop_rlist(lo) {
                    pop_pc += 1;
                } else if hw == 0x4770 {
                    bx_lr += 1;
                }
                if (hw & 0xF800) == 0x4800 {
                    pc_ldr += 1;
                    consec_pc_ldr += 1;
                    if consec_pc_ldr >= 3 {
                        return true;
                    }
                } else {
                    consec_pc_ldr = 0;
                    if (hw & 0xF000) == 0xD000
                        || (hw & 0xE000) == 0x2000
                        || (hw & 0xF800) == 0x6000
                    {
                        thumb_ctrl += 1;
                    }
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
            if push_lr >= 1
                || pop_pc >= 1
                || (bx_lr >= 1 && bl_pairs >= 1)
                || bx_lr >= 2
                || bl_pairs >= 2
                || (pc_ldr >= 6 && thumb_ctrl >= 6)
            {
                return true;
            }
        }
        if end == slice.len() {
            break;
        }
        pos += win / 2;
    }
    false
}

/// Lightweight explicit-prologue code rejection for PCM8 spans (avoids false
/// positives on negative signed PCM8 bytes `0xE0..0xFF` while rejecting all
/// genuine ARM/Thumb function bodies).
fn pcm8_span_has_code_prologue(slice: &[u8]) -> bool {
    let mut pos = 0usize;
    while pos < slice.len() {
        let end = (pos + 512).min(slice.len());
        let blk = &slice[pos..end];
        let words = blk.as_chunks::<4>().0;
        let mut arm_pro_epi = 0usize;
        for &wb in words {
            let w = u32::from_le_bytes(wb);
            if (w & 0xFFFF_4000) == 0xE92D_4000
                || (w & 0xFFFF_8000) == 0xE8BD_8000
                || w == 0xE12F_FF1E
            {
                arm_pro_epi += 1;
            }
        }
        if arm_pro_epi >= 1 {
            return true;
        }
        let hws = blk.as_chunks::<2>().0;
        let mut push_lr = 0usize;
        let mut pop_pc = 0usize;
        let mut bx_lr = 0usize;
        for &hb in hws {
            let hw = u16::from_le_bytes(hb);
            let lo = (hw & 0xFF) as u8;
            if (hw & 0xFF00) == 0xB500 && is_valid_thumb_push_pop_rlist(lo) {
                push_lr += 1;
            } else if (hw & 0xFF00) == 0xBD00 && is_valid_thumb_push_pop_rlist(lo) {
                pop_pc += 1;
            } else if hw == 0x4770 {
                bx_lr += 1;
            }
        }
        if (push_lr >= 1 && (pop_pc >= 1 || bx_lr >= 1)) || (push_lr + pop_pc >= 2) {
            return true;
        }
        pos += 512;
    }
    false
}

// -----------------------------------------------------------------------------
// Validator 1: `text.gba-string-pool`
// -----------------------------------------------------------------------------

#[inline]
fn is_genuine_jis_x_0208(lead: u8, trail: u8) -> bool {
    shift_jis_to_ku_ten(lead, trail).is_some_and(|(ku, ten)| ku < 84 || (ku == 84 && ten <= 6))
}

fn check_sjis_bytes(content: &[u8]) -> (bool, usize) {
    let mut i = 0usize;
    let mut mb_bytes = 0usize;
    while i < content.len() {
        let b = content[i];
        if is_allowed_ascii_byte(b) || is_halfwidth_katakana(b) {
            i += 1;
        } else if is_jis0208_lead(b) {
            if i + 1 >= content.len() {
                return (false, 0);
            }
            let b2 = content[i + 1];
            if !is_shift_jis_trail(b2) {
                return (false, 0);
            }
            if is_genuine_jis_x_0208(b, b2) {
                mb_bytes += 2;
            }
            i += 2;
        } else {
            return (false, 0);
        }
    }
    (true, mb_bytes)
}

fn is_valid_string_pool_span(slice: &[u8]) -> bool {
    if slice.len() < MIN_STRING_POOL_SPAN_BYTES || *slice.last().unwrap_or(&1) != 0 {
        return false;
    }
    if span_has_code_signature(slice) {
        return false;
    }

    let mut pos = 0usize;
    let mut valid_strings = 0usize;
    let mut valid_content_bytes = 0usize;
    let mut max_string_len = 0usize;
    let mut nul_bytes = 0usize;

    while pos < slice.len() {
        if slice[pos] == 0 {
            let nul_start = pos;
            while pos < slice.len() && slice[pos] == 0 {
                pos += 1;
            }
            let run = pos - nul_start;
            nul_bytes += run;
            // Allow up to 4 alignment NULs between strings or at the end.
            if run > 4 {
                return false;
            }
            continue;
        }
        let s_start = pos;
        while pos < slice.len() && slice[pos] != 0 {
            pos += 1;
        }
        if pos >= slice.len() {
            return false;
        }
        let content = &slice[s_start..pos];
        if content.len() > 4096 {
            return false;
        }
        let all_ascii = content.iter().all(|&b| is_allowed_ascii_byte(b));
        if all_ascii {
            let letters = content.iter().filter(|b| b.is_ascii_alphabetic()).count();
            let alnum_space = content
                .iter()
                .filter(|&&b| b.is_ascii_alphanumeric() || b == b' ')
                .count();
            let rare_punct = content
                .iter()
                .filter(|&&b| matches!(b, b'`' | b'~' | b'|' | b'^' | b'{' | b'}' | b'\\' | b'<' | b'>'))
                .count();
            if content.len() >= 2
                && letters > 0
                && letters * 100 >= content.len() * 40
                && alnum_space * 100 >= content.len() * 65
                && rare_punct * 100 <= content.len() * 15
            {
                valid_strings += 1;
                valid_content_bytes += content.len();
                max_string_len = max_string_len.max(content.len());
            } else if content.len() == 1 && alnum_space == 1 {
                // Single-char string allowed inside a multi-string pool, not alone.
                valid_content_bytes += 1;
            } else {
                return false;
            }
        } else {
            let (ok, mb_bytes) = check_sjis_bytes(content);
            let rare_punct = content
                .iter()
                .filter(|&&b| {
                    matches!(
                        b,
                        b'`' | b'~' | b'|' | b'^' | b'{' | b'}' | b'\\' | b'<' | b'>' | b'$'
                    )
                })
                .count();
            if ok
                && mb_bytes > 0
                && content.len() >= 2
                && rare_punct * 100 <= content.len() * 10
            {
                valid_strings += 1;
                valid_content_bytes += content.len();
                max_string_len = max_string_len.max(content.len());
            } else {
                return false;
            }
        }
    }

    let non_nul = slice.len().saturating_sub(nul_bytes);
    if non_nul == 0 || valid_content_bytes * 100 < non_nul * 90 {
        return false;
    }
    if valid_strings == 0 || (valid_strings == 1 && max_string_len < 8) {
        return false;
    }
    // Reject NUL-heavy sparse binary (NULs must be < 35% of span).
    if nul_bytes * 100 >= slice.len() * 35 {
        return false;
    }
    validate_string_pool_slice(slice).is_ok()
}

// -----------------------------------------------------------------------------
// Validator 2 & 3: `gfx.gba-tiles-4bpp` & `gfx.gba-tiles-8bpp`
// -----------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
struct TileMetrics {
    distinct_bytes: usize,
    non_zero_bytes: usize,
    total_bytes: usize,
    horiz_nib_match_nz: f64,
    horiz_nib_near_nz: f64,
    vert_nib_match_nz: f64,
    vert_byte_match_s4: f64,
    vert_byte_match_s4_nz: f64,
    horiz_byte_match_nz: f64,
    vert_byte_match_s8_nz: f64,
    vert_byte_match_linear_nz: f64,
    mean_unique_nibbles: f64,
}

fn compute_tile_metrics(slice: &[u8]) -> TileMetrics {
    let sample_len = (slice.len().min(8192)) & !31;
    let sample = &slice[..sample_len];
    let mut seen = [false; 256];
    let mut distinct_bytes = 0usize;
    let mut non_zero_bytes = 0usize;
    let mut hn_matches = 0usize;
    for &b in sample {
        if !seen[b as usize] {
            seen[b as usize] = true;
            distinct_bytes += 1;
        }
        if b != 0 {
            non_zero_bytes += 1;
            if (b & 0x0F) == (b >> 4) {
                hn_matches += 1;
            }
        }
    }
    let horiz_nib_match_nz = if non_zero_bytes > 0 {
        hn_matches as f64 / non_zero_bytes as f64
    } else {
        0.0
    };

    let mut hn_near_total = 0usize;
    let mut hn_near_match = 0usize;
    let mut vn_pairs_nz = 0usize;
    let mut vn_matches_nz = 0usize;
    let mut vb4_total = 0usize;
    let mut vb4_matches = 0usize;
    let mut vb4_nz_total = 0usize;
    let mut vb4_nz_matches = 0usize;
    let mut non_empty_tiles = 0usize;
    let mut sum_unique_nibbles = 0usize;
    for tile in sample.as_chunks::<32>().0 {
        let mut nib_mask = 0u16;
        let mut nz_tile = false;
        for &b in tile {
            if b != 0 {
                nz_tile = true;
            }
            nib_mask |= 1u16 << (b & 0x0F);
            nib_mask |= 1u16 << (b >> 4);
        }
        if nz_tile {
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
                    hn_near_total += 1;
                    if a == b || a.abs_diff(b) == 1 || (c + 2 < 8 && a == pix[c + 2]) {
                        hn_near_match += 1;
                    }
                }
            }
        }
        for r in 0..7 {
            let row0 = &tile[r * 4..r * 4 + 4];
            let row1 = &tile[(r + 1) * 4..(r + 1) * 4 + 4];
            for c in 0..4 {
                let a = row0[c];
                let b = row1[c];
                vb4_total += 1;
                if a == b {
                    vb4_matches += 1;
                }
                if a != 0 || b != 0 {
                    vb4_nz_total += 1;
                    if a == b {
                        vb4_nz_matches += 1;
                    }
                    vn_pairs_nz += 2;
                    if (a & 0x0F) == (b & 0x0F) {
                        vn_matches_nz += 1;
                    }
                    if (a >> 4) == (b >> 4) {
                        vn_matches_nz += 1;
                    }
                }
            }
        }
    }

    let sample8_len = sample_len & !63;
    let mut hb8_nz_total = 0usize;
    let mut hb8_nz_matches = 0usize;
    let mut vb8_nz_total = 0usize;
    let mut vb8_nz_matches = 0usize;
    for tile in sample[..sample8_len].as_chunks::<64>().0 {
        for r in 0..8 {
            let row = &tile[r * 8..r * 8 + 8];
            for c in 0..7 {
                let a = row[c];
                let b = row[c + 1];
                if a != 0 || b != 0 {
                    hb8_nz_total += 1;
                    if a == b {
                        hb8_nz_matches += 1;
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
                            vb8_nz_matches += 1;
                        }
                    }
                }
            }
        }
    }

    let mut best_linear_v = 0.0f64;
    if sample8_len >= 256 {
        let s8 = &sample[..sample8_len];
        for &stride in &[240usize, 160, 128, 96, 80, 64, 48, 32, 24, 16] {
            if s8.len() >= stride * 2 {
                let mut tot = 0usize;
                let mut mat = 0usize;
                for i in 0..(s8.len() - stride) {
                    let a = s8[i];
                    let b = s8[i + stride];
                    if a != 0 || b != 0 {
                        tot += 1;
                        if a == b {
                            mat += 1;
                        }
                    }
                }
                if tot > 0 {
                    let r = mat as f64 / tot as f64;
                    if r > best_linear_v {
                        best_linear_v = r;
                    }
                }
            }
        }
    }

    TileMetrics {
        distinct_bytes,
        non_zero_bytes,
        total_bytes: sample_len,
        horiz_nib_match_nz,
        horiz_nib_near_nz: if hn_near_total > 0 {
            hn_near_match as f64 / hn_near_total as f64
        } else {
            0.0
        },
        vert_nib_match_nz: if vn_pairs_nz > 0 {
            vn_matches_nz as f64 / vn_pairs_nz as f64
        } else {
            0.0
        },
        vert_byte_match_s4: if vb4_total > 0 {
            vb4_matches as f64 / vb4_total as f64
        } else {
            0.0
        },
        vert_byte_match_s4_nz: if vb4_nz_total > 0 {
            vb4_nz_matches as f64 / vb4_nz_total as f64
        } else {
            0.0
        },
        horiz_byte_match_nz: if hb8_nz_total > 0 {
            hb8_nz_matches as f64 / hb8_nz_total as f64
        } else {
            0.0
        },
        vert_byte_match_s8_nz: if vb8_nz_total > 0 {
            vb8_nz_matches as f64 / vb8_nz_total as f64
        } else {
            0.0
        },
        vert_byte_match_linear_nz: best_linear_v,
        mean_unique_nibbles: if non_empty_tiles > 0 {
            sum_unique_nibbles as f64 / non_empty_tiles as f64
        } else {
            16.0
        },
    }
}

fn chunk_passes_tiles_8bpp(chunk: &[u8]) -> bool {
    if chunk.len() < 128
        || !chunk.len().is_multiple_of(64)
        || is_constant_or_padding(chunk)
        || is_mostly_ascii(chunk)
        || looks_like_pointer_array(chunk)
    {
        return false;
    }
    // Reject single-byte-dominated non-zero sparse arrays (e.g. 90% 0x01 tables)
    let mut byte_counts = [0usize; 256];
    let mut max_bc = 0usize;
    for &b in chunk {
        let c = &mut byte_counts[b as usize];
        *c += 1;
        if *c > max_bc {
            max_bc = *c;
        }
    }
    if max_bc * 100 >= chunk.len() * 88 || byte_counts[0xFF] * 100 >= chunk.len() * 70 {
        return false;
    }
    let m = compute_tile_metrics(chunk);
    if m.total_bytes == 0 || m.distinct_bytes < 8 || m.non_zero_bytes * 20 < m.total_bytes {
        return false;
    }
    let strong_8bpp = m.horiz_byte_match_nz >= 0.18
        && m.vert_byte_match_s8_nz >= 0.18
        && (m.vert_byte_match_s8_nz > m.vert_byte_match_s4_nz
            || m.horiz_byte_match_nz > m.horiz_nib_match_nz);
    let high_run_8bpp = m.horiz_byte_match_nz >= 0.28
        && m.vert_byte_match_s8_nz >= 0.14
        && m.horiz_byte_match_nz >= m.horiz_nib_match_nz + 0.12;
    let linear_8bpp = m.horiz_byte_match_nz >= 0.16
        && m.vert_byte_match_linear_nz >= 0.13
        && m.vert_byte_match_linear_nz > m.vert_byte_match_s8_nz + 0.04
        && m.horiz_byte_match_nz > m.horiz_nib_match_nz + 0.06
        && m.distinct_bytes >= 12;
    let dithered_8bpp = m.horiz_byte_match_nz >= 0.14
        && m.vert_byte_match_s8_nz >= 0.14
        && m.vert_byte_match_s8_nz > m.vert_byte_match_s4_nz + 0.03
        && m.horiz_byte_match_nz > m.horiz_nib_match_nz + 0.06
        && m.distinct_bytes >= 12;
    strong_8bpp || high_run_8bpp || linear_8bpp || dithered_8bpp
}

fn is_valid_tiles_8bpp_span(slice: &[u8]) -> bool {
    if slice.len() < 128
        || slice.len() > MAX_SORTED_PTR_SPAN_BYTES
        || !slice.len().is_multiple_of(64)
        || gfx_span_has_code_signature(slice)
    {
        return false;
    }
    if slice.len() <= 8192 {
        return chunk_passes_tiles_8bpp(slice) && validate_tiles_8bpp_slice(slice).is_ok();
    }
    // Multi-chunk homogeneity check: first and last chunks must pass and >= 85% overall.
    let chunk_size = 4096usize;
    let mut total = 0usize;
    let mut passed = 0usize;
    let mut pos = 0usize;
    while pos < slice.len() {
        let end = (pos + chunk_size).min(slice.len());
        let blk = &slice[pos..end];
        if blk.len() >= 128 {
            let ok = chunk_passes_tiles_8bpp(blk);
            if total == 0 && !ok {
                return false;
            }
            if end == slice.len() && !ok {
                return false;
            }
            total += 1;
            if ok {
                passed += 1;
            }
        }
        pos = end;
    }
    total > 0 && passed * 100 >= total * 85 && validate_tiles_8bpp_slice(slice).is_ok()
}

fn chunk_passes_tiles_4bpp(chunk: &[u8]) -> bool {
    if chunk.len() < 64
        || !chunk.len().is_multiple_of(32)
        || is_constant_or_padding(chunk)
        || is_mostly_ascii(chunk)
        || looks_like_pointer_array(chunk)
    {
        return false;
    }
    // Reject 2-byte / 4-byte repeating debug/padding fills (e.g. 0xDEADBEEF)
    if chunk.len() >= 32 {
        let rep4 = chunk.windows(5).filter(|w| w[0] == w[4]).count();
        if rep4 * 100 >= (chunk.len() - 4) * 85 {
            return false;
        }
    }
    let zero_or_ff = chunk.iter().filter(|&&b| b == 0x00 || b == 0xFF).count();
    if zero_or_ff * 100 >= chunk.len() * 80 {
        return false;
    }
    // Reject 16-bit signed-int ramps (odd bytes 0x00/0xFF) and 32-bit int structs (upper 16 bits 0x00/0xFF)
    let odd_00_ff = chunk
        .iter()
        .skip(1)
        .step_by(2)
        .filter(|&&b| b == 0x00 || b == 0xFF)
        .count();
    let even_00_ff = chunk
        .iter()
        .step_by(2)
        .filter(|&&b| b == 0x00 || b == 0xFF)
        .count();
    if odd_00_ff * 100 >= (chunk.len() / 2) * 85 && even_00_ff * 100 < (chunk.len() / 2) * 45 {
        return false;
    }
    // Reject 16-bit tilemaps / constant-high-byte 16-bit tables where one odd byte dominates.
    let mut odd_counts = [0usize; 256];
    let mut even_counts = [0usize; 256];
    let mut max_odd = 0usize;
    let mut max_even = 0usize;
    let half = chunk.len() / 2;
    for pair in chunk.as_chunks::<2>().0 {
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
    if max_odd * 100 >= half * 70 && max_even * 100 < half * 45 {
        return false;
    }
    // Reject big-endian / coordinate ramp tables like (0x0f02, 0x0f03, 0x0f04, ...)
    if half >= 16 {
        let pairs = chunk.as_chunks::<2>().0;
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
    let words = chunk.as_chunks::<4>().0;
    if words.len() >= 16 {
        let hi16_00_ff = words
            .iter()
            .filter(|&&w| (w[2] == 0x00 && w[3] == 0x00) || (w[2] == 0xFF && w[3] == 0xFF))
            .count();
        let lo16_00_ff = words
            .iter()
            .filter(|&&w| (w[0] == 0x00 && w[1] == 0x00) || (w[0] == 0xFF && w[1] == 0xFF))
            .count();
        if hi16_00_ff * 100 >= words.len() * 80 || lo16_00_ff * 100 >= words.len() * 75 {
            return false;
        }
    }
    let m = compute_tile_metrics(chunk);
    if m.total_bytes == 0 || m.distinct_bytes < 4 || m.non_zero_bytes * 20 < m.total_bytes {
        return false;
    }
    let allow_shaded = chunk.len() >= 512 && m.distinct_bytes >= 6;
    (m.horiz_nib_match_nz >= 0.24 && m.vert_nib_match_nz >= 0.24 && m.vert_byte_match_s4 >= 0.12)
        || (m.horiz_nib_match_nz >= 0.20
            && m.vert_nib_match_nz >= 0.20
            && m.vert_byte_match_s4_nz >= 0.08
            && m.non_zero_bytes * 100 >= m.total_bytes * 15)
        || (allow_shaded
            && m.vert_nib_match_nz >= 0.25
            && m.vert_byte_match_s4_nz >= 0.14
            && m.mean_unique_nibbles <= 12.2
            && m.vert_byte_match_s4_nz >= m.vert_byte_match_s8_nz + 0.04)
        || (allow_shaded
            && m.horiz_nib_near_nz >= 0.34
            && m.vert_nib_match_nz >= 0.20
            && m.vert_byte_match_s4_nz >= 0.08
            && m.mean_unique_nibbles <= 13.0
            && m.vert_byte_match_s4_nz >= m.vert_byte_match_s8_nz)
        || (allow_shaded
            && m.horiz_nib_match_nz >= 0.30
            && m.vert_nib_match_nz >= 0.14
            && m.vert_byte_match_s4_nz >= 0.05
            && m.mean_unique_nibbles <= 11.5
            && m.vert_byte_match_s4_nz >= m.vert_byte_match_s8_nz)
}

fn is_valid_tiles_4bpp_span(slice: &[u8]) -> bool {
    if slice.len() < 64
        || slice.len() > MAX_SORTED_PTR_SPAN_BYTES
        || !slice.len().is_multiple_of(32)
        || gfx_span_has_code_signature(slice)
    {
        return false;
    }
    if slice.len() <= 8192 {
        return chunk_passes_tiles_4bpp(slice) && validate_tiles_4bpp_slice(slice).is_ok();
    }
    let chunk_size = 4096usize;
    let mut total = 0usize;
    let mut passed = 0usize;
    let mut pos = 0usize;
    while pos < slice.len() {
        let end = (pos + chunk_size).min(slice.len());
        let blk = &slice[pos..end];
        if blk.len() >= 64 {
            let ok = chunk_passes_tiles_4bpp(blk);
            if total == 0 && !ok {
                return false;
            }
            if end == slice.len() && !ok {
                return false;
            }
            total += 1;
            if ok {
                passed += 1;
            }
        }
        pos = end;
    }
    total > 0 && passed * 100 >= total * 85 && validate_tiles_4bpp_slice(slice).is_ok()
}

// -----------------------------------------------------------------------------
// Validator 4: `gfx.gba-tilemap`
// -----------------------------------------------------------------------------

fn chunk_passes_tilemap(chunk: &[u8]) -> bool {
    if chunk.len() < 64
        || !chunk.len().is_multiple_of(2)
        || is_constant_or_padding(chunk)
        || is_mostly_ascii(chunk)
        || looks_like_pointer_array(chunk)
    {
        return false;
    }
    // Reject space-padded printable ASCII banners/strings (e.g. "   DEMO ENGINE   ")
    // Require spaces in BOTH even and odd byte positions so Palette-2 (0x20xx) tilemaps are never rejected.
    let ascii_print = chunk.iter().filter(|&&b| (0x20..=0x7E).contains(&b)).count();
    let even_space = chunk.iter().step_by(2).filter(|&&b| b == b' ').count();
    let odd_space = chunk.iter().skip(1).step_by(2).filter(|&&b| b == b' ').count();
    let half_c = chunk.len() / 2;
    if ascii_print * 100 >= chunk.len() * 80
        && even_space * 100 >= half_c * 30
        && odd_space * 100 >= half_c * 30
    {
        return false;
    }
    // Reject struct tables with even moderate ROM pointer density (>= 8%)
    let words = chunk.as_chunks::<4>().0;
    if words.len() >= 8 {
        let ptrs = words
            .iter()
            .filter(|&&w| (0x0800_00C0..0x0A00_0000).contains(&u32::from_le_bytes(w)))
            .count();
        if ptrs * 100 >= words.len() * 8 {
            return false;
        }
    }
    let entries = chunk.as_chunks::<2>().0;
    let count = entries.len();
    if count < 32 {
        return false;
    }

    let mut pal_counts = [0usize; 16];
    let mut flip_count = 0usize;
    let mut zero_count = 0usize;
    let mut coherent_pairs = 0usize;
    let mut identity_count = 0usize;
    let mut dec1_count = 0usize;
    let mut distinct: HashSet<u16> = HashSet::new();
    let mut prev_idx: Option<u16> = None;

    for (i, &pair) in entries.iter().enumerate() {
        let w = u16::from_le_bytes(pair);
        if distinct.len() < 64 {
            distinct.insert(w);
        }
        if w == 0 {
            zero_count += 1;
        }
        if w == i as u16 {
            identity_count += 1;
        }
        if (w & 0x0C00) != 0 {
            flip_count += 1;
        }
        pal_counts[(w >> 12) as usize] += 1;

        let tile_idx = w & 0x03FF;
        if let Some(prev) = prev_idx {
            if tile_idx.abs_diff(prev) <= 2 {
                coherent_pairs += 1;
            }
            if prev == tile_idx.wrapping_add(1) {
                dec1_count += 1;
            }
        }
        prev_idx = Some(tile_idx);
    }

    // Reject 8-bit small-index grids (0x00..0x0F in both even and odd bytes)
    let small_both = entries
        .iter()
        .filter(|&&p| p[0] <= 0x0F && p[1] <= 0x0F)
        .count();
    if small_both * 100 >= count * 85 {
        return false;
    }

    if distinct.len() < 6
        || zero_count * 100 >= count * 75
        || identity_count * 100 >= count * 95
        || dec1_count * 100 >= count * 92
    {
        return false;
    }
    if flip_count * 100 > count * 48 {
        return false;
    }
    pal_counts.sort_unstable();
    let top2 = pal_counts[15] + pal_counts[14];
    let top3 = top2 + pal_counts[13];
    let min_pal_pct = if count < 128 { 78 } else { 72 };
    if top2 * 100 < count * min_pal_pct && top3 * 100 < count * 82 {
        return false;
    }
    let pairs = count - 1;
    let min_coh_pct = if count < 128 { 48 } else { 42 };
    if coherent_pairs * 100 >= pairs * min_coh_pct {
        return true;
    }
    // 2x2 metatile even-pair coherence ([TL, TR, BL, BR])
    let mut mt_tot = 0usize;
    let mut mt_coh = 0usize;
    for pair2 in entries.as_chunks::<2>().0 {
        let a = u16::from_le_bytes(pair2[0]);
        let b = u16::from_le_bytes(pair2[1]);
        if !(a == 0 && b == 0) {
            mt_tot += 1;
            if (a & 0x03FF).abs_diff(b & 0x03FF) <= 2 && (a >> 12) == (b >> 12) {
                mt_coh += 1;
            }
        }
    }
    mt_tot >= 16 && mt_coh * 100 >= mt_tot * 58
}

fn is_valid_tilemap_span(slice: &[u8]) -> bool {
    if slice.len() < 64
        || slice.len() > MAX_TILEMAP_SPAN_BYTES
        || !slice.len().is_multiple_of(2)
        || gfx_span_has_code_signature(slice)
    {
        return false;
    }
    if slice.len() <= 4096 {
        return chunk_passes_tilemap(slice) && validate_tilemap_slice(slice).is_ok();
    }
    let chunk_size = 4096usize;
    let mut total = 0usize;
    let mut passed = 0usize;
    let mut pos = 0usize;
    while pos < slice.len() {
        let end = (pos + chunk_size).min(slice.len());
        let blk = &slice[pos..end];
        if blk.len() >= 64 {
            let ok = chunk_passes_tilemap(blk);
            if total == 0 && !ok {
                return false;
            }
            if end == slice.len() && !ok {
                return false;
            }
            total += 1;
            if ok {
                passed += 1;
            }
        }
        pos = end;
    }
    total > 0 && passed * 100 >= total * 85 && validate_tilemap_slice(slice).is_ok()
}

// -----------------------------------------------------------------------------
// Validator 4b & 4c: `gfx.gba-bitmap-rgb555` & `gfx.gba-palette`
// -----------------------------------------------------------------------------

fn is_valid_bitmap_rgb555_span(slice: &[u8], effective_rom_len: usize) -> bool {
    if slice.len() < 256
        || slice.len() > MAX_SORTED_PTR_SPAN_BYTES
        || !slice.len().is_multiple_of(2)
        || gfx_span_has_code_signature(slice)
    {
        return false;
    }
    if slice.len() <= 4096 {
        return block_passes_bitmap_rgb555(slice, effective_rom_len)
            && validate_bitmap_rgb555_slice(slice).is_ok();
    }
    let chunk_size = 2048usize;
    let mut total = 0usize;
    let mut passed = 0usize;
    let mut pos = 0usize;
    while pos < slice.len() {
        let end = (pos + chunk_size).min(slice.len());
        let blk = &slice[pos..end];
        if blk.len() >= 256 {
            let ok = block_passes_bitmap_rgb555(blk, effective_rom_len);
            if total == 0 && !ok {
                return false;
            }
            if end == slice.len() && !ok {
                return false;
            }
            total += 1;
            if ok {
                passed += 1;
            }
        }
        pos = end;
    }
    total > 0 && passed * 100 >= total * 85 && validate_bitmap_rgb555_slice(slice).is_ok()
}

fn is_valid_palette_span(slice: &[u8]) -> bool {
    if slice.len() < 32
        || slice.len() > 4096
        || !slice.len().is_multiple_of(32)
        || is_constant_or_padding(slice)
        || is_mostly_ascii(slice)
        || looks_like_pointer_array(slice)
        || gfx_span_has_code_signature(slice)
    {
        return false;
    }
    let entries = slice.as_chunks::<2>().0;
    let n = entries.len();
    let mut non_zero = 0usize;
    let mut high_rgb = 0usize;
    let mut distinct: HashSet<u16> = HashSet::new();
    let mut sum_diff = 0u64;
    let mut step1_count = 0usize;
    let mut be_step1_count = 0usize;
    let mut prev: Option<u16> = None;

    for &pair in entries {
        let w = u16::from_le_bytes(pair);
        if (w & 0x8000) != 0 {
            return false;
        }
        if w != 0 {
            non_zero += 1;
            if w >= 0x0400 {
                high_rgb += 1;
            }
        }
        if distinct.len() < 256 {
            distinct.insert(w);
        }
        if let Some(p) = prev {
            let dr = (w & 0x1F).abs_diff(p & 0x1F);
            let dg = ((w >> 5) & 0x1F).abs_diff((p >> 5) & 0x1F);
            let db = ((w >> 10) & 0x1F).abs_diff((p >> 10) & 0x1F);
            sum_diff += u64::from(dr) + u64::from(dg) + u64::from(db);
            if w.abs_diff(p) == 1 {
                step1_count += 1;
            }
            // Reject big-endian/coordinate ramp tables like (0x0f02, 0x0f03, 0x0f04...)
            if (w & 0xFF) == (p & 0xFF) && (w >> 8).abs_diff(p >> 8) == 1 {
                be_step1_count += 1;
            }
        }
        prev = Some(w);
    }

    let min_distinct = if slice.len() == 32 {
        8
    } else if slice.len() < 512 {
        16
    } else {
        24
    };
    if distinct.len() < min_distinct
        || non_zero * 100 < n * 50
        || high_rgb * 100 < non_zero * 40
        || step1_count * 100 >= n * 35
        || be_step1_count * 100 >= n * 35
    {
        return false;
    }
    let mean_diff = sum_diff as f64 / (n - 1) as f64;
    mean_diff <= 14.0
}

// -----------------------------------------------------------------------------
// Validator 5: `gfx.gba-font-1bpp`
// -----------------------------------------------------------------------------

/// Validate a `gfx.gba-font-1bpp` slice for `gbakit map verify`.
pub fn validate_font_1bpp_slice(slice: &[u8]) -> Result<(), String> {
    if slice.len() < MIN_FONT_1BPP_BYTES || !slice.len().is_multiple_of(8) {
        return Err(format!(
            "gfx.gba-font-1bpp slice {} bytes is not a >= {}-byte 8-byte glyph multiple",
            slice.len(),
            MIN_FONT_1BPP_BYTES
        ));
    }
    if is_constant_or_padding(slice) {
        return Err("gfx.gba-font-1bpp slice is constant/padding".to_string());
    }
    let total_bits = slice.len() * 8;
    let set_bits: usize = slice.iter().map(|&b| b.count_ones() as usize).sum();
    let density = set_bits as f64 / total_bits as f64;
    if !(0.08..=0.58).contains(&density) {
        return Err(format!(
            "gfx.gba-font-1bpp bit density {density:.3} out of valid range 0.08..=0.58"
        ));
    }
    Ok(())
}

fn check_font_1bpp_stride(sample: &[u8], glyph_bytes: usize) -> bool {
    let num_glyphs = sample.len() / glyph_bytes;
    if num_glyphs < 16 {
        return false;
    }
    let mut row_zeros = [0usize; 16];
    let mut vert_overlap = 0usize;
    let mut vert_fg = 0usize;
    let mut horiz_overlap = 0usize;
    let mut horiz_fg = 0usize;

    for g in 0..num_glyphs {
        let glyph = &sample[g * glyph_bytes..(g + 1) * glyph_bytes];
        for r in 0..glyph_bytes {
            let b = glyph[r];
            if b == 0 {
                row_zeros[r] += 1;
            } else {
                let ones = b.count_ones() as usize;
                horiz_fg += ones;
                horiz_overlap += (b & (b >> 1)).count_ones() as usize;
            }
            if r + 1 < glyph_bytes {
                let next = glyph[r + 1];
                let union = b | next;
                if union != 0 {
                    vert_fg += union.count_ones() as usize;
                    vert_overlap += (b & next).count_ones() as usize;
                }
            }
        }
    }

    // Periodic zero-row glyph boundaries: at least 1 boundary row is zero in >= 65%
    // of glyphs, while active interior body rows are non-zero in >= 65% of glyphs.
    let mut max_zero_pct = 0usize;
    let mut active_body_rows = 0usize;
    for &zc in &row_zeros[..glyph_bytes] {
        let zpct = (zc * 100) / num_glyphs;
        if zpct > max_zero_pct {
            max_zero_pct = zpct;
        }
        if zpct <= 35 {
            active_body_rows += 1;
        }
    }
    let min_active = if glyph_bytes == 8 { 4 } else { 7 };
    if max_zero_pct < 65 || active_body_rows < min_active {
        return false;
    }

    // 1bpp stroke continuity: vertical bit overlap across adjacent rows >= 38%
    // and horizontal adjacent-bit stroke continuity >= 28%.
    if vert_fg == 0 || horiz_fg == 0 {
        return false;
    }
    let vert_ratio = vert_overlap as f64 / vert_fg as f64;
    let horiz_ratio = horiz_overlap as f64 / horiz_fg as f64;
    vert_ratio >= 0.38 && horiz_ratio >= 0.28
}

pub(crate) fn chunk_passes_font_1bpp(chunk: &[u8]) -> bool {
    if chunk.len() < MIN_FONT_1BPP_BYTES
        || !chunk.len().is_multiple_of(8)
        || is_constant_or_padding(chunk)
        || is_mostly_ascii(chunk)
        || looks_like_pointer_array(chunk)
    {
        return false;
    }
    let mut seen = [false; 256];
    let mut distinct = 0usize;
    let mut set_bits = 0usize;
    for &b in chunk {
        if !seen[b as usize] {
            seen[b as usize] = true;
            distinct += 1;
        }
        set_bits += b.count_ones() as usize;
    }
    if distinct < 12 {
        return false;
    }
    let density = set_bits as f64 / (chunk.len() * 8) as f64;
    if !(0.10..=0.55).contains(&density) {
        return false;
    }
    check_font_1bpp_stride(chunk, 8)
        || (chunk.len().is_multiple_of(16) && check_font_1bpp_stride(chunk, 16))
}

fn is_valid_font_1bpp_span(slice: &[u8]) -> bool {
    if slice.len() < MIN_FONT_1BPP_BYTES
        || slice.len() > MAX_FONT_1BPP_BYTES
        || !slice.len().is_multiple_of(8)
        || span_has_code_signature(slice)
    {
        return false;
    }
    if slice.len() <= 4096 {
        return chunk_passes_font_1bpp(slice) && validate_font_1bpp_slice(slice).is_ok();
    }
    let chunk_size = 2048usize;
    let mut total = 0usize;
    let mut passed = 0usize;
    let mut pos = 0usize;
    while pos < slice.len() {
        let end = (pos + chunk_size).min(slice.len());
        let blk = &slice[pos..end];
        if blk.len() >= MIN_FONT_1BPP_BYTES {
            let ok = chunk_passes_font_1bpp(blk);
            if total == 0 && !ok {
                return false;
            }
            if end == slice.len() && !ok {
                return false;
            }
            total += 1;
            if ok {
                passed += 1;
            }
        }
        pos = end;
    }
    total > 0 && passed * 100 >= total * 85 && validate_font_1bpp_slice(slice).is_ok()
}

// -----------------------------------------------------------------------------
// Validator 6: `audio.gba-pcm8`
// -----------------------------------------------------------------------------

fn check_pcm8_block(blk: &[u8], signed: bool) -> bool {
    let n = blk.len();
    if n < MIN_PCM8_SPAN_BYTES
        || is_constant_or_padding(blk)
        || is_mostly_ascii(blk)
        || looks_like_pointer_array(blk)
    {
        return false;
    }
    let mut seen = [false; 256];
    let mut distinct = 0usize;
    let mut same_nibble = 0usize;
    let mut same_adj = 0usize;
    let mut center_bytes = 0usize;
    let mut pos_count = 0usize;
    let mut neg_count = 0usize;
    let mut sum_x = 0.0f64;
    let mut sum_x2 = 0.0f64;
    let mut sum_abs_dx = 0.0f64;
    let mut sum_x_prev_curr = 0.0f64;
    let mut zcr_count = 0usize;

    let center_byte = if signed { 0x00u8 } else { 0x80u8 };
    let decode = |b: u8| -> i32 {
        if signed {
            i32::from(b as i8)
        } else {
            i32::from(b) - 128
        }
    };

    let mut prev_b = blk[0];
    let mut prev_x = decode(prev_b);

    for (idx, &b) in blk.iter().enumerate() {
        if !seen[b as usize] {
            seen[b as usize] = true;
            distinct += 1;
        }
        if (b & 0x0F) == (b >> 4) {
            same_nibble += 1;
        }
        if b == center_byte {
            center_bytes += 1;
        }
        let x = decode(b);
        let xf = f64::from(x);
        sum_x += xf;
        sum_x2 += xf * xf;
        if x > 4 {
            pos_count += 1;
        } else if x < -4 {
            neg_count += 1;
        }
        if idx > 0 {
            if b == prev_b {
                same_adj += 1;
            }
            sum_abs_dx += f64::from((x - prev_x).abs());
            sum_x_prev_curr += f64::from(prev_x) * xf;
            if (prev_x >= 0 && x < 0) || (prev_x < 0 && x >= 0) {
                zcr_count += 1;
            }
        }
        prev_b = b;
        prev_x = x;
    }

    if distinct < 20
        || center_bytes * 100 > n * 35
        || same_adj * 100 > n * 52
        || same_nibble * 100 > n * 20
        || pos_count * 100 < n * 15
        || neg_count * 100 < n * 15
    {
        return false;
    }

    let nf = n as f64;
    let mean_x = sum_x / nf;
    if mean_x.abs() > 16.0 {
        return false;
    }
    let var_x = (sum_x2 / nf) - mean_x * mean_x;
    if var_x <= 0.0 {
        return false;
    }
    let std_x = var_x.sqrt();
    if std_x < 10.0 {
        return false;
    }

    let pairs = (n - 1) as f64;
    let mean_abs_dx = sum_abs_dx / pairs;
    if mean_abs_dx > 26.0 || mean_abs_dx > 0.75 * std_x {
        return false;
    }

    let cov1 = (sum_x_prev_curr / pairs) - mean_x * mean_x;
    let r1 = cov1 / var_x;
    if r1 < 0.65 {
        return false;
    }

    let zcr = zcr_count as f64 / pairs;
    (0.005..=0.35).contains(&zcr)
}

fn is_valid_pcm8_span(slice: &[u8]) -> bool {
    if slice.len() < MIN_PCM8_SPAN_BYTES
        || slice.len() > MAX_SORTED_PTR_SPAN_BYTES
        || pcm8_span_has_code_prologue(slice)
    {
        return false;
    }
    if slice.len() <= 4096 {
        return (check_pcm8_block(slice, true) || check_pcm8_block(slice, false))
            && validate_pcm8_slice(slice).is_ok();
    }
    // Multi-block check for larger spans: consistent encoding across >= 85% of 2 KiB blocks.
    let chunk_size = 2048usize;
    for signed in [true, false] {
        let mut total = 0usize;
        let mut passed = 0usize;
        let mut pos = 0usize;
        let mut first_ok = false;
        let mut last_ok = false;
        while pos < slice.len() {
            let end = (pos + chunk_size).min(slice.len());
            let blk = &slice[pos..end];
            if blk.len() >= MIN_PCM8_SPAN_BYTES {
                let ok = check_pcm8_block(blk, signed);
                if total == 0 {
                    first_ok = ok;
                }
                if end == slice.len() {
                    last_ok = ok;
                }
                total += 1;
                if ok {
                    passed += 1;
                }
            }
            pos = end;
        }
        if first_ok && last_ok && total > 0 && passed * 100 >= total * 85 {
            return validate_pcm8_slice(slice).is_ok();
        }
    }
    false
}

// -----------------------------------------------------------------------------
// Validator 7: `rom.data-table` (Fixed-Stride Structured Records)
// -----------------------------------------------------------------------------

fn column_entropies_for_stride(slice: &[u8], stride: usize) -> Option<Vec<f64>> {
    if stride == 0 || slice.len() < stride.checked_mul(8)? {
        return None;
    }
    let aligned = (slice.len() / stride) * stride;
    let recs = RuntimeFixedRecords::new(&slice[..aligned], stride).ok()?;
    let rows = recs.len();
    if rows < 8 {
        return None;
    }
    let n = rows as f64;
    let mut out = Vec::with_capacity(stride);
    let mut counts = [0u32; 256];
    for col in 0..stride {
        counts.fill(0);
        for row in recs.iter() {
            counts[row[col] as usize] += 1;
        }
        let mut h = 0.0f64;
        for &c in &counts {
            if c > 0 {
                let p = f64::from(c) / n;
                h -= p * p.log2();
            }
        }
        out.push(h);
    }
    Some(out)
}

fn stride_passes_coprime_drop(sample: &[u8], stride: usize) -> bool {
    let Some(cols) = column_entropies_for_stride(sample, stride) else {
        return false;
    };
    let h_stride = cols.iter().sum::<f64>() / stride as f64;
    let low_cols = cols.iter().filter(|&&h| h < 1.0).count();
    let var_cols = cols.iter().filter(|&&h| h >= 1.5).count();
    if low_cols == 0 || var_cols == 0 {
        return false;
    }
    let Some(cols_minus) = column_entropies_for_stride(sample, stride - 1) else {
        return false;
    };
    let Some(cols_plus) = column_entropies_for_stride(sample, stride + 1) else {
        return false;
    };
    let h_minus = cols_minus.iter().sum::<f64>() / (stride - 1) as f64;
    let h_plus = cols_plus.iter().sum::<f64>() / (stride + 1) as f64;
    let drop = h_minus.min(h_plus) - h_stride;
    drop >= 0.45
}

fn is_valid_data_table_span(slice: &[u8]) -> bool {
    if slice.len() < MIN_DATA_TABLE_SPAN_BYTES
        || slice.len() > MAX_SORTED_PTR_SPAN_BYTES
        || !slice.len().is_multiple_of(4)
        || is_constant_or_padding(slice)
        || is_mostly_ascii(slice)
        || looks_like_pointer_array(slice)
        || span_has_code_signature(slice)
    {
        return false;
    }

    let mut seen = [false; 256];
    let mut distinct = 0usize;
    let mut pad_bytes = 0usize;
    let sample_check = &slice[..slice.len().min(4096)];
    for &b in sample_check {
        if !seen[b as usize] {
            seen[b as usize] = true;
            distinct += 1;
        }
        if b == 0x00 || b == 0xFF {
            pad_bytes += 1;
        }
    }
    if distinct <= 3 || pad_bytes * 100 >= sample_check.len() * 90 {
        return false;
    }

    for &stride in DATA_TABLE_STRIDES {
        if !slice.len().is_multiple_of(stride) || slice.len() / stride < 8 {
            continue;
        }
        if slice.len() <= 8192 {
            if stride_passes_coprime_drop(slice, stride) {
                return validate_data_table_slice(slice).is_ok();
            }
        } else {
            let head_len = (4096 / stride).max(8) * stride;
            let tail_start = slice.len().saturating_sub(head_len);
            if head_len <= slice.len()
                && stride_passes_coprime_drop(&slice[..head_len], stride)
                && stride_passes_coprime_drop(&slice[tail_start..], stride)
            {
                return validate_data_table_slice(slice).is_ok();
            }
        }
    }
    false
}

// -----------------------------------------------------------------------------
// Step 2 & 3: Trailing padding trimming & span classification
// -----------------------------------------------------------------------------

/// Compute `(non_pad_end, trimmed_pad_byte)` if `slice` ends with `>= 16` identical
/// `0x00` or `0xFF` bytes.
fn trailing_pad_info(slice: &[u8]) -> (usize, Option<u8>) {
    let Some(&last) = slice.last() else {
        return (0, None);
    };
    if last != 0x00 && last != 0xFF {
        return (slice.len(), None);
    }
    let mut run = 0usize;
    for &b in slice.iter().rev() {
        if b == last {
            run += 1;
        } else {
            break;
        }
    }
    if run >= MIN_TRAILING_PAD_RUN {
        (slice.len() - run, Some(last))
    } else {
        (slice.len(), None)
    }
}

/// Align `non_pad_end` up to a multiple of `align` (when `pad_byte.is_some()`),
/// clamped to `raw_len`. When `pad_byte.is_none()`, returns `raw_len` if already
/// aligned.
#[inline]
fn aligned_trimmed_len(raw_len: usize, non_pad_len: usize, has_pad: bool, align: usize) -> Option<usize> {
    if has_pad {
        if non_pad_len == 0 {
            return None;
        }
        let rounded = non_pad_len.div_ceil(align) * align;
        let clamped = rounded.min(raw_len);
        if clamped > 0 && clamped.is_multiple_of(align) {
            Some(clamped)
        } else {
            None
        }
    } else if raw_len > 0 && raw_len.is_multiple_of(align) {
        Some(raw_len)
    } else {
        None
    }
}

/// Header offsets probed for descriptor-prefixed pointer targets (`0..=32` bytes).
pub const HEADER_PROBE_OFFSETS: &[usize] = &[0, 2, 4, 6, 8, 12, 16, 20, 24, 32];
/// Minimum spans in a contiguous pointer-table cluster to activate sibling consensus.
const MIN_CONSENSUS_SPANS: usize = 6;
/// Minimum byte length for a sibling-consensus span (`16` bytes).
const MIN_CONSENSUS_SPAN_BYTES: usize = 16;

/// Classify a single exact slice `[start .. raw_end)` against all concrete typed validators.
fn classify_exact_span(
    rom: &[u8],
    start: usize,
    raw_end: usize,
    effective_rom_len: usize,
) -> Option<SortedPtrSpan> {
    if raw_end <= start || raw_end > rom.len() {
        return None;
    }
    let raw_slice = &rom[start..raw_end];
    let raw_len = raw_slice.len();
    if raw_len < MIN_STRING_POOL_SPAN_BYTES {
        return None;
    }

    let (non_pad_len, pad_byte) = trailing_pad_info(raw_slice);
    let has_pad = pad_byte.is_some();

    // 1. `text.gba-string-pool` (highest specificity)
    {
        let str_len = match pad_byte {
            Some(0x00) if non_pad_len > 0 => (non_pad_len + 1).min(raw_len),
            Some(0xFF) => non_pad_len,
            _ => raw_len,
        };
        if str_len >= MIN_STRING_POOL_SPAN_BYTES
            && is_valid_string_pool_span(&raw_slice[..str_len])
        {
            return Some(SortedPtrSpan {
                kind: SortedPtrSpanKind::StringPool,
                offset: start,
                size: str_len,
            });
        }
    }

    // 2. `gfx.gba-tiles-8bpp`
    if let Some(len8) = aligned_trimmed_len(raw_len, non_pad_len, has_pad, 64) {
        if len8 >= 128 && is_valid_tiles_8bpp_span(&raw_slice[..len8]) {
            return Some(SortedPtrSpan {
                kind: SortedPtrSpanKind::Tiles8bpp,
                offset: start,
                size: len8,
            });
        }
    }

    // 3. `gfx.gba-tiles-4bpp`
    if let Some(len4) = aligned_trimmed_len(raw_len, non_pad_len, has_pad, 32) {
        if len4 >= 64 && is_valid_tiles_4bpp_span(&raw_slice[..len4]) {
            return Some(SortedPtrSpan {
                kind: SortedPtrSpanKind::Tiles4bpp,
                offset: start,
                size: len4,
            });
        }
    }

    // 4. `gfx.gba-tilemap`
    if let Some(len_tm) = aligned_trimmed_len(raw_len, non_pad_len, has_pad, if has_pad { 4 } else { 2 }) {
        if (64..=MAX_TILEMAP_SPAN_BYTES).contains(&len_tm)
            && is_valid_tilemap_span(&raw_slice[..len_tm])
        {
            return Some(SortedPtrSpan {
                kind: SortedPtrSpanKind::Tilemap,
                offset: start,
                size: len_tm,
            });
        }
    }

    // 4b. `gfx.gba-bitmap-rgb555`
    if let Some(len_bmp) = aligned_trimmed_len(raw_len, non_pad_len, has_pad, 2) {
        if len_bmp >= 256 && is_valid_bitmap_rgb555_span(&raw_slice[..len_bmp], effective_rom_len) {
            return Some(SortedPtrSpan {
                kind: SortedPtrSpanKind::BitmapRgb555,
                offset: start,
                size: len_bmp,
            });
        }
    }

    // 4c. `gfx.gba-palette` (exact 32B..4096B BGR555 palette or multi-palette bank)
    if let Some(len_pal) = aligned_trimmed_len(raw_len, non_pad_len, has_pad, 32) {
        if (32..=4096).contains(&len_pal) && is_valid_palette_span(&raw_slice[..len_pal]) {
            return Some(SortedPtrSpan {
                kind: SortedPtrSpanKind::Palette,
                offset: start,
                size: len_pal,
            });
        }
    }

    // 5. `gfx.gba-font-1bpp`
    if let Some(len_f) = aligned_trimmed_len(raw_len, non_pad_len, has_pad, 8) {
        if (MIN_FONT_1BPP_BYTES..=MAX_FONT_1BPP_BYTES).contains(&len_f)
            && is_valid_font_1bpp_span(&raw_slice[..len_f])
        {
            return Some(SortedPtrSpan {
                kind: SortedPtrSpanKind::Font1bpp,
                offset: start,
                size: len_f,
            });
        }
    }

    // 6. `audio.gba-pcm8`
    if let Some(len_p) = aligned_trimmed_len(raw_len, non_pad_len, has_pad, if has_pad { 4 } else { 1 }) {
        if len_p >= MIN_PCM8_SPAN_BYTES && is_valid_pcm8_span(&raw_slice[..len_p]) {
            return Some(SortedPtrSpan {
                kind: SortedPtrSpanKind::Pcm8,
                offset: start,
                size: len_p,
            });
        }
    }

    // 7. `rom.data-table` (also reject if surrounding 64B ROM context is ARM/Thumb code,
    //    which prevents claiming unrolled Thumb loops inside functions as fixed-stride tables)
    if let Some(len_dt) = aligned_trimmed_len(raw_len, non_pad_len, has_pad, 4) {
        if len_dt >= MIN_DATA_TABLE_SPAN_BYTES && is_valid_data_table_span(&raw_slice[..len_dt]) {
            let ctx_s = start.saturating_sub(64) & !3;
            let ctx_e = (start + len_dt + 64).min(rom.len());
            if !window_has_code_signature(&rom[ctx_s..ctx_e]) {
                return Some(SortedPtrSpan {
                    kind: SortedPtrSpanKind::DataTable,
                    offset: start,
                    size: len_dt,
                });
            }
        }
    }

    None
}

/// Classify a single pointer-bounded candidate slice `[start .. raw_end)`.
pub(crate) fn classify_candidate_span(
    rom: &[u8],
    start: usize,
    raw_end: usize,
    effective_rom_len: usize,
) -> Option<SortedPtrSpan> {
    if raw_end <= start || raw_end > rom.len() {
        return None;
    }
    let raw_slice = &rom[start..raw_end];
    let raw_len = raw_slice.len();
    if raw_len < MIN_STRING_POOL_SPAN_BYTES {
        return None;
    }

    // 1..7. Exact span classification at hdr_off == 0
    if let Some(span) = classify_exact_span(rom, start, raw_end, effective_rom_len) {
        return Some(span);
    }

    // 7b. Header-prefixed pointer target probing across [2, 4, 6, 8, 12, 16, 20, 24, 32] B:
    // Many GBA engines prepend a compact descriptor header (w, h, bpp, tile_count, flags)
    // directly before raw 4bpp/8bpp tiles, tilemap, palette, PCM8, string pool, or data table.
    // Guard: reject if the full 4B-aligned span start looks like ARM/Thumb code so we never
    // shift past a function prologue into an executable function body.
    let head_check = &raw_slice[..raw_len.min(512)];
    let head_is_code = target_has_code_prologue(rom, start)
        || window_has_code_signature(head_check)
        || span_has_code_signature(&raw_slice[..raw_len.min(128)]);
    if !head_is_code {
        for &hdr_off in &HEADER_PROBE_OFFSETS[1..] {
            if raw_len < hdr_off + 32 {
                break;
            }
            let sub_start = start + hdr_off;
            if target_has_code_prologue(rom, sub_start) {
                continue;
            }
            if let Some(span) = classify_exact_span(rom, sub_start, raw_end, effective_rom_len) {
                // For 2-byte-only header offsets (2, 6), require the claimed span to end
                // on a 4-byte boundary so we never leave a 2B-misaligned gap start.
                if (hdr_off & 3) != 0 && ((span.offset + span.size) & 3) != 0 {
                    continue;
                }
                return Some(span);
            }
        }
    }

    // 8. Prefix-slicing for mixed-asset or small-headered (0..=32B) pointer-anchored gaps
    //    (e.g., `(w, h, flags)` header + tileset, or tileset followed by a palette/tilemap before `T_{i+1}`).
    if !head_is_code {
        for &hdr_off in HEADER_PROBE_OFFSETS {
            // Prefix-slicing only uses 4-byte-aligned header offsets so subsequent gaps stay 4B-aligned.
            if (hdr_off & 3) != 0 {
                continue;
            }
            if raw_len < hdr_off + 128 {
                break;
            }
            let sub = &raw_slice[hdr_off..];
            let sub_start = start + hdr_off;
            if target_has_code_prologue(rom, sub_start) {
                continue;
            }
            if sub.len() >= 256 && chunk_passes_tiles_8bpp(&sub[..sub.len().min(512) & !63]) {
                let step = if sub.len() >= 1024 { 512usize } else { 256usize };
                let mut plen = step;
                while plen + step <= sub.len() && chunk_passes_tiles_8bpp(&sub[plen..plen + step]) {
                    plen += step;
                }
                if is_valid_tiles_8bpp_span(&sub[..plen]) {
                    return Some(SortedPtrSpan {
                        kind: SortedPtrSpanKind::Tiles8bpp,
                        offset: sub_start,
                        size: plen,
                    });
                }
            }
            if sub.len() >= 128 && chunk_passes_tiles_4bpp(&sub[..sub.len().min(256) & !31]) {
                let step = if sub.len() >= 512 { 256usize } else { 128usize };
                let mut plen = step;
                while plen + step <= sub.len() && chunk_passes_tiles_4bpp(&sub[plen..plen + step]) {
                    plen += step;
                }
                if is_valid_tiles_4bpp_span(&sub[..plen]) {
                    return Some(SortedPtrSpan {
                        kind: SortedPtrSpanKind::Tiles4bpp,
                        offset: sub_start,
                        size: plen,
                    });
                }
            }
            if sub.len() >= 512 && block_passes_bitmap_rgb555(&sub[..512], effective_rom_len) {
                let mut plen = 512usize;
                while plen + 512 <= sub.len()
                    && block_passes_bitmap_rgb555(&sub[plen..plen + 512], effective_rom_len)
                {
                    plen += 512;
                }
                if is_valid_bitmap_rgb555_span(&sub[..plen], effective_rom_len) {
                    return Some(SortedPtrSpan {
                        kind: SortedPtrSpanKind::BitmapRgb555,
                        offset: sub_start,
                        size: plen,
                    });
                }
            }
            if sub.len() >= 128 && chunk_passes_tilemap(&sub[..sub.len().min(256) & !1]) {
                let step = if sub.len() >= 512 { 256usize } else { 128usize };
                let mut plen = step;
                while plen + step <= sub.len().min(MAX_TILEMAP_SPAN_BYTES)
                    && chunk_passes_tilemap(&sub[plen..plen + step])
                {
                    plen += step;
                }
                if is_valid_tilemap_span(&sub[..plen]) {
                    return Some(SortedPtrSpan {
                        kind: SortedPtrSpanKind::Tilemap,
                        offset: sub_start,
                        size: plen,
                    });
                }
            }
        }
    }

    // 9. Exact leading palette (512B or 32B) inside a mixed pointer-anchored bundle (e.g. pal + tiles)
    if raw_len >= 512 + 128 && is_valid_palette_span(&raw_slice[..512]) {
        return Some(SortedPtrSpan {
            kind: SortedPtrSpanKind::Palette,
            offset: start,
            size: 512,
        });
    }
    if raw_len >= 32 + 128 && is_valid_palette_span(&raw_slice[..32]) {
        return Some(SortedPtrSpan {
            kind: SortedPtrSpanKind::Palette,
            offset: start,
            size: 32,
        });
    }

    None
}

// -----------------------------------------------------------------------------
// Step 4: Pointer-Table Sibling Consensus & Uniform-Header Bank Typing
// -----------------------------------------------------------------------------

#[inline]
fn is_consensus_eligible_kind(kind: SortedPtrSpanKind) -> bool {
    matches!(
        kind,
        SortedPtrSpanKind::Tiles4bpp
            | SortedPtrSpanKind::Tiles8bpp
            | SortedPtrSpanKind::Tilemap
            | SortedPtrSpanKind::Palette
            | SortedPtrSpanKind::StringPool
            | SortedPtrSpanKind::Pcm8
            | SortedPtrSpanKind::DataTable
    )
}

#[inline]
fn consensus_kind_rank(kind: SortedPtrSpanKind) -> u8 {
    match kind {
        SortedPtrSpanKind::StringPool => 7,
        SortedPtrSpanKind::Palette => 6,
        SortedPtrSpanKind::Tiles8bpp => 5,
        SortedPtrSpanKind::Tiles4bpp => 4,
        SortedPtrSpanKind::Tilemap => 3,
        SortedPtrSpanKind::Pcm8 => 2,
        SortedPtrSpanKind::DataTable => 1,
        SortedPtrSpanKind::BitmapRgb555 | SortedPtrSpanKind::Font1bpp => 0,
    }
}

/// Validate a shorter/sparser sibling span `[span_start + hdr_off .. span_end)` under
/// an established pointer-table sibling consensus of `kind`.
///
/// Enforces alignment, valid size bounds (`>= 16 B`), `H < 7.0` entropy cap,
/// anti-padding, strict anti-code guards, and the exact `gbakit map verify` slice validator.
pub(crate) fn validate_consensus_sibling(
    rom: &[u8],
    span_start: usize,
    hdr_off: usize,
    span_end: usize,
    kind: SortedPtrSpanKind,
) -> Option<SortedPtrSpan> {
    if !is_consensus_eligible_kind(kind) {
        return None;
    }
    let start = span_start.checked_add(hdr_off)?;
    if start >= span_end || span_end > rom.len() {
        return None;
    }
    if target_has_code_prologue(rom, span_start) || target_has_code_prologue(rom, start) {
        return None;
    }
    let raw_slice = &rom[start..span_end];
    let raw_len = raw_slice.len();
    if !(MIN_CONSENSUS_SPAN_BYTES..=MAX_SORTED_PTR_SPAN_BYTES).contains(&raw_len) {
        return None;
    }

    let (non_pad_len, pad_byte) = trailing_pad_info(raw_slice);
    let has_pad = pad_byte.is_some();

    let (align, min_len, max_len) = match kind {
        SortedPtrSpanKind::Tiles4bpp => (32usize, 32usize, MAX_SORTED_PTR_SPAN_BYTES),
        SortedPtrSpanKind::Tiles8bpp => (64usize, 64usize, MAX_SORTED_PTR_SPAN_BYTES),
        SortedPtrSpanKind::Tilemap => (if has_pad { 4 } else { 2 }, 16usize, MAX_TILEMAP_SPAN_BYTES),
        SortedPtrSpanKind::Palette => (32usize, 32usize, 4096usize),
        SortedPtrSpanKind::StringPool => (1usize, 16usize, MAX_SORTED_PTR_SPAN_BYTES),
        SortedPtrSpanKind::Pcm8 => (if has_pad { 4 } else { 1 }, MIN_PCM8_SPAN_BYTES, MAX_SORTED_PTR_SPAN_BYTES),
        SortedPtrSpanKind::DataTable => (4usize, 32usize, MAX_SORTED_PTR_SPAN_BYTES),
        SortedPtrSpanKind::BitmapRgb555 | SortedPtrSpanKind::Font1bpp => return None,
    };

    let len = if kind == SortedPtrSpanKind::StringPool {
        match pad_byte {
            Some(0x00) if non_pad_len > 0 => (non_pad_len + 1).min(raw_len),
            Some(0xFF) => non_pad_len,
            _ => raw_len,
        }
    } else {
        aligned_trimmed_len(raw_len, non_pad_len, has_pad, align)?
    };

    if len < min_len || len > max_len {
        return None;
    }
    let slice = &raw_slice[..len];

    // Anti-padding & entropy guards (H < 7.0 for uncompressed formats; reject >= 95% 0x00/0xFF).
    if is_constant_or_padding(slice) || shannon_entropy(slice) >= 7.0 {
        return None;
    }
    let pad_cnt = slice.iter().filter(|&&b| b == 0x00 || b == 0xFF).count();
    if pad_cnt * 100 >= slice.len() * 95 {
        return None;
    }

    // Strict anti-code & cross-format contamination guards + exact `gbakit map verify` check.
    let ok = match kind {
        SortedPtrSpanKind::Tiles4bpp => {
            !gfx_span_has_code_signature(slice)
                && !is_mostly_ascii(slice)
                && !looks_like_pointer_array(slice)
                && validate_tiles_4bpp_slice(slice).is_ok()
        }
        SortedPtrSpanKind::Tiles8bpp => {
            !gfx_span_has_code_signature(slice)
                && !is_mostly_ascii(slice)
                && !looks_like_pointer_array(slice)
                && validate_tiles_8bpp_slice(slice).is_ok()
        }
        SortedPtrSpanKind::Tilemap => {
            !gfx_span_has_code_signature(slice)
                && !is_mostly_ascii(slice)
                && !looks_like_pointer_array(slice)
                && validate_tilemap_slice(slice).is_ok()
        }
        SortedPtrSpanKind::Palette => {
            !gfx_span_has_code_signature(slice)
                && !is_mostly_ascii(slice)
                && !looks_like_pointer_array(slice)
                && slice
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .all(|&p| (u16::from_le_bytes(p) & 0x8000) == 0)
        }
        SortedPtrSpanKind::StringPool => {
            !span_has_code_signature(slice) && validate_string_pool_slice(slice).is_ok()
        }
        SortedPtrSpanKind::Pcm8 => {
            !pcm8_span_has_code_prologue(slice)
                && !is_mostly_ascii(slice)
                && !looks_like_pointer_array(slice)
                && validate_pcm8_slice(slice).is_ok()
        }
        SortedPtrSpanKind::DataTable => {
            let ctx_s = span_start.saturating_sub(64) & !3;
            let ctx_e = (start + len + 64).min(rom.len());
            !span_has_code_signature(slice)
                && !window_has_code_signature(&rom[ctx_s..ctx_e])
                && validate_data_table_slice(slice).is_ok()
        }
        SortedPtrSpanKind::BitmapRgb555 | SortedPtrSpanKind::Font1bpp => false,
    };

    if ok {
        Some(SortedPtrSpan {
            kind,
            offset: start,
            size: len,
        })
    } else {
        None
    }
}

/// Split a sorted deduplicated target list into contiguous clusters where every adjacent
/// span has size `16 ..= MAX_SORTED_PTR_SPAN_BYTES` and the cluster has `>= MIN_CONSENSUS_SPANS`.
fn split_into_contiguous_clusters(
    rom: &[u8],
    sorted_targets: &[usize],
    table_range: Option<(usize, usize)>,
    out: &mut Vec<Vec<usize>>,
) {
    if sorted_targets.len() < MIN_CONSENSUS_SPANS + 1 {
        return;
    }
    let mut start_idx = 0usize;
    for i in 1..sorted_targets.len() {
        let gap = sorted_targets[i].saturating_sub(sorted_targets[i - 1]);
        if !(MIN_CONSENSUS_SPAN_BYTES..=MAX_SORTED_PTR_SPAN_BYTES).contains(&gap) {
            if i - start_idx > MIN_CONSENSUS_SPANS {
                let cluster = &sorted_targets[start_idx..i];
                let c_start = cluster[0];
                let c_end = *cluster.last().unwrap_or(&c_start);
                let self_overlaps = table_range
                    .is_some_and(|(ts, te)| ts < c_end && c_start < te);
                if !self_overlaps && !looks_like_arm_or_thumb_code(rom, cluster) {
                    out.push(cluster.to_vec());
                }
            }
            start_idx = i;
        }
    }
    if sorted_targets.len() - start_idx > MIN_CONSENSUS_SPANS {
        let cluster = &sorted_targets[start_idx..];
        let c_start = cluster[0];
        let c_end = *cluster.last().unwrap_or(&c_start);
        let self_overlaps = table_range.is_some_and(|(ts, te)| ts < c_end && c_start < te);
        if !self_overlaps && !looks_like_arm_or_thumb_code(rom, cluster) {
            out.push(cluster.to_vec());
        }
    }
}

/// Harvest contiguous target clusters (`N >= 6` spans) from:
/// 1. Existing `rom.pointer-table` extents, and
/// 2. Direct ROM scan of stride-4/8/12/16/20/24/28/32 pointer tables (both monotonic and
///    non-monotonic, allowing isolated NULL slots).
fn harvest_pointer_table_clusters(
    rom: &[u8],
    effective_len: usize,
    pointer_table_ranges: &[(usize, usize)],
) -> Vec<Vec<usize>> {
    let mut clusters: Vec<Vec<usize>> = Vec::new();
    let effective = &rom[..effective_len];

    // 1. Existing `rom.pointer-table` extents.
    for &(ts, te) in pointer_table_ranges {
        let s = ts.max(HEADER_SIZE) & !3;
        let e = te.min(effective_len) & !3;
        if e <= s + MIN_CONSENSUS_SPANS * 4 {
            continue;
        }
        let mut targs: Vec<usize> = Vec::new();
        for chunk in effective[s..e].as_chunks::<4>().0 {
            if let Some(off) = decode_aligned4_data_ptr(*chunk, effective_len) {
                if !target_has_code_prologue(effective, off) {
                    targs.push(off);
                }
            }
        }
        targs.sort_unstable();
        targs.dedup();
        split_into_contiguous_clusters(effective, &targs, Some((s, e)), &mut clusters);
    }

    // 2. Direct ROM scan over strides 4..=32 (both monotonic and non-monotonic tables).
    let word_end = effective_len & !3;
    let start_base = (HEADER_SIZE + 3) & !3;
    let mut claimed_tables: Vec<(usize, usize)> = Vec::new();

    for stride in [4usize, 8, 12, 16, 20, 24, 28, 32] {
        for phase in (0..stride).step_by(4) {
            let mut pos = start_base + phase;
            while pos + 4 <= word_end {
                let raw0 = [
                    effective[pos],
                    effective[pos + 1],
                    effective[pos + 2],
                    effective[pos + 3],
                ];
                let Some(off0) = decode_aligned4_data_ptr(raw0, effective_len) else {
                    pos += stride;
                    continue;
                };
                if stride > 4 && claimed_tables.iter().any(|&(ts, te)| pos >= ts && pos < te) {
                    pos += stride;
                    continue;
                }

                let table_start = pos;
                let mut targs: Vec<usize> = vec![off0];
                let mut cursor = pos + stride;
                let mut consec_nulls = 0usize;
                let mut total_nulls = 0usize;

                while cursor + 4 <= word_end && targs.len() < 8192 {
                    let raw = [
                        effective[cursor],
                        effective[cursor + 1],
                        effective[cursor + 2],
                        effective[cursor + 3],
                    ];
                    if raw == [0, 0, 0, 0]
                        && consec_nulls == 0
                        && total_nulls * 4 < targs.len()
                    {
                        consec_nulls += 1;
                        total_nulls += 1;
                        cursor += stride;
                        continue;
                    }
                    let Some(off) = decode_aligned4_data_ptr(raw, effective_len) else {
                        break;
                    };
                    consec_nulls = 0;
                    targs.push(off);
                    cursor += stride;
                }

                let table_end = cursor;
                if targs.len() > MIN_CONSENSUS_SPANS {
                    targs.sort_unstable();
                    targs.dedup();
                    targs.retain(|&t| !target_has_code_prologue(effective, t));
                    if targs.len() > MIN_CONSENSUS_SPANS {
                        let before = clusters.len();
                        split_into_contiguous_clusters(
                            effective,
                            &targs,
                            Some((table_start, table_end)),
                            &mut clusters,
                        );
                        if clusters.len() > before {
                            claimed_tables.push((table_start, table_end));
                        }
                    }
                }
                pos = table_end.max(table_start + stride);
            }
        }
    }

    // Sort larger clusters first so the most complete table partition wins.
    clusters.sort_by(|a, b| {
        let sa = a.last().copied().unwrap_or(0).saturating_sub(a[0]);
        let sb = b.last().copied().unwrap_or(0).saturating_sub(b[0]);
        sb.cmp(&sa).then_with(|| a[0].cmp(&b[0]))
    });
    clusters
}

#[inline]
fn range_in_gaps(gaps: &[(usize, usize)], start: usize, end: usize) -> bool {
    let idx = gaps.partition_point(|&(_, ge)| ge <= start);
    idx < gaps.len() && gaps[idx].0 <= start && end <= gaps[idx].1
}

#[inline]
fn overlaps_sorted_intervals(intervals: &[(usize, usize)], start: usize, end: usize) -> bool {
    let idx = intervals.partition_point(|&(_, ie)| ie <= start);
    idx < intervals.len() && intervals[idx].0 < end
}

/// Look up the dominant known typed span covering `[b0..b1)` in `known_typed`,
/// returning `(kind, hdr_off)` if a verified typed span matches either:
/// - A per-span match `[b0 + h .. ke]` (`h` in `HEADER_PROBE_OFFSETS`, covering `>= 50%`), or
/// - A merged multi-span match covering `>= 75%` of `[b0..b1)` at `hdr_off == 0`.
fn lookup_known_typed_vote(
    known_typed: &[(usize, usize, SortedPtrSpanKind)],
    b0: usize,
    b1: usize,
) -> Option<(SortedPtrSpanKind, usize)> {
    let span_len = b1.saturating_sub(b0);
    if span_len == 0 {
        return None;
    }
    // Check any entry that starts at or before `b0` and extends into `[b0..b1)` (merged bank).
    let pos = known_typed.partition_point(|&(s, _, _)| s < b0);
    if pos > 0 {
        let (ks, ke, kk) = known_typed[pos - 1];
        if is_consensus_eligible_kind(kk) && ke > b0 {
            let ov = ke.min(b1).saturating_sub(ks.max(b0));
            if ov * 4 >= span_len * 3 {
                return Some((kk, 0));
            }
        }
    }
    // Check entry starting in `[b0 .. b0 + 32]`.
    if pos < known_typed.len() {
        let (ks, ke, kk) = known_typed[pos];
        if is_consensus_eligible_kind(kk) && ks >= b0 && ks <= b0 + 32 {
            if ke <= b1 {
                let hdr_off = ks - b0;
                if HEADER_PROBE_OFFSETS.contains(&hdr_off)
                    && (ke - ks) * 2 >= b1.saturating_sub(ks)
                {
                    return Some((kk, hdr_off));
                }
            } else if ks == b0 {
                // Merged entry starting exactly at `b0` and extending past `b1`.
                return Some((kk, 0));
            }
        }
    }
    None
}

/// Apply Pointer-Table Sibling Consensus & Uniform-Header Bank Typing across all
/// harvested pointer-table clusters and contiguous sorted-target banks (`N >= 6` spans,
/// `>= 65%` spans or bytes).
fn apply_sibling_consensus(
    rom: &[u8],
    effective_len: usize,
    unclaimed_gaps: &[(usize, usize)],
    pointer_table_ranges: &[(usize, usize)],
    existing_typed: &[(usize, usize, SortedPtrSpanKind)],
    sorted_targets: &[usize],
    out: &mut Vec<SortedPtrSpan>,
) {
    let mut clusters = harvest_pointer_table_clusters(rom, effective_len, pointer_table_ranges);

    // Also add contiguous clusters from `sorted_targets` (broken at gaps > 64 KiB or < 16 B),
    // which catches struct arrays with strides > 32B or mixed descriptor layouts.
    if sorted_targets.len() > MIN_CONSENSUS_SPANS {
        let mut s_idx = 0usize;
        for i in 1..sorted_targets.len() {
            let gap = sorted_targets[i].saturating_sub(sorted_targets[i - 1]);
            if !(MIN_CONSENSUS_SPAN_BYTES..=65_536).contains(&gap) {
                if i - s_idx > MIN_CONSENSUS_SPANS {
                    let c = &sorted_targets[s_idx..i];
                    if !looks_like_arm_or_thumb_code(rom, c) {
                        clusters.push(c.to_vec());
                    }
                }
                s_idx = i;
            }
        }
        if sorted_targets.len() - s_idx > MIN_CONSENSUS_SPANS {
            let c = &sorted_targets[s_idx..];
            if !looks_like_arm_or_thumb_code(rom, c) {
                clusters.push(c.to_vec());
            }
        }
    }

    if clusters.is_empty() {
        return;
    }

    // Build sorted combined list of known typed spans `(start, end, kind)` for O(log M) lookup.
    let mut known_typed: Vec<(usize, usize, SortedPtrSpanKind)> =
        Vec::with_capacity(existing_typed.len() + out.len());
    known_typed.extend_from_slice(existing_typed);
    for s in out.iter() {
        known_typed.push((s.offset, s.offset + s.size, s.kind));
    }
    known_typed.sort_unstable_by_key(|&(s, e, _)| (s, e));

    let mut claimed: Vec<(usize, usize)> = out.iter().map(|s| (s.offset, s.offset + s.size)).collect();
    claimed.sort_unstable();

    let mut new_spans: Vec<SortedPtrSpan> = Vec::new();

    for cluster in clusters {
        let n = cluster.len().saturating_sub(1);
        if n < MIN_CONSENSUS_SPANS {
            continue;
        }
        let total_bytes: usize = cluster.windows(2).map(|w| w[1] - w[0]).sum();
        if total_bytes == 0 {
            continue;
        }

        // Tally `(kind, hdr_off)` votes across the cluster's N spans.
        let mut votes: Vec<(SortedPtrSpanKind, usize, usize, usize)> = Vec::new();
        for w in cluster.windows(2) {
            let b0 = w[0];
            let b1 = w[1];
            let span_len = b1 - b0;
            if let Some((kk, hdr_off)) = lookup_known_typed_vote(&known_typed, b0, b1) {
                if let Some(entry) = votes.iter_mut().find(|v| v.0 == kk && v.1 == hdr_off) {
                    entry.2 += 1;
                    entry.3 += span_len;
                } else {
                    votes.push((kk, hdr_off, 1, span_len));
                }
            }
        }

        // Pick the strongest `(kind, hdr_off)` satisfying sibling consensus (>= 65% spans or bytes).
        let winner = votes
            .into_iter()
            .filter(|&(_, _, pass_cnt, pass_bytes)| {
                passes_sibling_consensus(pass_cnt, n, pass_bytes, total_bytes, 65)
            })
            .max_by(|a, b| {
                a.3.cmp(&b.3)
                    .then_with(|| a.2.cmp(&b.2))
                    .then_with(|| consensus_kind_rank(a.0).cmp(&consensus_kind_rank(b.0)))
                    .then_with(|| b.1.cmp(&a.1))
            });

        let Some((win_kind, win_hdr, _, _)) = winner else {
            continue;
        };

        // Classify all remaining compatible unclaimed siblings in this SAME contiguous cluster.
        let mut cluster_added = false;
        for w in cluster.windows(2) {
            let b0 = w[0];
            let b1 = w[1];
            let Some(sub_start) = b0.checked_add(win_hdr) else {
                continue;
            };
            if sub_start >= b1 || !range_in_gaps(unclaimed_gaps, sub_start, b1) {
                continue;
            }
            if overlaps_sorted_intervals(&claimed, sub_start, b1) {
                continue;
            }
            if let Some(span) = validate_consensus_sibling(rom, b0, win_hdr, b1, win_kind) {
                let se = span.offset + span.size;
                if (win_hdr & 3) != 0 && (se & 3) != 0 {
                    continue;
                }
                if range_in_gaps(unclaimed_gaps, span.offset, se)
                    && !overlaps_sorted_intervals(&claimed, span.offset, se)
                {
                    let ins = claimed.partition_point(|&(cs, _)| cs < span.offset);
                    claimed.insert(ins, (span.offset, se));
                    new_spans.push(span);
                    cluster_added = true;
                }
            }
        }
        if cluster_added {
            // Keep `known_typed` fresh for subsequent overlapping/adjacent tables.
            for s in &new_spans {
                let pos = known_typed.partition_point(|&(ks, _, _)| ks < s.offset);
                if pos >= known_typed.len() || known_typed[pos].0 != s.offset {
                    known_typed.insert(pos, (s.offset, s.offset + s.size, s.kind));
                }
            }
        }
    }

    if !new_spans.is_empty() {
        out.extend(new_spans);
        out.sort_unstable_by_key(|s| s.offset);
    }
}

/// Standalone post-pass Pointer-Table Sibling Consensus over remaining unclaimed ROM gaps,
/// leveraging ALL already-classified typed spans (including `contiguous_typed_banks`,
/// `contiguous_gfx_banks`, and `low_entropy_struct`).
#[must_use]
pub fn scan_ptr_sibling_consensus_in_gaps(
    rom: &[u8],
    unclaimed_gaps: &[(usize, usize)],
    pointer_table_ranges: &[(usize, usize)],
    existing_typed: &[(usize, usize, SortedPtrSpanKind)],
) -> Vec<SortedPtrSpan> {
    let effective_len = rom.len().min(MAX_ROM_SIZE);
    if unclaimed_gaps.is_empty() || existing_typed.is_empty() || effective_len <= HEADER_SIZE + 32 {
        return Vec::new();
    }
    let targets = harvest_sorted_rom_targets(rom, pointer_table_ranges);
    let mut out = Vec::new();
    apply_sibling_consensus(
        rom,
        effective_len,
        unclaimed_gaps,
        pointer_table_ranges,
        existing_typed,
        &targets,
        &mut out,
    );
    out
}

/// Scan unclaimed ROM gaps using sorted unique `0x08xxxxxx` pointer targets, optional
/// `extra_anchors`, and already-classified typed spans (`existing_typed`) for
/// Pointer-Table Sibling Consensus & Uniform-Header Bank Typing.
#[must_use]
pub fn scan_sorted_ptr_spans_in_gaps_with_context(
    rom: &[u8],
    unclaimed_gaps: &[(usize, usize)],
    pointer_table_ranges: &[(usize, usize)],
    extra_anchors: &[usize],
    existing_typed: &[(usize, usize, SortedPtrSpanKind)],
) -> Vec<SortedPtrSpan> {
    let effective_len = rom.len().min(MAX_ROM_SIZE);
    if unclaimed_gaps.is_empty() || effective_len <= HEADER_SIZE + 32 {
        return Vec::new();
    }

    let mut targets = harvest_sorted_rom_targets(rom, pointer_table_ranges);
    if !extra_anchors.is_empty() {
        for &a in extra_anchors {
            if a >= HEADER_SIZE && a < effective_len && (a & 1) == 0 && !target_has_code_prologue(rom, a) {
                targets.push(a);
            }
        }
        targets.sort_unstable();
        targets.dedup();
    }
    if targets.is_empty() {
        return Vec::new();
    }

    let mut out: Vec<SortedPtrSpan> = Vec::new();
    for &(gap_start, gap_end) in unclaimed_gaps {
        let gs = gap_start.max(HEADER_SIZE);
        let ge = gap_end.min(effective_len);
        if ge <= gs || ge - gs < MIN_STRING_POOL_SPAN_BYTES {
            continue;
        }

        let first_idx = targets.partition_point(|&t| t < gs);
        let mut idx = first_idx;
        let mut last_claimed_end = gs;

        while idx < targets.len() {
            let t = targets[idx];
            if t >= ge {
                break;
            }
            if t < last_claimed_end {
                idx += 1;
                continue;
            }
            let next_t = targets.get(idx + 1).copied().unwrap_or(effective_len);
            let raw_end = next_t
                .min(ge)
                .min(t.saturating_add(MAX_SORTED_PTR_SPAN_BYTES));

            let mut cur_start = t;
            let mut sub_iters = 0usize;
            while cur_start + MIN_STRING_POOL_SPAN_BYTES <= raw_end && sub_iters < 4 {
                if let Some(span) = classify_candidate_span(rom, cur_start, raw_end, effective_len) {
                    let span_end = span.offset + span.size;
                    last_claimed_end = span_end;
                    out.push(span);
                    cur_start = (span_end + 1) & !1;
                    sub_iters += 1;
                } else {
                    break;
                }
            }
            idx += 1;
        }
    }

    // Pass 2: Pointer-Table Sibling Consensus & Uniform-Header Bank Typing over remaining gaps.
    apply_sibling_consensus(
        rom,
        effective_len,
        unclaimed_gaps,
        pointer_table_ranges,
        existing_typed,
        &targets,
        &mut out,
    );

    out
}

/// Scan unclaimed ROM gaps using sorted unique `0x08xxxxxx` pointer targets plus
/// optional `extra_anchors` (such as boundaries adjacent to verified palettes/tilemaps).
#[must_use]
pub fn scan_sorted_ptr_spans_in_gaps_with_anchors(
    rom: &[u8],
    unclaimed_gaps: &[(usize, usize)],
    pointer_table_ranges: &[(usize, usize)],
    extra_anchors: &[usize],
) -> Vec<SortedPtrSpan> {
    scan_sorted_ptr_spans_in_gaps_with_context(
        rom,
        unclaimed_gaps,
        pointer_table_ranges,
        extra_anchors,
        &[],
    )
}

/// Scan unclaimed ROM gaps using sorted unique `0x08xxxxxx` pointer targets.
///
/// `unclaimed_gaps` must be sorted, non-overlapping `[start, end)` intervals.
/// `pointer_table_ranges` may contain existing `rom.pointer-table` intervals to
/// include in pointer harvesting alongside code literal pools and pointer clusters.
#[must_use]
pub fn scan_sorted_ptr_spans_in_gaps(
    rom: &[u8],
    unclaimed_gaps: &[(usize, usize)],
    pointer_table_ranges: &[(usize, usize)],
) -> Vec<SortedPtrSpan> {
    scan_sorted_ptr_spans_in_gaps_with_anchors(rom, unclaimed_gaps, pointer_table_ranges, &[])
}

/// Convenience wrapper scanning the entire ROM past the header (`0xC0..rom.len()`).
#[must_use]
pub fn scan_sorted_ptr_spans(rom: &[u8]) -> Vec<SortedPtrSpan> {
    let effective_len = rom.len().min(MAX_ROM_SIZE);
    if effective_len <= HEADER_SIZE {
        return Vec::new();
    }
    scan_sorted_ptr_spans_in_gaps(rom, &[(HEADER_SIZE, effective_len)], &[])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_u32(rom: &mut [u8], off: usize, val: u32) {
        rom[off..off + 4].copy_from_slice(&val.to_le_bytes());
    }

    fn write_ptr(rom: &mut [u8], off: usize, target: usize) {
        write_u32(rom, off, ROM_BUS_BASE + target as u32);
    }

    fn make_4bpp_tile(seed: u8) -> [u8; 32] {
        let mut tile = [0u8; 32];
        let fg1 = ((seed % 13) + 1) & 0x0F;
        let fg2 = (((seed.wrapping_add(3)) % 13) + 1) & 0x0F;
        let pair1 = fg1 | (fg1 << 4);
        let pair2 = fg2 | (fg2 << 4);
        for row in 0..8 {
            let r = row * 4;
            if row == 0 || row == 7 {
                tile[r..r + 4].copy_from_slice(&[0x00, pair1, pair1, 0x00]);
            } else {
                tile[r..r + 4].copy_from_slice(&[pair1, pair2, pair2, pair1]);
            }
        }
        tile
    }

    fn make_8bpp_tile(seed: u8) -> [u8; 64] {
        let mut tile = [0u8; 64];
        let c1 = (seed % 200).wrapping_add(16);
        let c2 = (seed.wrapping_add(17) % 200).wrapping_add(16);
        for row in 0..8 {
            let r = row * 8;
            if row == 0 || row == 7 {
                tile[r..r + 8].copy_from_slice(&[0, c1, c1, c1, c1, c1, c1, 0]);
            } else {
                tile[r..r + 8].copy_from_slice(&[c1, c2, c2, c2, c2, c2, c2, c1]);
            }
        }
        tile
    }

    fn make_1bpp_font(num_glyphs: usize) -> Vec<u8> {
        let patterns: [[u8; 8]; 4] = [
            [0x00, 0x3C, 0x66, 0x66, 0x7E, 0x66, 0x66, 0x00], // A
            [0x00, 0x7C, 0x66, 0x7C, 0x66, 0x66, 0x7C, 0x00], // B
            [0x00, 0x3C, 0x66, 0x60, 0x60, 0x66, 0x3C, 0x00], // C
            [0x00, 0x78, 0x6C, 0x66, 0x66, 0x6C, 0x78, 0x00], // D
        ];
        let mut out = Vec::with_capacity(num_glyphs * 8);
        for i in 0..num_glyphs {
            let mut g = patterns[i % patterns.len()];
            // Slight variation so distinct_bytes >= 12
            g[2] ^= ((i % 3) as u8) << 1;
            g[5] ^= ((i % 5) as u8) & 0x06;
            out.extend_from_slice(&g);
        }
        out
    }

    #[test]
    fn detects_non_monotonic_struct_array_targets() {
        let mut rom = vec![0x00u8; 0x10000];

        // Non-monotonic struct array at 0x0400: (ptr, size, flags) = 12B stride
        // Points OUT OF ORDER to: tiles4 at 0x4000, font1bpp at 0x2000, strings at 0x3000, pcm8 at 0x5000
        write_ptr(&mut rom, 0x0400, 0x4000);
        write_u32(&mut rom, 0x0404, 0x0400);
        write_u32(&mut rom, 0x0408, 1);

        write_ptr(&mut rom, 0x040C, 0x2000);
        write_u32(&mut rom, 0x0410, 0x0200);
        write_u32(&mut rom, 0x0414, 2);

        write_ptr(&mut rom, 0x0418, 0x3000);
        write_u32(&mut rom, 0x041C, 0x0060);
        write_u32(&mut rom, 0x0420, 3);

        write_ptr(&mut rom, 0x0424, 0x5000);
        write_u32(&mut rom, 0x0428, 0x0800);
        write_u32(&mut rom, 0x042C, 4);

        // End sentinel pointer at 0x0430 -> 0x5800
        write_ptr(&mut rom, 0x0430, 0x5800);

        // 0x2000: 1bpp font (64 glyphs = 512 bytes) + zero pad to 0x3000
        let font = make_1bpp_font(64);
        rom[0x2000..0x2000 + font.len()].copy_from_slice(&font);

        // 0x3000: ASCII string pool + zero pad to 0x4000
        let strings = b"NEW GAME\0CONTINUE\0OPTIONS MENU\0SOUND TEST\0CREDITS\0";
        rom[0x3000..0x3000 + strings.len()].copy_from_slice(strings);

        // 0x4000: 4bpp tiles (32 tiles = 1024 bytes) + zero pad to 0x5000
        for i in 0..32 {
            let t = make_4bpp_tile(i as u8);
            rom[0x4000 + i * 32..0x4000 + (i + 1) * 32].copy_from_slice(&t);
        }

        // 0x5000: smooth signed PCM8 waveform (2048 bytes, two harmonics)
        for i in 0..2048 {
            let a1 = (i as f64) * 2.0 * std::f64::consts::PI / 53.0;
            let a2 = (i as f64) * 2.0 * std::f64::consts::PI / 29.0;
            let sample = (a1.sin() * 65.0 + a2.cos() * 35.0) as i8;
            rom[0x5000 + i] = sample as u8;
        }

        let spans = scan_sorted_ptr_spans(&rom);
        assert!(
            spans
                .iter()
                .any(|s| s.offset == 0x2000 && s.kind == SortedPtrSpanKind::Font1bpp),
            "expected Font1bpp at 0x2000, got {spans:?}"
        );
        assert!(
            spans
                .iter()
                .any(|s| s.offset == 0x3000 && s.kind == SortedPtrSpanKind::StringPool),
            "expected StringPool at 0x3000, got {spans:?}"
        );
        assert!(
            spans
                .iter()
                .any(|s| s.offset == 0x4000 && s.kind == SortedPtrSpanKind::Tiles4bpp),
            "expected Tiles4bpp at 0x4000, got {spans:?}"
        );
        assert!(
            spans
                .iter()
                .any(|s| s.offset == 0x5000 && s.kind == SortedPtrSpanKind::Pcm8),
            "expected Pcm8 at 0x5000, got {spans:?}"
        );
    }

    #[test]
    fn detects_thumb_literal_pool_8bpp_and_rejects_code() {
        let mut rom = vec![0x00u8; 0x8000];

        // Thumb function at 0x0200 with PUSH {r4, lr}, LDR r0, [pc, #imm], POP {r4, pc}
        let code_hws: [u16; 8] = [
            0xB510, // PUSH {r4, lr}
            0x4803, // LDR r0, [pc, #12] -> ((0x202+4)&!3)+12 = 0x210
            0x4904, // LDR r1, [pc, #16] -> ((0x204+4)&!3)+16 = 0x218
            0x2200, // MOV r2, #0
            0xBD10, // POP {r4, pc}
            0x4770, // BX lr
            0xB500, // PUSH {lr}
            0xBD00, // POP {pc}
        ];
        for (i, &hw) in code_hws.iter().enumerate() {
            rom[0x0200 + i * 2..0x0200 + i * 2 + 2].copy_from_slice(&hw.to_le_bytes());
        }
        // Literal pool at 0x0210 -> 0x2000 (8bpp tiles)
        write_ptr(&mut rom, 0x0210, 0x2000);
        // Literal pool at 0x0218 -> 0x0200 (Thumb code function — MUST be rejected!)
        write_ptr(&mut rom, 0x0218, 0x0200);

        // 0x2000: 8bpp tiles (16 tiles = 1024 bytes)
        for i in 0..16 {
            let t = make_8bpp_tile(i as u8);
            rom[0x2000 + i * 64..0x2000 + (i + 1) * 64].copy_from_slice(&t);
        }

        let spans = scan_sorted_ptr_spans(&rom);
        assert!(
            spans
                .iter()
                .any(|s| s.offset == 0x2000 && s.kind == SortedPtrSpanKind::Tiles8bpp),
            "expected Tiles8bpp at 0x2000, got {spans:?}"
        );
        assert!(
            !spans.iter().any(|s| s.offset == 0x0200),
            "code at 0x0200 must never be classified as data: {spans:?}"
        );
    }

    #[test]
    fn slices_palette_adjacent_anchor_and_rejects_shifted_ptr_table() {
        let mut rom = vec![0x00u8; 0x4000];
        // Place 16 4bpp tiles (512B) at 0x1020 right after a verified 32B palette at 0x1000..0x1020
        for i in 0..16 {
            let t = make_4bpp_tile(i as u8);
            rom[0x1020 + i * 32..0x1020 + (i + 1) * 32].copy_from_slice(&t);
        }
        // Place a shifted 2-byte-offset ROM pointer table at 0x2000 (0x00, 0x08, lo, hi...)
        for i in 0..64 {
            let off = 0x2000 + i * 4;
            let ptr = (ROM_BUS_BASE + 0x0010_0000 + (i as u32) * 16).to_le_bytes();
            rom[off] = ptr[2];
            rom[off + 1] = ptr[3];
            rom[off + 2] = ptr[0];
            rom[off + 3] = ptr[1];
        }
        let spans = scan_sorted_ptr_spans_in_gaps_with_anchors(
            &rom,
            &[(0x1020, 0x1220), (0x2000, 0x2100)],
            &[],
            &[0x1020, 0x2000],
        );
        assert!(
            spans
                .iter()
                .any(|s| s.offset == 0x1020 && s.kind == SortedPtrSpanKind::Tiles4bpp),
            "expected palette-adjacent 4bpp tiles at 0x1020, got {spans:?}"
        );
        assert!(
            !spans.iter().any(|s| s.offset == 0x2000),
            "shifted ROM pointer table at 0x2000 must be rejected: {spans:?}"
        );
    }

    #[test]
    fn detects_tilemap_and_data_table() {
        let mut rom = vec![0x00u8; 0x8000];

        // Pointer cluster at 0x0300 -> 0x1000 (tilemap), 0x2000 (data table), 0x2400 (end)
        write_ptr(&mut rom, 0x0300, 0x1000);
        write_ptr(&mut rom, 0x0304, 0x2000);
        write_ptr(&mut rom, 0x0308, 0x2400);

        // 0x1000: 1024-byte BG screenblock tilemap (palette bank 2, sequential tile indices)
        for i in 0..512u16 {
            let entry = (2u16 << 12) | ((i / 2) & 0x03FF);
            rom[0x1000 + (i as usize) * 2..0x1000 + (i as usize) * 2 + 2]
                .copy_from_slice(&entry.to_le_bytes());
        }

        // 0x2000: 1024-byte fixed-stride (16B x 64 rows) structured data table
        for row in 0..64usize {
            let base = 0x2000 + row * 16;
            rom[base] = (row as u8).wrapping_mul(3);
            rom[base + 1] = 0x00; // constant low-entropy col
            rom[base + 2] = (row as u8).wrapping_mul(7).wrapping_add(11);
            rom[base + 3] = 0x01; // constant low-entropy col
            rom[base + 4] = ((row * 13 + 5) & 0xFF) as u8;
            rom[base + 5] = 0x00;
            rom[base + 6] = ((row * 19 + 3) & 0xFF) as u8;
            rom[base + 7] = 0x02;
            rom[base + 8] = ((row * 29 + 1) & 0xFF) as u8;
            rom[base + 9] = 0x00;
            rom[base + 10] = ((row * 37 + 9) & 0xFF) as u8;
            rom[base + 11] = 0x00;
            rom[base + 12] = ((row * 41 + 2) & 0xFF) as u8;
            rom[base + 13] = 0x00;
            rom[base + 14] = ((row * 53 + 4) & 0xFF) as u8;
            rom[base + 15] = 0x04;
        }

        let spans = scan_sorted_ptr_spans(&rom);
        assert!(
            spans
                .iter()
                .any(|s| s.offset == 0x1000 && s.kind == SortedPtrSpanKind::Tilemap),
            "expected Tilemap at 0x1000, got {spans:?}"
        );
        assert!(
            spans
                .iter()
                .any(|s| s.offset == 0x2000 && s.kind == SortedPtrSpanKind::DataTable),
            "expected DataTable at 0x2000, got {spans:?}"
        );
    }

    #[test]
    fn header_prefixed_20b_and_sibling_consensus_recovers_short_sprites() {
        let mut rom = vec![0xFFu8; 0x8000];
        // Build 7 contiguous entries starting at 0x2000, each prefixed with a 20-byte descriptor header.
        // Entries 0..5 have 4 4bpp tiles (128B); entries 5..7 have 1 sparse 4bpp tile (32B, below standalone 64B min).
        let mut bounds = Vec::new();
        let mut cur = 0x2000usize;
        for i in 0..7usize {
            bounds.push(cur);
            // 20-byte descriptor header: (w, h, bpp, flags, ...)
            write_u32(&mut rom, cur, 16);
            write_u32(&mut rom, cur + 4, 16);
            write_u32(&mut rom, cur + 8, 4);
            write_u32(&mut rom, cur + 12, i as u32);
            write_u32(&mut rom, cur + 16, 0x0001_0002);
            let n_tiles = if i < 5 { 4 } else { 1 };
            for t in 0..n_tiles {
                let tile = make_4bpp_tile((i * 4 + t) as u8);
                rom[cur + 20 + t * 32..cur + 20 + (t + 1) * 32].copy_from_slice(&tile);
            }
            cur += 20 + n_tiles * 32;
        }
        bounds.push(cur);

        // Write non-monotonic pointer table at 0x0400 referencing all 8 bounds
        let order = [3usize, 0, 6, 1, 5, 2, 4, 7];
        for (slot, &idx) in order.iter().enumerate() {
            write_ptr(&mut rom, 0x0400 + slot * 4, bounds[idx]);
        }

        let spans = scan_sorted_ptr_spans(&rom);
        // All 7 payloads (starting at bounds[i] + 20) should be classified as Tiles4bpp!
        for (i, &bound) in bounds.iter().enumerate().take(7) {
            let expected_off = bound + 20;
            let expected_len = if i < 5 { 128 } else { 32 };
            assert!(
                spans.iter().any(|s| s.offset == expected_off
                    && s.size == expected_len
                    && s.kind == SortedPtrSpanKind::Tiles4bpp),
                "expected sibling {i} Tiles4bpp at 0x{expected_off:x} ({expected_len}B), got {spans:?}"
            );
        }
    }
}
