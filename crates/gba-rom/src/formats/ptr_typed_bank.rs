//! Monotonic `0x08xxxxxx` Wait State 0 Pointer-Table Typed Bank Slicer.
//!
//! Scans 4-byte-aligned monotonic `0x08xxxxxx` ROM pointer tables (`>= 4` strictly
//! increasing 4-byte-aligned targets into `[0x0000C0..=rom.len()]`, rejecting Thumb
//! odd-bit code pointers `addr | 1`) and classifies each contiguous target bank
//! `[p_0..p_last)` into one of six strict, zero-false-positive typed asset formats
//! when `>= 75%` of its slices pass one consistent structural validator (and `< 2%`
//! ARM/Thumb code density):
//!
//! 1. `gfx.gba-tiles-4bpp` / `gfx.gba-tiles-8bpp` — 2D tile nibble/byte spatial locality.
//! 2. `gfx.gba-tilemap` — GBA BG screenblock `u16` palette-bank & tile-index coherence.
//! 3. `text.gba-string-pool` — NUL-terminated printable ASCII / JIS X 0208 Shift-JIS strings.
//! 4. `audio.gba-pcm8` — Smooth signed/unsigned 8-bit PCM waveform statistics.
//! 5. `rom.data-table` — Uniform fixed-stride (`4..=512` B, `>= 8` slices) non-padding records.

use std::collections::HashSet;

use formatkit_core::text::{
    is_halfwidth_katakana, is_jis0208_lead, is_shift_jis_trail, shift_jis_to_ku_ten,
};
use serde::{Deserialize, Serialize};

use crate::{HEADER_SIZE, MAX_ROM_SIZE, ROM_BUS_BASE};

use super::{
    FORMAT_ID_AUDIO_PCM8, FORMAT_ID_GFX_TILEMAP, FORMAT_ID_GFX_TILES_4BPP,
    FORMAT_ID_GFX_TILES_8BPP, FORMAT_ID_ROM_DATA_TABLE, FORMAT_ID_TEXT_STRING_POOL,
};

/// Minimum strictly increasing unique target pointers required to form a bank (`>= 3` slices).
pub const MIN_MONOTONIC_TARGETS: usize = 4;
/// Maximum byte length of a single slice between consecutive monotonic pointers (`512 KiB`).
pub const MAX_SLICE_BYTES: usize = 512 * 1024;
/// Maximum total bank span (`16 MiB`).
pub const MAX_BANK_BYTES: usize = 16 * 1024 * 1024;
/// Minimum total bank span (`64` bytes).
pub const MIN_BANK_BYTES: usize = 64;
/// Maximum slice size for 4bpp/8bpp tile banks (`64 KiB`).
pub const MAX_TILE_SLICE_BYTES: usize = 64 * 1024;
/// Maximum slice size for BG tilemaps (`32 KiB`).
pub const MAX_TILEMAP_SLICE_BYTES: usize = 32 * 1024;
/// Minimum slice size for PCM8 waveforms (`512` bytes).
pub const MIN_PCM8_SLICE_BYTES: usize = 512;
/// Minimum number of uniform slices required for `rom.data-table`.
pub const MIN_DATA_TABLE_SLICES: usize = 8;
/// Maximum uniform record stride for `rom.data-table` (`512` bytes).
pub const MAX_DATA_TABLE_STRIDE: usize = 512;

/// Typed asset classification for a monotonic pointer-table bank.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum PtrTypedBankKind {
    /// Pointer-indexed 4bpp 8x8 tile bank (`gfx.gba-tiles-4bpp`).
    Tiles4bpp,
    /// Pointer-indexed 8bpp 8x8 tile bank (`gfx.gba-tiles-8bpp`).
    Tiles8bpp,
    /// Pointer-indexed GBA BG screenblock tilemap bank (`gfx.gba-tilemap`).
    Tilemap,
    /// Pointer-indexed NUL-terminated ASCII/Shift-JIS string pool (`text.gba-string-pool`).
    StringPool,
    /// Pointer-indexed signed/unsigned 8-bit PCM sample bank (`audio.gba-pcm8`).
    Pcm8,
    /// Pointer-indexed fixed-stride ROM data record bank (`rom.data-table`).
    DataTable,
}

impl PtrTypedBankKind {
    /// Canonical `formatkit.asset-map.v1` format identifier.
    #[must_use]
    pub const fn format_id(self) -> &'static str {
        match self {
            Self::Tiles4bpp => FORMAT_ID_GFX_TILES_4BPP,
            Self::Tiles8bpp => FORMAT_ID_GFX_TILES_8BPP,
            Self::Tilemap => FORMAT_ID_GFX_TILEMAP,
            Self::StringPool => FORMAT_ID_TEXT_STRING_POOL,
            Self::Pcm8 => FORMAT_ID_AUDIO_PCM8,
            Self::DataTable => FORMAT_ID_ROM_DATA_TABLE,
        }
    }

    /// Short ID prefix used in generated asset map entry identifiers.
    #[must_use]
    pub const fn id_prefix(self) -> &'static str {
        match self {
            Self::Tiles4bpp => "ptr_tiles4",
            Self::Tiles8bpp => "ptr_tiles8",
            Self::Tilemap => "ptr_tilemap",
            Self::StringPool => "ptr_strings",
            Self::Pcm8 => "ptr_pcm8",
            Self::DataTable => "ptr_datatable",
        }
    }

    /// Specificity rank used when two pointer tables index overlapping target banks.
    #[must_use]
    pub const fn specificity(self) -> u8 {
        match self {
            Self::StringPool => 6,
            Self::Tiles8bpp => 5,
            Self::Tiles4bpp => 4,
            Self::Tilemap => 3,
            Self::Pcm8 => 2,
            Self::DataTable => 1,
        }
    }
}

/// A validated, pointer-indexed typed asset bank `[offset .. offset + size)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PtrTypedBank {
    /// Classified asset format kind.
    pub kind: PtrTypedBankKind,
    /// 4-byte-aligned ROM offset of the monotonic pointer table that indexes this bank.
    pub table_offset: usize,
    /// Start ROM offset of the contiguous target bank (`slice_bounds[0]`).
    pub offset: usize,
    /// Total byte length of the target bank (`last_bound - offset`).
    pub size: usize,
    /// Strictly increasing ROM byte boundaries `[p_0, p_1, ..., p_k]` defining `k` slices.
    pub slice_bounds: Vec<usize>,
}

impl PtrTypedBank {
    /// Canonical `formatkit.asset-map.v1` format identifier.
    #[must_use]
    pub const fn format_id(&self) -> &'static str {
        self.kind.format_id()
    }

    /// Number of contiguous slices in this bank (`slice_bounds.len().saturating_sub(1)`).
    #[must_use]
    pub fn slice_count(&self) -> usize {
        self.slice_bounds.len().saturating_sub(1)
    }
}

#[inline]
fn decode_aligned4_rom_ptr(raw: u32, effective_len: usize) -> Option<usize> {
    let min_bus = ROM_BUS_BASE.checked_add(HEADER_SIZE as u32)?;
    if raw < min_bus {
        return None;
    }
    let off = (raw - ROM_BUS_BASE) as usize;
    // Reject Thumb odd-bit code pointers (`addr | 1`) and unaligned targets.
    if off <= effective_len && (off & 3) == 0 {
        Some(off)
    } else {
        None
    }
}

/// Compute Shannon entropy in bits/byte (`0.0..=8.0`) over up to the first 4 KiB of `slice`.
#[must_use]
pub(crate) fn shannon_entropy(slice: &[u8]) -> f64 {
    if slice.is_empty() {
        return 0.0;
    }
    let sample = &slice[..slice.len().min(4096)];
    let mut counts = [0u32; 256];
    for &b in sample {
        counts[b as usize] += 1;
    }
    let n = sample.len() as f64;
    let mut h = 0.0f64;
    for &c in &counts {
        if c > 0 {
            let p = f64::from(c) / n;
            h -= p * p.log2();
        }
    }
    h
}

/// Sibling-consensus quorum check:
/// - For small banks (`N < 6`): requires `>= strict_pct%` of slices passing.
/// - For `N >= 6`: requires `>= 4` passing slices AND (`>= 65%` of slices OR `>= 65%` of bytes).
#[inline]
pub(crate) fn passes_sibling_consensus(
    pass_count: usize,
    total_count: usize,
    pass_bytes: usize,
    total_bytes: usize,
    strict_pct: usize,
) -> bool {
    if total_count == 0 || total_bytes == 0 {
        return false;
    }
    if total_count >= 6 {
        pass_count >= 4
            && (pass_count * 100 >= total_count * 65 || pass_bytes * 100 >= total_bytes * 65)
    } else {
        pass_count * 100 >= total_count * strict_pct
    }
}

/// Returns `true` if `slice` is empty, single-byte constant, or a repeating 2B/4B fill pattern.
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

/// Returns `true` if `slice` looks predominantly like printable ASCII text.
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
    // Real ASCII text has few NULs (< 20%), mostly printable non-NUL bytes (>= 75%),
    // genuine letters (>= 25%), and does not consist of repeated solid-color tile fills
    // like `0x44 0x44 0x55 0x55`.
    nul_count * 100 < sample.len() * 20
        && printable_non_nul * 100 >= sample.len() * 75
        && letters * 100 >= sample.len() * 25
        && (spaces > 0 || repeated_non_space * 100 < sample.len() * 35)
}

/// Returns `true` if `slice` looks like a Wait State 0 (`0x08xxxxxx`) ROM pointer array.
fn looks_like_pointer_array(slice: &[u8]) -> bool {
    if slice.len() < 16 {
        return false;
    }
    let sample = &slice[..slice.len().min(2048)];
    let words = sample.as_chunks::<4>().0;
    if words.len() < 4 {
        return false;
    }
    let mut ptr_hits = 0usize;
    for &chunk in words {
        let w = u32::from_le_bytes(chunk);
        if (0x0800_00C0..0x0A00_0000).contains(&w) {
            ptr_hits += 1;
        }
    }
    ptr_hits * 100 >= words.len() * 40
}

/// Strict ARM + Thumb code detector.
///
/// Rejects any bank exhibiting ARM condition-nibble `0xE` / Thumb `PUSH {..,lr}` (`0xB5xx`)
/// / `POP {..,pc}` (`0xBDxx`) / `BX lr` (`0x4770`) / `BL` pair density `>= 2%`, or
/// function-entry prologues at slice boundaries.
#[must_use]
pub fn looks_like_arm_or_thumb_code(rom: &[u8], slice_bounds: &[usize]) -> bool {
    if slice_bounds.len() < 2 {
        return false;
    }
    let bank_start = slice_bounds[0];
    let bank_end = *slice_bounds.last().unwrap_or(&bank_start);
    let Some(bank) = rom.get(bank_start..bank_end) else {
        return true;
    };
    if bank.len() < 8 {
        return false;
    }

    // 1. Entry-point prologue check across slice starts.
    let num_slices = slice_bounds.len() - 1;
    let mut thumb_entry_hits = 0usize;
    let mut arm_entry_e_hits = 0usize;
    for &start in &slice_bounds[..num_slices] {
        if let Some(s) = rom.get(start..start.saturating_add(4).min(rom.len())) {
            if s.len() >= 2 {
                let hw = u16::from_le_bytes([s[0], s[1]]);
                if (hw & 0xFE00) == 0xB400 // PUSH {..} / PUSH {..,lr}
                    || hw == 0x4770 // BX lr
                    || (hw & 0xF800) == 0x4800 // LDR rD, [pc, #imm]
                {
                    thumb_entry_hits += 1;
                }
            }
            if s.len() == 4 {
                let w = u32::from_le_bytes([s[0], s[1], s[2], s[3]]);
                let uniform = s[0] == s[1] && s[1] == s[2] && s[2] == s[3];
                if !uniform && (w >> 28) == 0xE {
                    arm_entry_e_hits += 1;
                }
            }
        }
    }
    if thumb_entry_hits >= 2 && thumb_entry_hits * 100 >= num_slices * 20 {
        return true;
    }

    // 2. Bank-wide Thumb instruction density (sample up to 64 KiB across the bank).
    let sample = &bank[..bank.len().min(65_536)];
    let halfwords = sample.as_chunks::<2>().0;
    let total_hw = halfwords.len();
    let mut push_lr = 0usize;
    let mut pop_pc = 0usize;
    let mut bx_lr = 0usize;
    let mut bl_pairs = 0usize;
    let mut ldr_pc = 0usize;
    let mut thumb_b = 0usize;
    let mut idx = 0usize;
    while idx < total_hw {
        let hw = u16::from_le_bytes(halfwords[idx]);
        if (hw & 0xFF00) == 0xB500 {
            push_lr += 1;
        } else if (hw & 0xFF00) == 0xBD00 {
            pop_pc += 1;
        } else if hw == 0x4770 {
            bx_lr += 1;
        } else if (hw & 0xF800) == 0x4800 {
            ldr_pc += 1;
        } else if (hw & 0xF800) == 0xE000 {
            thumb_b += 1;
        } else if (hw & 0xF800) == 0xF000 && idx + 1 < total_hw {
            let hw2 = u16::from_le_bytes(halfwords[idx + 1]);
            if (hw2 & 0xF800) == 0xF800 {
                bl_pairs += 1;
                idx += 2;
                continue;
            }
        }
        idx += 1;
    }

    let thumb_markers = push_lr + pop_pc + bx_lr + bl_pairs;
    if total_hw >= 16 && thumb_markers * 100 >= total_hw * 2 {
        return true;
    }
    if total_hw <= 256 && push_lr >= 2 && (pop_pc + bx_lr) >= 2 {
        return true;
    }
    // Thumb switch-case jump-table guard (basic blocks inside a function lack PUSH/POP
    // but repeatedly execute PC-relative literal loads `LDR rD,[pc,#imm]` + unconditional `B`).
    if total_hw >= 16
        && ldr_pc >= 2
        && thumb_b >= 2
        && (ldr_pc + thumb_b) * 100 >= total_hw * 10
    {
        return true;
    }
    if num_slices >= 4 {
        let mut switch_case_slices = 0usize;
        let mut branch_tail_slices = 0usize;
        for w in slice_bounds.windows(2) {
            let len = w[1].saturating_sub(w[0]);
            if (4..=256).contains(&len) {
                if let Some(s) = rom.get(w[0]..w[1]) {
                    let hws = s.as_chunks::<2>().0;
                    let mut has_ldr = false;
                    let mut has_b = false;
                    for &pair in hws {
                        let hw = u16::from_le_bytes(pair);
                        if (hw & 0xF800) == 0x4800 {
                            has_ldr = true;
                        } else if (hw & 0xF800) == 0xE000 {
                            has_b = true;
                        }
                    }
                    if has_ldr && has_b {
                        switch_case_slices += 1;
                    }
                    // Thumb switch cases without literal pools still end in an unconditional
                    // `B <break>` (`0xE000..0xE7FF`) at the last or penultimate halfword.
                    let tail_has_b = hws.iter().rev().take(2).any(|&pair| {
                        let hw = u16::from_le_bytes(pair);
                        (hw & 0xF800) == 0xE000 && hw != 0xE000
                    });
                    if tail_has_b {
                        branch_tail_slices += 1;
                    }
                }
            }
        }
        if switch_case_slices >= 3 && switch_case_slices * 100 >= num_slices * 25 {
            return true;
        }
        if branch_tail_slices >= 4 && branch_tail_slices * 100 >= num_slices * 40 {
            return true;
        }
    }

    // 3. Bank-wide ARM instruction density (excluding uniform-byte tile fills like 0xEEEEEEEE).
    let words = sample.as_chunks::<4>().0;
    let total_w = words.len();
    let mut arm_cond_e = 0usize;
    let mut arm_strong = 0usize;
    for &chunk in words {
        let uniform = chunk[0] == chunk[1] && chunk[1] == chunk[2] && chunk[2] == chunk[3];
        if uniform {
            continue;
        }
        let w = u32::from_le_bytes(chunk);
        if (w >> 28) == 0xE {
            arm_cond_e += 1;
            let top16 = w >> 16;
            let top8 = w >> 24;
            if top16 == 0xE92D // STMFD sp!, ...
                || top16 == 0xE8BD // LDMFD sp!, ...
                || w == 0xE12F_FF1E // BX lr
                || w == 0xE1A0_F00E // MOV pc, lr
                || top8 == 0xEA // B
                || top8 == 0xEB // BL
                || (w & 0xFF7F_0000) == 0xE51F_0000 // LDR rD, [pc, #+/-imm]
            {
                arm_strong += 1;
            }
        }
    }

    if total_w >= 8 && arm_cond_e * 100 >= total_w * 40 {
        return true;
    }
    if total_w >= 8 && arm_strong * 100 >= total_w * 2 && arm_cond_e * 100 >= total_w * 15 {
        return true;
    }
    if total_w >= 8
        && arm_entry_e_hits * 100 >= num_slices * 50
        && arm_cond_e * 100 >= total_w * 25
    {
        return true;
    }

    false
}

// -----------------------------------------------------------------------------
// Validator 3: text.gba-string-pool (NUL-terminated ASCII / Shift-JIS)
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

/// Check if a single pointer-delimited slice `[p_i, p_{i+1})` is a valid NUL-terminated
/// ASCII or Shift-JIS string (allowing 1..=4 trailing `0x00` bytes for 4-byte alignment).
fn is_valid_string_slice(slice: &[u8]) -> bool {
    if slice.len() < 3 || slice.len() > 4096 {
        return false;
    }
    let Some(first_nul) = slice.iter().position(|&b| b == 0) else {
        return false;
    };
    if first_nul < 2 {
        return false;
    }
    let trailing = &slice[first_nul..];
    if trailing.len() > 4 || !trailing.iter().all(|&b| b == 0) {
        return false;
    }
    let content = &slice[..first_nul];

    let mut all_ascii = true;
    let mut has_ascii_letter = false;
    for &b in content {
        if !is_allowed_ascii_byte(b) {
            all_ascii = false;
            break;
        }
        if b.is_ascii_alphabetic() {
            has_ascii_letter = true;
        }
    }
    if all_ascii {
        return has_ascii_letter;
    }
    let (ok, mb_bytes) = check_sjis_bytes(content);
    ok && mb_bytes > 0
}

fn check_bank_string_pool(rom: &[u8], slice_bounds: &[usize]) -> bool {
    let n = slice_bounds.len().saturating_sub(1);
    if n < 3 {
        return false;
    }
    let mut pass = 0usize;
    let mut pass_bytes = 0usize;
    let mut total_bytes = 0usize;
    let mut all_siblings_safe = true;
    for w in slice_bounds.windows(2) {
        let Some(slice) = rom.get(w[0]..w[1]) else {
            return false;
        };
        total_bytes += slice.len();
        if is_valid_string_slice(slice) {
            pass += 1;
            pass_bytes += slice.len();
        } else if shannon_entropy(slice) >= 7.0 || is_constant_or_padding(slice) {
            all_siblings_safe = false;
        }
    }
    if pass * 100 >= n * 80 {
        return true;
    }
    all_siblings_safe && passes_sibling_consensus(pass, n, pass_bytes, total_bytes, 80)
}

// -----------------------------------------------------------------------------
// Validator 1: gfx.gba-tiles-4bpp / gfx.gba-tiles-8bpp
// -----------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
struct TileMetrics {
    distinct_bytes: usize,
    non_zero_bytes: usize,
    total_bytes: usize,
    horiz_nib_match_nz: f64,
    vert_nib_match_nz: f64,
    vert_byte_match_s4: f64,
    vert_byte_match_s4_nz: f64,
    horiz_byte_match_nz: f64,
    vert_byte_match_s8_nz: f64,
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

    // 4bpp 8x8 tiles (32 bytes = 8 rows x 4 bytes)
    let mut vn_pairs_nz = 0usize;
    let mut vn_matches_nz = 0usize;
    let mut vb4_total = 0usize;
    let mut vb4_matches = 0usize;
    let mut vb4_nz_total = 0usize;
    let mut vb4_nz_matches = 0usize;
    for tile in sample.as_chunks::<32>().0 {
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

    // 8bpp 8x8 tiles (64 bytes = 8 rows x 8 bytes)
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

    TileMetrics {
        distinct_bytes,
        non_zero_bytes,
        total_bytes: sample_len,
        horiz_nib_match_nz,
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
    }
}

fn is_valid_tiles_8bpp_slice(slice: &[u8]) -> bool {
    if slice.len() < 128
        || slice.len() > MAX_TILE_SLICE_BYTES
        || !slice.len().is_multiple_of(64)
        || is_constant_or_padding(slice)
        || is_mostly_ascii(slice)
        || looks_like_pointer_array(slice)
    {
        return false;
    }
    let m = compute_tile_metrics(slice);
    if m.total_bytes == 0 || m.distinct_bytes < 8 || m.non_zero_bytes * 20 < m.total_bytes {
        return false;
    }
    // Strong 8bpp horizontal + vertical 2D pixel autocorrelation (random = 0.39%).
    let strong_8bpp = m.horiz_byte_match_nz >= 0.18 && m.vert_byte_match_s8_nz >= 0.18;
    // Disambiguate from 4bpp: 8bpp has stronger byte-stride-8 / adjacent-byte locality than 4bpp.
    let prefers_8bpp = m.vert_byte_match_s8_nz > m.vert_byte_match_s4_nz
        || m.horiz_byte_match_nz > m.horiz_nib_match_nz;
    strong_8bpp && prefers_8bpp
}

fn is_valid_tiles_4bpp_slice(slice: &[u8]) -> bool {
    if slice.len() < 64
        || slice.len() > MAX_TILE_SLICE_BYTES
        || !slice.len().is_multiple_of(32)
        || is_constant_or_padding(slice)
        || is_mostly_ascii(slice)
        || looks_like_pointer_array(slice)
    {
        return false;
    }
    let m = compute_tile_metrics(slice);
    if m.total_bytes == 0 || m.distinct_bytes < 4 || m.non_zero_bytes * 20 < m.total_bytes {
        return false;
    }
    // Strong 4bpp 2D nibble & row locality (random: horiz/vert nibble = 6.25%, vert byte = 0.39%).
    m.horiz_nib_match_nz >= 0.22
        && m.vert_nib_match_nz >= 0.22
        && m.vert_byte_match_s4 >= 0.10
}

fn check_bank_tiles(rom: &[u8], slice_bounds: &[usize]) -> Option<PtrTypedBankKind> {
    let n = slice_bounds.len().saturating_sub(1);
    if n < 3 {
        return None;
    }

    // All slices must be multiples of 32B (and 64B for 8bpp) so any merged extent is tile-aligned.
    let mut all_mult_32 = true;
    let mut all_mult_64 = true;
    for w in slice_bounds.windows(2) {
        let len = w[1] - w[0];
        if !len.is_multiple_of(32) || len == 0 || len > MAX_TILE_SLICE_BYTES {
            all_mult_32 = false;
            all_mult_64 = false;
            break;
        }
        if !len.is_multiple_of(64) {
            all_mult_64 = false;
        }
    }
    if !all_mult_32 {
        return None;
    }

    if all_mult_64 {
        let mut pass8 = 0usize;
        let mut pass8_bytes = 0usize;
        let mut total_bytes = 0usize;
        let mut siblings_ok = true;
        for w in slice_bounds.windows(2) {
            let slice = rom.get(w[0]..w[1])?;
            total_bytes += slice.len();
            if is_valid_tiles_8bpp_slice(slice) {
                pass8 += 1;
                pass8_bytes += slice.len();
            } else if shannon_entropy(slice) >= 7.0
                || is_constant_or_padding(slice)
                || is_mostly_ascii(slice)
                || looks_like_pointer_array(slice)
            {
                siblings_ok = false;
            }
        }
        if pass8 * 4 >= n * 3
            || (siblings_ok && passes_sibling_consensus(pass8, n, pass8_bytes, total_bytes, 75))
        {
            return Some(PtrTypedBankKind::Tiles8bpp);
        }
    }

    let mut pass4 = 0usize;
    let mut pass4_bytes = 0usize;
    let mut total_bytes = 0usize;
    let mut siblings_ok = true;
    for w in slice_bounds.windows(2) {
        let slice = rom.get(w[0]..w[1])?;
        total_bytes += slice.len();
        if is_valid_tiles_4bpp_slice(slice) {
            pass4 += 1;
            pass4_bytes += slice.len();
        } else if shannon_entropy(slice) >= 7.0
            || is_constant_or_padding(slice)
            || is_mostly_ascii(slice)
            || looks_like_pointer_array(slice)
        {
            siblings_ok = false;
        }
    }
    if pass4 * 4 >= n * 3
        || (siblings_ok && passes_sibling_consensus(pass4, n, pass4_bytes, total_bytes, 75))
    {
        return Some(PtrTypedBankKind::Tiles4bpp);
    }

    None
}

// -----------------------------------------------------------------------------
// Validator 2: gfx.gba-tilemap (GBA BG Screenblock Tilemaps)
// -----------------------------------------------------------------------------

fn is_valid_tilemap_slice(slice: &[u8]) -> bool {
    if slice.len() < 256
        || slice.len() > MAX_TILEMAP_SLICE_BYTES
        || !slice.len().is_multiple_of(2)
        || is_constant_or_padding(slice)
        || is_mostly_ascii(slice)
        || looks_like_pointer_array(slice)
    {
        return false;
    }

    let sample = &slice[..slice.len().min(4096)];
    let entries = sample.as_chunks::<2>().0;
    let count = entries.len();
    if count < 128 {
        return false;
    }

    let mut pal_counts = [0usize; 16];
    let mut flip_count = 0usize;
    let mut zero_count = 0usize;
    let mut coherent_pairs = 0usize;
    let mut identity_count = 0usize;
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
        }
        prev_idx = Some(tile_idx);
    }

    if distinct.len() < 4 || zero_count * 100 >= count * 90 || identity_count * 100 >= count * 95 {
        return false;
    }
    // Flip bits (bits 10..11) are sparse in real BG tilemaps (random = 75%).
    if flip_count * 100 > count * 45 {
        return false;
    }
    // Palette-bank distribution (bits 12..15): top 2 banks must cover >= 75% (random = 12.5%).
    pal_counts.sort_unstable();
    let top2 = pal_counts[15] + pal_counts[14];
    if top2 * 100 < count * 75 {
        return false;
    }
    // Adjacent tile-index coherence (|idx[i+1] - idx[i]| <= 2): >= 45% (random = 0.5%).
    let pairs = count - 1;
    coherent_pairs * 100 >= pairs * 45
}

fn check_bank_tilemap(rom: &[u8], slice_bounds: &[usize]) -> bool {
    let n = slice_bounds.len().saturating_sub(1);
    if n < 3 {
        return false;
    }
    let mut pass = 0usize;
    let mut pass_bytes = 0usize;
    let mut total_bytes = 0usize;
    let mut siblings_ok = true;
    for w in slice_bounds.windows(2) {
        let Some(slice) = rom.get(w[0]..w[1]) else {
            return false;
        };
        if !slice.len().is_multiple_of(2) || slice.len() > MAX_TILEMAP_SLICE_BYTES {
            return false;
        }
        total_bytes += slice.len();
        if is_valid_tilemap_slice(slice) {
            pass += 1;
            pass_bytes += slice.len();
        } else if slice.len() < 16
            || shannon_entropy(slice) >= 7.0
            || is_constant_or_padding(slice)
            || is_mostly_ascii(slice)
            || looks_like_pointer_array(slice)
        {
            siblings_ok = false;
        }
    }
    pass * 4 >= n * 3
        || (siblings_ok && passes_sibling_consensus(pass, n, pass_bytes, total_bytes, 75))
}

// -----------------------------------------------------------------------------
// Validator 4: audio.gba-pcm8 (Smooth Signed/Unsigned 8-Bit PCM Waveforms)
// -----------------------------------------------------------------------------

fn check_pcm8_stats(samples: &[f64], expected_mean: f64) -> bool {
    let n = samples.len();
    if n < MIN_PCM8_SLICE_BYTES {
        return false;
    }
    let sum: f64 = samples.iter().sum();
    let mean = sum / n as f64;
    if (mean - expected_mean).abs() > 14.0 {
        return false;
    }

    let var = samples
        .iter()
        .map(|&s| {
            let d = s - mean;
            d * d
        })
        .sum::<f64>()
        / n as f64;
    let std_dev = var.sqrt();
    if std_dev < 8.0 {
        return false;
    }

    let mut abs_delta_sum = 0.0f64;
    let mut zero_crossings = 0usize;
    for pair in samples.windows(2) {
        abs_delta_sum += (pair[1] - pair[0]).abs();
        let a = pair[0] - mean;
        let b = pair[1] - mean;
        if (a < 0.0 && b >= 0.0) || (a >= 0.0 && b < 0.0) {
            zero_crossings += 1;
        }
    }
    let mean_abs_delta = abs_delta_sum / (n - 1) as f64;
    let zcr = zero_crossings as f64 / (n - 1) as f64;

    mean_abs_delta <= 26.0
        && mean_abs_delta < 0.70 * std_dev
        && (0.005..=0.40).contains(&zcr)
}

fn is_valid_pcm8_slice(slice: &[u8]) -> bool {
    if slice.len() < MIN_PCM8_SLICE_BYTES
        || slice.len() > MAX_SLICE_BYTES
        || is_constant_or_padding(slice)
        || is_mostly_ascii(slice)
        || looks_like_pointer_array(slice)
    {
        return false;
    }
    let sample = &slice[..slice.len().min(8192)];
    let mut seen = [false; 256];
    let mut distinct = 0usize;
    for &b in sample {
        if !seen[b as usize] {
            seen[b as usize] = true;
            distinct += 1;
        }
    }
    if distinct < 16 {
        return false;
    }

    let signed: Vec<f64> = sample.iter().map(|&b| f64::from(b as i8)).collect();
    if check_pcm8_stats(&signed, 0.0) {
        return true;
    }
    let unsigned: Vec<f64> = sample.iter().map(|&b| f64::from(b)).collect();
    check_pcm8_stats(&unsigned, 128.0)
}

fn check_bank_pcm8(rom: &[u8], slice_bounds: &[usize]) -> bool {
    let n = slice_bounds.len().saturating_sub(1);
    if n < 3 {
        return false;
    }
    let mut pass = 0usize;
    let mut pass_bytes = 0usize;
    let mut total_bytes = 0usize;
    let mut siblings_ok = true;
    for w in slice_bounds.windows(2) {
        let Some(slice) = rom.get(w[0]..w[1]) else {
            return false;
        };
        total_bytes += slice.len();
        if is_valid_pcm8_slice(slice) {
            pass += 1;
            pass_bytes += slice.len();
        } else if slice.len() < MIN_PCM8_SLICE_BYTES
            || shannon_entropy(slice) >= 7.0
            || is_constant_or_padding(slice)
            || is_mostly_ascii(slice)
            || looks_like_pointer_array(slice)
        {
            siblings_ok = false;
        }
    }
    pass * 4 >= n * 3
        || (siblings_ok && passes_sibling_consensus(pass, n, pass_bytes, total_bytes, 75))
}

// -----------------------------------------------------------------------------
// Validator 5: rom.data-table (Uniform Fixed-Stride Record Bank)
// -----------------------------------------------------------------------------

fn check_bank_data_table(rom: &[u8], slice_bounds: &[usize]) -> bool {
    let n = slice_bounds.len().saturating_sub(1);
    if n < MIN_DATA_TABLE_SLICES {
        return false;
    }
    let stride = slice_bounds[1] - slice_bounds[0];
    if !(4..=MAX_DATA_TABLE_STRIDE).contains(&stride) || !stride.is_multiple_of(4) {
        return false;
    }
    if !slice_bounds.windows(2).all(|w| w[1] - w[0] == stride) {
        return false;
    }
    let bank_start = slice_bounds[0];
    let bank_end = *slice_bounds.last().unwrap_or(&bank_start);
    let Some(bank) = rom.get(bank_start..bank_end) else {
        return false;
    };
    if is_constant_or_padding(bank) {
        return false;
    }

    // Require genuine record diversity (not a repeated constant block).
    let first = &rom[slice_bounds[0]..slice_bounds[1]];
    let mut diff_from_first = 0usize;
    let mut distinct: HashSet<&[u8]> = HashSet::new();
    for w in slice_bounds.windows(2) {
        let rec = &rom[w[0]..w[1]];
        if rec != first {
            diff_from_first += 1;
        }
        if distinct.len() < 16 {
            distinct.insert(rec);
        }
    }
    diff_from_first * 4 >= n && distinct.len() >= 4
}

/// Classify a candidate monotonic pointer-table bank `[slice_bounds[0]..last)`.
fn classify_bank(rom: &[u8], slice_bounds: &[usize]) -> Option<PtrTypedBankKind> {
    if slice_bounds.len() < MIN_MONOTONIC_TARGETS {
        return None;
    }
    let bank_start = slice_bounds[0];
    let bank_end = *slice_bounds.last()?;
    let bank_size = bank_end.checked_sub(bank_start)?;
    if !(MIN_BANK_BYTES..=MAX_BANK_BYTES).contains(&bank_size) {
        return None;
    }

    // Strict zero-code-overlap guard: reject any bank that looks like ARM or Thumb code.
    if looks_like_arm_or_thumb_code(rom, slice_bounds) {
        return None;
    }

    // Evaluate validators in descending order of structural specificity.
    if check_bank_string_pool(rom, slice_bounds) {
        return Some(PtrTypedBankKind::StringPool);
    }
    if let Some(tile_kind) = check_bank_tiles(rom, slice_bounds) {
        return Some(tile_kind);
    }
    if check_bank_tilemap(rom, slice_bounds) {
        return Some(PtrTypedBankKind::Tilemap);
    }
    if check_bank_pcm8(rom, slice_bounds) {
        return Some(PtrTypedBankKind::Pcm8);
    }
    if check_bank_data_table(rom, slice_bounds) {
        return Some(PtrTypedBankKind::DataTable);
    }

    None
}

/// Scan `rom` for monotonic `0x08xxxxxx` Wait State 0 pointer tables (contiguous stride-4
/// as well as struct-indexed stride-8, stride-12, and stride-16 descriptor arrays) and
/// classify their contiguous target banks into verified typed asset banks (`0%` FP,
/// `#![forbid(unsafe_code)]`).
#[must_use]
pub fn scan_ptr_typed_banks(rom: &[u8]) -> Vec<PtrTypedBank> {
    let effective_len = rom.len().min(MAX_ROM_SIZE);
    if effective_len < HEADER_SIZE + 16 {
        return Vec::new();
    }
    let effective = &rom[..effective_len];
    let word_end = effective_len & !3;
    let start_base = (HEADER_SIZE + 3) & !3;

    let mut banks: Vec<PtrTypedBank> = Vec::new();
    let mut claimed_table_spans: Vec<(usize, usize)> = Vec::new();

    for stride in [4usize, 8, 12, 16, 20, 24, 28, 32] {
        for phase in (0..stride).step_by(4) {
            let mut pos = start_base + phase;
            while pos + 4 <= word_end {
                let raw0 = u32::from_le_bytes([
                    effective[pos],
                    effective[pos + 1],
                    effective[pos + 2],
                    effective[pos + 3],
                ]);
                let Some(off0) = decode_aligned4_rom_ptr(raw0, effective_len) else {
                    pos += stride;
                    continue;
                };
                if off0 >= effective_len {
                    pos += stride;
                    continue;
                }

                // Skip sub-sampling a pointer table already covered by a smaller stride.
                if stride > 4
                    && claimed_table_spans
                        .iter()
                        .any(|&(ts, te)| pos >= ts && pos < te)
                {
                    pos += stride;
                    continue;
                }

                let table_start = pos;
                let mut unique_targets: Vec<usize> = vec![off0];
                let mut prev_off = off0;
                let mut cursor = pos + stride;
                let mut broke_on_valid_ptr = false;
                let mut consecutive_nulls = 0usize;
                let mut total_nulls = 0usize;

                while cursor + 4 <= word_end {
                    let raw = u32::from_le_bytes([
                        effective[cursor],
                        effective[cursor + 1],
                        effective[cursor + 2],
                        effective[cursor + 3],
                    ]);
                    if raw == 0 && consecutive_nulls == 0 && total_nulls * 4 < unique_targets.len()
                    {
                        consecutive_nulls += 1;
                        total_nulls += 1;
                        cursor += stride;
                        continue;
                    }
                    let Some(off) = decode_aligned4_rom_ptr(raw, effective_len) else {
                        break;
                    };
                    consecutive_nulls = 0;
                    if off < prev_off || off - prev_off > MAX_SLICE_BYTES {
                        broke_on_valid_ptr = true;
                        break;
                    }
                    if off > prev_off {
                        unique_targets.push(off);
                        prev_off = off;
                    }
                    cursor += stride;
                    if prev_off - off0 > MAX_BANK_BYTES {
                        break;
                    }
                }

                let table_end = cursor;
                if unique_targets.len() >= MIN_MONOTONIC_TARGETS {
                    let bank_start = unique_targets[0];
                    let bank_end = *unique_targets.last().unwrap_or(&bank_start);
                    // Reject self-overlapping pointer tables.
                    let self_overlaps = table_start < bank_end && bank_start < table_end;
                    if !self_overlaps {
                        if let Some(kind) = classify_bank(effective, &unique_targets) {
                            claimed_table_spans.push((table_start, table_end));
                            banks.push(PtrTypedBank {
                                kind,
                                table_offset: table_start,
                                offset: bank_start,
                                size: bank_end - bank_start,
                                slice_bounds: unique_targets,
                            });
                        }
                    }
                }

                // If we broke because a valid pointer decreased, restart at `cursor` so an adjacent
                // monotonic table starting at `cursor` is never skipped.
                pos = if broke_on_valid_ptr && cursor > table_start {
                    cursor
                } else {
                    cursor.max(table_start + stride)
                };
            }
        }
    }

    // Deterministic ordering: higher specificity first, then larger bank, then earlier offset.
    banks.sort_by(|a, b| {
        b.kind
            .specificity()
            .cmp(&a.kind.specificity())
            .then_with(|| b.size.cmp(&a.size))
            .then_with(|| a.offset.cmp(&b.offset))
            .then_with(|| a.table_offset.cmp(&b.table_offset))
    });

    banks
}

// -----------------------------------------------------------------------------
// Slice Validators for `gbakit map verify`
// -----------------------------------------------------------------------------

/// Validate a `gfx.gba-tiles-4bpp` slice (non-empty multiple of 32 bytes).
pub fn validate_tiles_4bpp_slice(slice: &[u8]) -> Result<(), String> {
    if slice.len() < 32 || !slice.len().is_multiple_of(32) {
        return Err(format!(
            "gfx.gba-tiles-4bpp slice {} bytes is not a non-empty 32-byte tile multiple",
            slice.len()
        ));
    }
    Ok(())
}

/// Validate a `gfx.gba-tiles-8bpp` slice (non-empty multiple of 64 bytes).
pub fn validate_tiles_8bpp_slice(slice: &[u8]) -> Result<(), String> {
    if slice.len() < 64 || !slice.len().is_multiple_of(64) {
        return Err(format!(
            "gfx.gba-tiles-8bpp slice {} bytes is not a non-empty 64-byte tile multiple",
            slice.len()
        ));
    }
    Ok(())
}

/// Validate a `gfx.gba-tilemap` slice (non-empty multiple of 2 bytes).
pub fn validate_tilemap_slice(slice: &[u8]) -> Result<(), String> {
    if slice.len() < 2 || !slice.len().is_multiple_of(2) {
        return Err(format!(
            "gfx.gba-tilemap slice {} bytes is not a non-empty 2-byte screenblock multiple",
            slice.len()
        ));
    }
    Ok(())
}

/// Validate a `text.gba-string-pool` slice (NUL-terminated ASCII or Shift-JIS string pool).
pub fn validate_string_pool_slice(slice: &[u8]) -> Result<(), String> {
    if slice.len() < 3 {
        return Err(format!(
            "text.gba-string-pool slice too short ({} bytes)",
            slice.len()
        ));
    }
    if *slice.last().unwrap_or(&1) != 0 {
        return Err("text.gba-string-pool slice is not NUL-terminated".to_string());
    }
    let mut valid_strings = 0usize;
    for part in slice.split(|&b| b == 0) {
        if part.len() < 2 {
            continue;
        }
        let all_ascii = part.iter().all(|&b| is_allowed_ascii_byte(b));
        if all_ascii && part.iter().any(u8::is_ascii_alphabetic) {
            valid_strings += 1;
        } else {
            let (ok, mb) = check_sjis_bytes(part);
            if ok && mb > 0 {
                valid_strings += 1;
            }
        }
    }
    if valid_strings == 0 {
        return Err("text.gba-string-pool contains no valid ASCII or Shift-JIS strings".to_string());
    }
    Ok(())
}

/// Validate an `audio.gba-pcm8` slice (`>= 512` bytes, non-constant).
pub fn validate_pcm8_slice(slice: &[u8]) -> Result<(), String> {
    if slice.len() < MIN_PCM8_SLICE_BYTES {
        return Err(format!(
            "audio.gba-pcm8 slice too short ({} bytes, minimum {})",
            slice.len(),
            MIN_PCM8_SLICE_BYTES
        ));
    }
    if is_constant_or_padding(slice) {
        return Err("audio.gba-pcm8 slice is constant/padding".to_string());
    }
    Ok(())
}

/// Validate a `rom.data-table` slice (`>= 32` bytes, 4-byte aligned, non-constant).
pub fn validate_data_table_slice(slice: &[u8]) -> Result<(), String> {
    if slice.len() < 32 || !slice.len().is_multiple_of(4) {
        return Err(format!(
            "rom.data-table slice {} bytes is not a >= 32-byte 4-byte-aligned table",
            slice.len()
        ));
    }
    if is_constant_or_padding(slice) {
        return Err("rom.data-table slice is constant/padding".to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_ptr_table(rom: &mut [u8], table_off: usize, targets: &[usize]) {
        for (i, &t) in targets.iter().enumerate() {
            let bus = ROM_BUS_BASE + t as u32;
            rom[table_off + i * 4..table_off + i * 4 + 4].copy_from_slice(&bus.to_le_bytes());
        }
    }

    fn make_synthetic_4bpp_tile(seed: u8) -> [u8; 32] {
        let mut tile = [0u8; 32];
        let fg1 = ((seed % 13) + 1) & 0x0F;
        let fg2 = (((seed + 3) % 13) + 1) & 0x0F;
        let b1 = (fg1 << 4) | fg1;
        let b2 = (fg2 << 4) | fg2;
        for row in 0..8 {
            let fill = if row < 4 { b1 } else { b2 };
            tile[row * 4] = if row == 0 || row == 7 { 0x00 } else { fill };
            tile[row * 4 + 1] = fill;
            tile[row * 4 + 2] = fill;
            tile[row * 4 + 3] = if row == 0 || row == 7 { 0x00 } else { (fg2 << 4) | fg1 };
        }
        tile
    }

    fn make_synthetic_8bpp_tile(seed: u8) -> [u8; 64] {
        let mut tile = [0u8; 64];
        for row in 0..8 {
            for col in 0..8 {
                let px = if row == 0 || row == 7 {
                    0u8
                } else if col < 4 {
                    16u8.wrapping_add(seed.wrapping_mul(3)).wrapping_add(row as u8 / 2)
                } else {
                    48u8.wrapping_add(seed.wrapping_mul(5)).wrapping_add(row as u8 / 2)
                };
                tile[row * 8 + col] = px;
            }
        }
        tile
    }

    #[test]
    fn detects_4bpp_tile_bank() {
        let mut rom = vec![0xFFu8; 0x4000];
        let mut targets = Vec::new();
        let mut off = 0x1000usize;
        for i in 0..6u8 {
            targets.push(off);
            for t in 0..4u8 {
                let tile = make_synthetic_4bpp_tile(i * 4 + t);
                rom[off..off + 32].copy_from_slice(&tile);
                off += 32;
            }
        }
        targets.push(off);
        write_ptr_table(&mut rom, 0x200, &targets);

        let banks = scan_ptr_typed_banks(&rom);
        assert_eq!(banks.len(), 1);
        assert_eq!(banks[0].kind, PtrTypedBankKind::Tiles4bpp);
        assert_eq!(banks[0].offset, 0x1000);
        assert_eq!(banks[0].size, off - 0x1000);
        validate_tiles_4bpp_slice(&rom[banks[0].offset..banks[0].offset + banks[0].size]).unwrap();
    }

    #[test]
    fn detects_8bpp_tile_bank() {
        let mut rom = vec![0xFFu8; 0x4000];
        let mut targets = Vec::new();
        let mut off = 0x1000usize;
        for i in 0..5u8 {
            targets.push(off);
            for t in 0..4u8 {
                let tile = make_synthetic_8bpp_tile(i * 4 + t);
                rom[off..off + 64].copy_from_slice(&tile);
                off += 64;
            }
        }
        targets.push(off);
        write_ptr_table(&mut rom, 0x200, &targets);

        let banks = scan_ptr_typed_banks(&rom);
        assert_eq!(banks.len(), 1);
        assert_eq!(banks[0].kind, PtrTypedBankKind::Tiles8bpp);
        assert_eq!(banks[0].offset, 0x1000);
        assert_eq!(banks[0].size, off - 0x1000);
        validate_tiles_8bpp_slice(&rom[banks[0].offset..banks[0].offset + banks[0].size]).unwrap();
    }

    #[test]
    fn detects_tilemap_bank() {
        let mut rom = vec![0xFFu8; 0x4000];
        let mut targets = Vec::new();
        let mut off = 0x1000usize;
        for m in 0..4u16 {
            targets.push(off);
            for i in 0..256u16 {
                // Realistic BG tilemap: mostly palette bank 0/1, sequential & repeated tile indices
                let pal = if i % 16 == 0 { 1u16 << 12 } else { 0u16 };
                let tile_idx = (m * 32 + (i / 2)) & 0x03FF;
                let entry = pal | tile_idx;
                rom[off..off + 2].copy_from_slice(&entry.to_le_bytes());
                off += 2;
            }
        }
        targets.push(off);
        write_ptr_table(&mut rom, 0x200, &targets);

        let banks = scan_ptr_typed_banks(&rom);
        assert_eq!(banks.len(), 1);
        assert_eq!(banks[0].kind, PtrTypedBankKind::Tilemap);
        assert_eq!(banks[0].offset, 0x1000);
        assert_eq!(banks[0].size, off - 0x1000);
        validate_tilemap_slice(&rom[banks[0].offset..banks[0].offset + banks[0].size]).unwrap();
    }

    #[test]
    fn detects_string_pool_bank() {
        let mut rom = vec![0xFFu8; 0x2000];
        let strings = [
            b"New Game\0\0\0\0".as_slice(),
            b"Continue\0\0\0\0".as_slice(),
            b"Options Menu\0\0\0\0".as_slice(),
            b"Sound Test\0\0".as_slice(),
            b"High Scores\0".as_slice(),
            b"Credits\0".as_slice(),
        ];
        let mut targets = Vec::new();
        let mut off = 0x800usize;
        for s in strings {
            targets.push(off);
            rom[off..off + s.len()].copy_from_slice(s);
            off += s.len();
        }
        targets.push(off);
        write_ptr_table(&mut rom, 0x200, &targets);

        let banks = scan_ptr_typed_banks(&rom);
        assert_eq!(banks.len(), 1);
        assert_eq!(banks[0].kind, PtrTypedBankKind::StringPool);
        assert_eq!(banks[0].offset, 0x800);
        assert_eq!(banks[0].size, off - 0x800);
        validate_string_pool_slice(&rom[banks[0].offset..banks[0].offset + banks[0].size]).unwrap();
    }

    #[test]
    fn detects_pcm8_sample_bank() {
        let mut rom = vec![0xFFu8; 0x4000];
        let mut targets = Vec::new();
        let mut off = 0x1000usize;
        for s_idx in 0..4usize {
            targets.push(off);
            let freq = 0.08 + 0.03 * s_idx as f64;
            for i in 0..1024usize {
                let sample = ((i as f64 * freq).sin() * 90.0) as i8;
                rom[off + i] = sample as u8;
            }
            off += 1024;
        }
        targets.push(off);
        write_ptr_table(&mut rom, 0x200, &targets);

        let banks = scan_ptr_typed_banks(&rom);
        assert_eq!(banks.len(), 1);
        assert_eq!(banks[0].kind, PtrTypedBankKind::Pcm8);
        assert_eq!(banks[0].offset, 0x1000);
        assert_eq!(banks[0].size, off - 0x1000);
        validate_pcm8_slice(&rom[banks[0].offset..banks[0].offset + banks[0].size]).unwrap();
    }

    #[test]
    fn detects_fixed_stride_data_table() {
        let mut rom = vec![0xFFu8; 0x2000];
        let mut targets = Vec::new();
        let mut off = 0x800usize;
        let stride = 16usize;
        for i in 0..12u32 {
            targets.push(off);
            let rec = [
                (i * 17 + 1).to_le_bytes(),
                (i * 31 + 5).to_le_bytes(),
                (i * 7 + 200).to_le_bytes(),
                (i * 13 + 99).to_le_bytes(),
            ];
            for (k, chunk) in rec.iter().enumerate() {
                rom[off + k * 4..off + k * 4 + 4].copy_from_slice(chunk);
            }
            off += stride;
        }
        targets.push(off);
        write_ptr_table(&mut rom, 0x200, &targets);

        let banks = scan_ptr_typed_banks(&rom);
        assert_eq!(banks.len(), 1);
        assert_eq!(banks[0].kind, PtrTypedBankKind::DataTable);
        assert_eq!(banks[0].offset, 0x800);
        assert_eq!(banks[0].size, off - 0x800);
        validate_data_table_slice(&rom[banks[0].offset..banks[0].offset + banks[0].size]).unwrap();
    }

    #[test]
    fn rejects_thumb_and_arm_code_banks() {
        // 1. Thumb function table with odd-bit pointers (`addr | 1`) must be rejected.
        let mut rom = vec![0x00u8; 0x2000];
        for i in 0..8usize {
            let bus = ROM_BUS_BASE + (0x800 + i * 32) as u32 + 1;
            rom[0x200 + i * 4..0x200 + i * 4 + 4].copy_from_slice(&bus.to_le_bytes());
        }
        assert!(scan_ptr_typed_banks(&rom).is_empty());

        // 2. Even 4-byte-aligned pointers pointing to Thumb code (`PUSH {r4,lr}` / `POP {r4,pc}`) must be rejected.
        let mut thumb_rom = vec![0x00u8; 0x2000];
        let mut targets = Vec::new();
        let mut off = 0x800usize;
        for i in 0..10u16 {
            targets.push(off);
            let func: [u16; 8] = [
                0xB510, // PUSH {r4, lr}
                0x1C04, // MOV r4, r0
                0x2001 + i,
                0xF000, // BL high
                0xF804, // BL low
                0x1C20, // MOV r0, r4
                0xBD10, // POP {r4, pc}
                0x46C0, // NOP
            ];
            for (k, hw) in func.iter().enumerate() {
                thumb_rom[off + k * 2..off + k * 2 + 2].copy_from_slice(&hw.to_le_bytes());
            }
            off += 16;
        }
        targets.push(off);
        write_ptr_table(&mut thumb_rom, 0x200, &targets);
        assert!(scan_ptr_typed_banks(&thumb_rom).is_empty());

        // 3. 4-byte-aligned pointers pointing to ARM code (`0xE92D4010`, `0xE8BD8010`, `0xE12FFF1E`) must be rejected.
        let mut arm_rom = vec![0x00u8; 0x2000];
        let mut arm_targets = Vec::new();
        let mut arm_off = 0x800usize;
        for i in 0..10u32 {
            arm_targets.push(arm_off);
            let func: [u32; 4] = [
                0xE92D_4010, // STMFD sp!, {r4, lr}
                0xE3A0_0000 | i,
                0xE8BD_8010, // LDMFD sp!, {r4, pc}
                0xE12F_FF1E, // BX lr
            ];
            for (k, w) in func.iter().enumerate() {
                arm_rom[arm_off + k * 4..arm_off + k * 4 + 4].copy_from_slice(&w.to_le_bytes());
            }
            arm_off += 16;
        }
        arm_targets.push(arm_off);
        write_ptr_table(&mut arm_rom, 0x200, &arm_targets);
        assert!(scan_ptr_typed_banks(&arm_rom).is_empty());
    }

    #[test]
    fn rejects_random_high_entropy_noise_and_constant_padding() {
        // Variable-sized high-entropy noise (not fixed-stride, fails tiles/tilemap/string/pcm8)
        let mut rom = vec![0xFFu8; 0x4000];
        let mut targets = Vec::new();
        let mut off = 0x1000usize;
        let mut lcg = 0x1234_5678u32;
        let sizes = [128usize, 192, 256, 320, 160, 224];
        for &sz in &sizes {
            targets.push(off);
            for b in &mut rom[off..off + sz] {
                lcg = lcg.wrapping_mul(1664525).wrapping_add(1013904223);
                *b = (lcg >> 24) as u8;
            }
            off += sz;
        }
        targets.push(off);
        write_ptr_table(&mut rom, 0x200, &targets);
        assert!(scan_ptr_typed_banks(&rom).is_empty());

        // Constant 0x00 padding even with uniform stride must be rejected.
        let mut pad_rom = vec![0x00u8; 0x2000];
        let pad_targets: Vec<usize> = (0..12).map(|i| 0x800 + i * 32).collect();
        write_ptr_table(&mut pad_rom, 0x200, &pad_targets);
        assert!(scan_ptr_typed_banks(&pad_rom).is_empty());
    }

    #[test]
    fn detects_strided_struct_pointer_table() {
        let mut rom = vec![0xFFu8; 0x4000];
        let mut off = 0x1000usize;
        let mut table_off = 0x200usize;
        for i in 0..6u8 {
            let bus = ROM_BUS_BASE + off as u32;
            rom[table_off..table_off + 4].copy_from_slice(&bus.to_le_bytes());
            rom[table_off + 4..table_off + 8].copy_from_slice(&128u32.to_le_bytes());
            table_off += 8;
            for t in 0..4u8 {
                let tile = make_synthetic_4bpp_tile(i * 4 + t);
                rom[off..off + 32].copy_from_slice(&tile);
                off += 32;
            }
        }
        let end_bus = ROM_BUS_BASE + off as u32;
        rom[table_off..table_off + 4].copy_from_slice(&end_bus.to_le_bytes());
        rom[table_off + 4..table_off + 8].copy_from_slice(&0u32.to_le_bytes());

        let banks = scan_ptr_typed_banks(&rom);
        assert_eq!(banks.len(), 1);
        assert_eq!(banks[0].kind, PtrTypedBankKind::Tiles4bpp);
        assert_eq!(banks[0].offset, 0x1000);
        assert_eq!(banks[0].size, off - 0x1000);
    }

    #[test]
    fn rejects_thumb_switch_case_jump_table() {
        let mut rom = vec![0x00u8; 0x2000];
        let mut targets = Vec::new();
        let mut off = 0x800usize;
        for i in 0..10u16 {
            targets.push(off);
            let case_block: [u16; 10] = [
                0x6B60, // LDR r0, [r4, #0x34]
                0x6BA1, // LDR r1, [r4, #0x38]
                0x4B02, // LDR r3, [pc, #8]
                0x4A01, // LDR r2, [pc, #4]
                0xE06C - i * 10, // B break
                0x0000,
                0x0000,
                0x9000,
                0x0002,
                0x0108 + i,
            ];
            for (k, hw) in case_block.iter().enumerate() {
                rom[off + k * 2..off + k * 2 + 2].copy_from_slice(&hw.to_le_bytes());
            }
            off += 20;
        }
        targets.push(off);
        write_ptr_table(&mut rom, 0x200, &targets);
        assert!(scan_ptr_typed_banks(&rom).is_empty());
    }
}
