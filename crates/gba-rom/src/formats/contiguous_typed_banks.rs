//! Contiguous uncompressed asset-bank scanners for unclaimed GBA ROM regions.
//!
//! Recovers three clean, strictly validated uncompressed asset classes in
//! unclaimed 4-byte-aligned ROM gaps after all specialized studio, archive,
//! audio, compression, PPU, and pointer-table scanners have run:
//!
//! 1. **`text.gba-string-bank`** — Contiguous NUL-terminated printable ASCII or
//!    strict JIS X 0208 Shift-JIS string banks (`>= 6` strings, `>= 256 B`).
//! 2. **`audio.gba-pcm8-pool`** — Contiguous signed (`i8`) or unsigned (`u8`)
//!    8-bit DirectSound PCM waveform pools (`>= 4 KiB`) validated via smooth
//!    waveform autocorrelation, amplitude, zero-crossing rate, and code/tile
//!    rejection.
//! 3. **`rom.data-table`** — Unclaimed fixed-stride record tables (`stride` in
//!    `8..=128` even, `>= 16` records, `>= 1 KiB`) validated via multi-column
//!    entropy drop against both `stride + 1` and `stride - 1` coprime baselines,
//!    column bimodality, and strict ARM/Thumb code & tile rejection.

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, HashSet};

use formatkit_core::text::{is_halfwidth_katakana, is_jis0208_lead, is_shift_jis_trail, shift_jis_to_ku_ten};
use formatkit_layout::RuntimeFixedRecords;
use serde::{Deserialize, Serialize};

use crate::{HEADER_SIZE, MAX_ROM_SIZE, ROM_BUS_BASE};

/// Canonical format ID for standalone contiguous NUL-terminated ASCII/Shift-JIS string banks.
pub const FORMAT_ID_TEXT_STRING_BANK: &str = "text.gba-string-bank";

/// Canonical format ID for standalone contiguous 8-bit PCM waveform pools.
pub const FORMAT_ID_AUDIO_PCM8_POOL: &str = "audio.gba-pcm8-pool";

/// Canonical format ID for unclaimed fixed-stride record tables.
pub const FORMAT_ID_ROM_DATA_TABLE: &str = "rom.data-table";

// ---------------------------------------------------------------------------
// Shared constants & ARM/Thumb code rejection
// ---------------------------------------------------------------------------

/// Minimum byte length for a standalone string bank.
pub const MIN_STRING_BANK_BYTES: usize = 256;
/// Minimum number of NUL-terminated strings in a standalone string bank.
pub const MIN_STRING_BANK_COUNT: usize = 6;
/// Minimum distinct strings in a standalone string bank.
const MIN_STRING_BANK_DISTINCT: usize = 4;
/// Minimum single string content length (excluding NUL).
const MIN_SINGLE_STRING_LEN: usize = 2;
/// Maximum single string content length (excluding NUL).
const MAX_SINGLE_STRING_LEN: usize = 4096;
/// Maximum extra NUL alignment padding bytes allowed between consecutive strings.
const MAX_INTER_STRING_PAD_NULS: usize = 7;
/// Minimum byte length for a continuous prose or Shift-JIS script stream.
const MIN_PROSE_STREAM_BYTES: usize = 512;
/// Block size for continuous prose / Shift-JIS script scanning.
const PROSE_BLOCK_BYTES: usize = 256;
/// Step size for continuous prose / Shift-JIS script scanning.
const PROSE_SCAN_STEP: usize = 128;

/// Minimum byte length for a contiguous PCM8 wave pool (2 KiB).
pub const MIN_PCM8_POOL_BYTES: usize = 2048;
/// Analysis block size for PCM8 wave pool scanning (512 B).
const PCM8_BLOCK_BYTES: usize = 512;
/// Step size when scanning for PCM8 blocks (256 B).
const PCM8_SCAN_STEP: usize = 256;

/// Minimum byte length for an unclaimed fixed-stride data table (512 B).
pub const MIN_DATA_TABLE_BYTES: usize = 512;
/// Minimum byte length for a standalone non-monotonic `0x08xxxxxx` pointer table (64 B = 16 ptrs).
pub const MIN_PTR_TABLE_BYTES: usize = 64;
/// Minimum number of records for an unclaimed fixed-stride data table.
pub const MIN_DATA_TABLE_ROWS: usize = 16;
/// Candidate strides in `4..=128` covering 4-byte/6-byte/odd-stride and standard 2B/4B-aligned C structs.
pub const DATA_TABLE_STRIDES: &[usize] = &[
    4, 5, 6, 7, 8, 9, 10, 11, 12, 14, 16, 18, 20, 24, 28, 32, 36, 40, 44, 48, 52, 56, 60, 64, 72,
    80, 88, 96, 104, 112, 120, 128,
];

/// Sub-window size used for localized ARM/Thumb code rejection.
const CODE_CHECK_WINDOW: usize = 512;

/// Detect ARM32 or Thumb16 machine-code signatures inside a single window (`<= 512 B`).
///
/// Designed for **zero overlap** with genuine Ghidra functions while never
/// falsely rejecting clean text, smooth PCM8 audio, or structured data tables.
#[must_use]
pub fn window_has_code_signature(slice: &[u8]) -> bool {
    if slice.len() < 16 {
        return false;
    }

    // 1. ARM32 checks (4-byte aligned words)
    let words = slice.as_chunks::<4>().0;
    let total_words = words.len();
    if total_words >= 4 {
        let mut al_cond = 0usize;
        let mut arm_prologues = 0usize;
        let mut arm_epilogues = 0usize;
        let mut arm_bx_lr = 0usize;
        for &w_bytes in words {
            let w = u32::from_le_bytes(w_bytes);
            if (w & 0xF000_0000) == 0xE000_0000 {
                al_cond += 1;
            }
            // STMFD sp!, {..., lr}
            if (w & 0xFFFF_4000) == 0xE92D_4000 {
                arm_prologues += 1;
            }
            // LDMFD sp!, {..., pc}
            if (w & 0xFFFF_8000) == 0xE8BD_8000 {
                arm_epilogues += 1;
            }
            // BX lr
            if w == 0xE12F_FF1E {
                arm_bx_lr += 1;
            }
        }
        // Any ARM function prologue/epilogue pair or BX lr alongside AL-condition words
        if (arm_prologues >= 1 && (arm_epilogues >= 1 || arm_bx_lr >= 1 || al_cond * 100 >= total_words * 25))
            || (arm_prologues + arm_epilogues + arm_bx_lr >= 2)
            || (total_words >= 16 && al_cond * 100 >= total_words * 45)
        {
            return true;
        }
    }

    // 2. Thumb16 checks (2-byte aligned halfwords)
    let hws = slice.as_chunks::<2>().0;
    let total_hws = hws.len();
    if total_hws >= 8 {
        let mut push_lr = 0usize;
        let mut pop_pc = 0usize;
        let mut bx_lr = 0usize;
        let mut bx_any = 0usize;
        let mut bl_pairs = 0usize;
        let mut pc_ldr_bx = 0usize;

        for i in 0..total_hws {
            let hw = u16::from_le_bytes(hws[i]);
            let lo = (hw & 0xFF) as u8;
            let is_valid_rlist = matches!(
                lo,
                0x00 | 0x01 | 0x02 | 0x03 | 0x04 | 0x06 | 0x07 | 0x08 | 0x0C | 0x0E | 0x0F
                    | 0x10 | 0x18 | 0x1C | 0x1E | 0x1F | 0x30 | 0x38 | 0x3C | 0x3E | 0x3F
                    | 0x70 | 0x78 | 0x7C | 0x7E | 0x7F | 0xF0 | 0xF8 | 0xFC | 0xFE | 0xFF
            );
            // PUSH {rlist, lr}: 0xB5xx with genuine ARM/Thumb compiler register mask
            if (hw & 0xFF00) == 0xB500 && is_valid_rlist {
                push_lr += 1;
            } else if (hw & 0xFF00) == 0xBD00 && is_valid_rlist {
                // POP {rlist, pc}: 0xBDxx with genuine ARM/Thumb compiler register mask
                pop_pc += 1;
            } else if hw == 0x4770 {
                // BX lr
                bx_lr += 1;
                bx_any += 1;
            } else if matches!(hw, 0x4700 | 0x4708 | 0x4710 | 0x4718 | 0x4720) {
                // BX r0..r4
                bx_any += 1;
            }

            if i + 1 < total_hws {
                let next = u16::from_le_bytes(hws[i + 1]);
                // 32-bit Thumb BL pair within +/- 1 MiB call range
                let hi_off = hw & 0x07FF;
                if (hw & 0xF800) == 0xF000
                    && (hi_off <= 0x01FF || hi_off >= 0x0600)
                    && (next & 0xF800) == 0xF800
                    && next != 0xFFFF
                    && !(hw == 0xF000 && next == 0xF800)
                {
                    bl_pairs += 1;
                }
                // Thumb veneer: LDR rN, [pc, #imm] followed by BX rN
                if (hw & 0xF800) == 0x4800 {
                    let reg = (hw >> 8) & 0x7;
                    if next == (0x4700 | (reg << 3)) {
                        pc_ldr_bx += 1;
                    }
                }
            }
        }

        // Strong Thumb function signatures:
        // - Any PUSH {lr} paired with POP {pc} or BX lr
        if push_lr >= 1 && (pop_pc >= 1 || bx_lr >= 1) {
            return true;
        }
        // - Multiple Thumb prologues or epilogues in a single 512 B window
        if push_lr + pop_pc >= 2 {
            return true;
        }
        // - Thumb long-branch veneer(s)
        if pc_ldr_bx >= 2 || (pc_ldr_bx >= 1 && (push_lr >= 1 || pop_pc >= 1 || bx_any >= 2)) {
            return true;
        }
        // - Thumb BL calls combined with PUSH/POP/BX
        if bl_pairs >= 2 && (push_lr >= 1 || pop_pc >= 1 || bx_lr >= 1) {
            return true;
        }
        if bl_pairs >= 4 && bx_any >= 1 {
            return true;
        }
    }

    false
}

/// Returns `true` if any sliding 512-byte window (step 256 B) in `slice` contains
/// ARM32 or Thumb16 code signatures.
#[must_use]
pub fn region_has_code_signature(slice: &[u8]) -> bool {
    if slice.len() <= CODE_CHECK_WINDOW {
        return window_has_code_signature(slice);
    }
    let mut pos = 0usize;
    while pos < slice.len() {
        let end = pos.saturating_add(CODE_CHECK_WINDOW).min(slice.len());
        if window_has_code_signature(&slice[pos..end]) {
            return true;
        }
        if end == slice.len() {
            break;
        }
        pos += CODE_CHECK_WINDOW / 2;
    }
    false
}

/// Strict ARM32/Thumb16 code detector tailored for `rom.data-table` (rejects
/// Thumb switch tables, PC-relative literal-load blocks, and any function
/// prologue/epilogue or BL cluster across the entire table).
fn table_has_code_signature(slice: &[u8]) -> bool {
    if region_has_code_signature(slice) {
        return true;
    }
    let hws = slice.as_chunks::<2>().0;
    if hws.len() < 8 {
        return false;
    }

    let mut total_push_lr = 0usize;
    let mut total_pop_pc = 0usize;
    let mut total_bl = 0usize;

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
            total_push_lr += 1;
        } else if (hw & 0xFF00) == 0xBD00 && is_valid_rlist {
            total_pop_pc += 1;
        }
        if i + 1 < hws.len() {
            let next = u16::from_le_bytes(hws[i + 1]);
            let hi_off = hw & 0x07FF;
            // Exclude sign-extended negative i16/i32 values (`0xFFxx`) which occur heavily
            // in 3D vertex/fixed-point coordinate tables (e.g. `0xF1C8 0xFFFE`).
            if (hw & 0xF800) == 0xF000
                && (hi_off <= 0x01FF || hi_off >= 0x0600)
                && (next & 0xF800) == 0xF800
                && next < 0xFF00
                && !(hw == 0xF000 && next == 0xF800)
            {
                total_bl += 1;
            }
        }
    }

    if total_push_lr >= 1 || total_pop_pc >= 1 || total_bl >= 6 {
        return true;
    }

    // Check localized 256-byte sub-windows (128 halfwords) for Thumb switch-case
    // branch tables (`B #imm` = 0xE0xx..0xE7xx) and PC-relative literal-load blocks
    // (`LDR rN, [pc, #imm]` = 0x4800..=0x4FFF).
    let win_hws = 128usize;
    let step_hws = 64usize;
    let mut start = 0usize;
    while start < hws.len() {
        let end = (start + win_hws).min(hws.len());
        let mut uncond_b = 0usize;
        let mut pc_ldr = 0usize;
        let mut thumb_ctrl_mov = 0usize;
        for &hw_bytes in &hws[start..end] {
            let hw = u16::from_le_bytes(hw_bytes);
            if (hw & 0xF800) == 0xE000 && hw != 0xE000 && hw != 0xE7FF {
                uncond_b += 1;
            } else if (hw & 0xF800) == 0x4800 {
                pc_ldr += 1;
            } else if (hw & 0xF000) == 0xD000
                || (hw & 0xE000) == 0x2000
                || (hw & 0xF800) == 0x6000
            {
                thumb_ctrl_mov += 1;
            }
        }
        if uncond_b >= 10 || (pc_ldr >= 8 && thumb_ctrl_mov >= 6) {
            return true;
        }
        if end == hws.len() {
            break;
        }
        start += step_hws;
    }

    false
}

/// Lightweight code check specifically for PCM8 blocks: rejects explicit
/// ARM `STMFD sp!, {..., lr}` / `LDMFD sp!, {..., pc}` / `BX lr` and
/// Thumb `PUSH {rlist, lr}` / `POP {rlist, pc}` without false-triggering
/// on negative signed PCM8 values (`0xE0..0xFF` = `-32..-1`).
fn pcm8_block_has_explicit_prologue(blk: &[u8]) -> bool {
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
    if arm_pro_epi >= 2 {
        return true;
    }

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
                && next < 0xFF00
                && !(hw == 0xF000 && next == 0xF800)
            {
                bl_pairs += 1;
            }
        }
    }
    (push_lr >= 1 && (pop_pc >= 1 || bx_lr >= 1))
        || (push_lr + pop_pc >= 2)
        || (bl_pairs >= 4 && (push_lr >= 1 || pop_pc >= 1 || bx_lr >= 1))
}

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

// ---------------------------------------------------------------------------
// Scanner 1: `text.gba-string-bank` (Contiguous ASCII / Shift-JIS String Banks)
// ---------------------------------------------------------------------------

/// Encoding of a standalone contiguous string bank.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StringBankEncoding {
    /// Printable ASCII NUL-terminated string bank.
    Ascii,
    /// Printable Latin-1 / Windows-1252 European multi-language string bank.
    Latin1,
    /// Strict JIS X 0208 Shift-JIS NUL-terminated string bank.
    ShiftJis,
    /// Continuous or control-code-bearing ASCII/Latin-1 prose/dialogue stream.
    ProseStream,
    /// Shift-JIS Japanese dialogue/script stream with embedded control opcodes.
    ShiftJisScript,
}

/// A discovered standalone contiguous string bank (`text.gba-string-bank`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContiguousStringBank {
    /// ROM file offset where the string bank begins (4-byte aligned).
    pub offset: usize,
    /// Exact byte length of the string bank (ends on a NUL terminator).
    pub size: usize,
    /// Detected encoding (`Ascii` or `ShiftJis`).
    pub encoding: StringBankEncoding,
    /// Number of valid NUL-terminated strings in the bank.
    pub string_count: usize,
}

#[inline]
fn is_allowed_ascii_text_byte(b: u8) -> bool {
    (0x20..=0x7E).contains(&b) || b == b'\n' || b == b'\r' || b == b'\t'
}

/// Latin-1 / Windows-1252 European accented letters and punctuation common in
/// multi-5 (En/Fr/De/Es/It) GBA ROMs (strictly excluding `0xFF` mask-ROM padding).
#[inline]
fn is_allowed_latin1_ext_byte(b: u8) -> bool {
    matches!(
        b,
        0x85 | 0x8C | 0x91..=0x94 | 0x96..=0x97 | 0x9C | 0xA1 | 0xA9 | 0xAB | 0xBB | 0xBF
            | 0xC0..=0xD6 | 0xD8..=0xF6 | 0xF8..=0xFE
    )
}

#[inline]
fn is_latin1_letter(b: u8) -> bool {
    b.is_ascii_alphabetic()
        || matches!(b, 0x8C | 0x9C | 0xC0..=0xD6 | 0xD8..=0xF6 | 0xF8..=0xFE)
}

/// Common two-letter bigrams across English, French, German, Spanish, and Italian.
#[inline]
fn is_common_euro_bigram(a: u8, b: u8) -> bool {
    let pair = [a.to_ascii_lowercase(), b.to_ascii_lowercase()];
    matches!(
        &pair,
        b"th" | b"he" | b"in" | b"er" | b"an" | b"re" | b"on" | b"en" | b"at" | b"es" | b"or"
            | b"te" | b"of" | b"ed" | b"is" | b"it" | b"al" | b"ar" | b"st" | b"to" | b"nt"
            | b"ng" | b"se" | b"ha" | b"as" | b"ou" | b"io" | b"le" | b"ve" | b"co" | b"me"
            | b"de" | b"hi" | b"ri" | b"ro" | b"ic" | b"ne" | b"ea" | b"ra" | b"ce" | b"la"
            | b"el" | b"un" | b"di" | b"ch" | b"ie" | b"nd" | b"ei" | b"ll" | b"ss" | b"tt"
            | b"il" | b"et" | b"qu" | b"da" | b"no" | b"si" | b"ma" | b"pa" | b"ta" | b"ca"
            | b"na" | b"ti" | b"li" | b"pe" | b"ge" | b"be" | b"du" | b"au" | b"eu" | b"ue"
            | b"oe" | b"ae" | b"ur" | b"tr" | b"pr" | b"ac" | b"ec" | b"ad" | b"os" | b"us"
    )
}

/// Compute `(total_ascii_letter_bigrams, common_euro_bigrams)` across `slice`.
fn euro_bigram_stats(slice: &[u8]) -> (usize, usize) {
    let mut total = 0usize;
    let mut hits = 0usize;
    for w in slice.windows(2) {
        if w[0].is_ascii_alphabetic() && w[1].is_ascii_alphabetic() {
            total += 1;
            if is_common_euro_bigram(w[0], w[1]) {
                hits += 1;
            }
        }
    }
    (total, hits)
}

#[inline]
fn is_genuine_jis0208(lead: u8, trail: u8) -> bool {
    shift_jis_to_ku_ten(lead, trail).is_some_and(|(ku, ten)| ku < 84 || (ku == 84 && ten <= 6))
}

#[inline]
fn is_common_japanese_ku(lead: u8, trail: u8) -> bool {
    // Punctuation (ku 1), Hiragana (ku 4), Katakana (ku 5), JIS Level 1 Kanji (ku 16..=47)
    shift_jis_to_ku_ten(lead, trail)
        .is_some_and(|(ku, _)| ku == 1 || ku == 4 || ku == 5 || (16..=47).contains(&ku))
}

#[inline]
fn is_japanese_kana_ku(lead: u8, trail: u8) -> bool {
    // Hiragana (ku 4) or Katakana (ku 5)
    shift_jis_to_ku_ten(lead, trail).is_some_and(|(ku, _)| ku == 4 || ku == 5)
}

struct ParsedStringStats {
    end_after_nul: usize,
    is_ascii: bool,
    is_latin1: bool,
    is_sjis: bool,
    ascii_alpha: usize,
    ascii_alnum_space: usize,
    latin1_ext_bytes: usize,
    space_bytes: usize,
    sjis_multibyte_chars: usize,
    sjis_common_jp_chars: usize,
    sjis_halfwidth_kana: usize,
}

fn parse_single_nul_string(buf: &[u8], pos: usize) -> Option<ParsedStringStats> {
    if pos >= buf.len() {
        return None;
    }
    let max_end = pos
        .saturating_add(MAX_SINGLE_STRING_LEN)
        .saturating_add(1)
        .min(buf.len());
    let window = &buf[pos..max_end];
    let nul_rel = window.iter().position(|&b| b == 0)?;
    if !(MIN_SINGLE_STRING_LEN..=MAX_SINGLE_STRING_LEN).contains(&nul_rel) {
        return None;
    }
    let content = &window[..nul_rel];

    let mut is_ascii = true;
    let mut is_latin1 = true;
    let mut ascii_alpha = 0usize;
    let mut ascii_alnum_space = 0usize;
    let mut latin1_ext_bytes = 0usize;
    let mut space_bytes = 0usize;
    for &b in content {
        if is_allowed_ascii_text_byte(b) {
            if b.is_ascii_alphabetic() {
                ascii_alpha += 1;
                ascii_alnum_space += 1;
            } else if b.is_ascii_digit() {
                ascii_alnum_space += 1;
            } else if b == b' ' {
                ascii_alnum_space += 1;
                space_bytes += 1;
            }
        } else if is_allowed_latin1_ext_byte(b) {
            is_ascii = false;
            latin1_ext_bytes += 1;
            if is_latin1_letter(b) {
                ascii_alpha += 1;
                ascii_alnum_space += 1;
            }
        } else {
            is_ascii = false;
            is_latin1 = false;
            break;
        }
    }

    if is_ascii {
        return Some(ParsedStringStats {
            end_after_nul: pos + nul_rel + 1,
            is_ascii: true,
            is_latin1: true,
            is_sjis: true,
            ascii_alpha,
            ascii_alnum_space,
            latin1_ext_bytes: 0,
            space_bytes,
            sjis_multibyte_chars: 0,
            sjis_common_jp_chars: 0,
            sjis_halfwidth_kana: 0,
        });
    }

    // Try strict Shift-JIS (JIS X 0208 + half-width katakana + printable ASCII)
    let mut i = 0usize;
    let mut sjis_alpha = 0usize;
    let mut sjis_alnum_space = 0usize;
    let mut sjis_multibyte_chars = 0usize;
    let mut sjis_common_jp_chars = 0usize;
    let mut sjis_halfwidth_kana = 0usize;
    let mut is_sjis = true;
    while i < content.len() {
        let b = content[i];
        if is_allowed_ascii_text_byte(b) {
            if b.is_ascii_alphabetic() {
                sjis_alpha += 1;
                sjis_alnum_space += 1;
            } else if b.is_ascii_digit() || b == b' ' {
                sjis_alnum_space += 1;
            }
            i += 1;
        } else if is_halfwidth_katakana(b) {
            sjis_halfwidth_kana += 1;
            i += 1;
        } else if is_jis0208_lead(b) && i + 1 < content.len() {
            let trail = content[i + 1];
            if is_shift_jis_trail(trail) && is_genuine_jis0208(b, trail) {
                sjis_multibyte_chars += 1;
                if is_common_japanese_ku(b, trail) {
                    sjis_common_jp_chars += 1;
                }
                i += 2;
            } else {
                is_sjis = false;
                break;
            }
        } else {
            is_sjis = false;
            break;
        }
    }

    if !is_latin1 && !is_sjis {
        return None;
    }

    Some(ParsedStringStats {
        end_after_nul: pos + nul_rel + 1,
        is_ascii: false,
        is_latin1,
        is_sjis,
        ascii_alpha: if is_latin1 { ascii_alpha } else { sjis_alpha },
        ascii_alnum_space: if is_latin1 {
            ascii_alnum_space
        } else {
            sjis_alnum_space
        },
        latin1_ext_bytes,
        space_bytes,
        sjis_multibyte_chars: if is_sjis { sjis_multibyte_chars } else { 0 },
        sjis_common_jp_chars: if is_sjis { sjis_common_jp_chars } else { 0 },
        sjis_halfwidth_kana: if is_sjis { sjis_halfwidth_kana } else { 0 },
    })
}

/// Evaluate whether a 256-byte block is strict ASCII/Latin-1 prose/dialogue
/// (tolerating embedded script/markup control bytes up to 18%).
fn block_is_prose_stream(blk: &[u8]) -> bool {
    let n = blk.len();
    if n < 128 || window_has_code_signature(blk) {
        return false;
    }
    let mut printable = 0usize;
    let mut letters = 0usize;
    let mut spaces = 0usize;
    let mut high_bytes = 0usize;
    let mut seen = [false; 256];
    let mut distinct = 0usize;
    for &b in blk {
        if !seen[b as usize] {
            seen[b as usize] = true;
            distinct += 1;
        }
        if b >= 0x80 {
            high_bytes += 1;
        }
        if is_allowed_ascii_text_byte(b) || is_allowed_latin1_ext_byte(b) {
            printable += 1;
            if is_latin1_letter(b) {
                letters += 1;
            }
            if b == b' ' {
                spaces += 1;
            }
        }
    }
    if distinct < 16
        || printable * 100 < n * 82
        || letters * 100 < n * 52
        || spaces * 100 < n * 7
        || high_bytes * 100 > n * 22
    {
        return false;
    }
    let (bi_total, bi_hits) = euro_bigram_stats(blk);
    bi_total >= 40 && bi_hits * 100 >= bi_total * 28
}

/// Evaluate whether a 256-byte block is strict Shift-JIS Japanese dialogue/script
/// (tolerating interleaved short script control opcodes up to 38%).
fn block_is_sjis_script(blk: &[u8]) -> bool {
    let n = blk.len();
    if n < 128 || window_has_code_signature(blk) {
        return false;
    }
    let mut i = 0usize;
    let mut sjis_chars = 0usize;
    let mut common_jp = 0usize;
    let mut kana_chars = 0usize;
    let mut valid_bytes = 0usize;
    let mut seen_chars = [false; 256];
    let mut distinct_trails = 0usize;
    while i < n {
        let b = blk[i];
        if is_jis0208_lead(b) && i + 1 < n {
            let trail = blk[i + 1];
            if is_shift_jis_trail(trail) && is_genuine_jis0208(b, trail) {
                sjis_chars += 1;
                valid_bytes += 2;
                if !seen_chars[trail as usize] {
                    seen_chars[trail as usize] = true;
                    distinct_trails += 1;
                }
                if is_common_japanese_ku(b, trail) {
                    common_jp += 1;
                }
                if is_japanese_kana_ku(b, trail) {
                    kana_chars += 1;
                }
                i += 2;
                continue;
            }
        }
        if is_allowed_ascii_text_byte(b) || is_halfwidth_katakana(b) {
            valid_bytes += 1;
        }
        i += 1;
    }
    let min_sjis = (n * 40) / 256;
    sjis_chars >= min_sjis.max(20)
        && distinct_trails >= 10
        && valid_bytes * 100 >= n * 62
        && common_jp * 100 >= sjis_chars * 75
        && kana_chars * 100 >= sjis_chars * 25
}

/// Validate a continuous prose or Shift-JIS script stream slice (`>= 512 B`).
fn validate_prose_or_script_stream(slice: &[u8]) -> Result<(StringBankEncoding, usize), String> {
    if slice.len() < MIN_PROSE_STREAM_BYTES {
        return Err(format!(
            "text stream too short ({} < {} bytes)",
            slice.len(),
            MIN_PROSE_STREAM_BYTES
        ));
    }
    if region_has_code_signature(slice) {
        return Err("text stream contains ARM/Thumb code signatures".to_string());
    }

    // Check ASCII/Latin-1 prose/dialogue stream
    let mut prose_blocks = 0usize;
    let mut total_blocks = 0usize;
    let mut pos = 0usize;
    while pos + PROSE_BLOCK_BYTES <= slice.len() {
        total_blocks += 1;
        if block_is_prose_stream(&slice[pos..pos + PROSE_BLOCK_BYTES]) {
            prose_blocks += 1;
        }
        pos += PROSE_BLOCK_BYTES;
    }
    if total_blocks >= 2 && prose_blocks * 100 >= total_blocks * 75 && block_is_prose_stream(slice)
    {
        let est_lines = slice
            .iter()
            .filter(|&&b| matches!(b, 0x00 | b'\n' | b'\r'))
            .count()
            .max(1);
        return Ok((StringBankEncoding::ProseStream, est_lines));
    }

    // Check Shift-JIS dialogue/script stream
    let mut sjis_blocks = 0usize;
    total_blocks = 0;
    pos = 0;
    while pos + PROSE_BLOCK_BYTES <= slice.len() {
        total_blocks += 1;
        if block_is_sjis_script(&slice[pos..pos + PROSE_BLOCK_BYTES]) {
            sjis_blocks += 1;
        }
        pos += PROSE_BLOCK_BYTES;
    }
    if total_blocks >= 2 && sjis_blocks * 100 >= total_blocks * 75 && block_is_sjis_script(slice) {
        let est_lines = slice.iter().filter(|&&b| b == 0x00).count().max(1);
        return Ok((StringBankEncoding::ShiftJisScript, est_lines));
    }

    Err("slice failed continuous prose / Shift-JIS script validation".to_string())
}

/// Evaluate whether a parsed contiguous NUL-terminated string bank slice is strictly valid.
fn validate_nul_string_bank_internal(slice: &[u8]) -> Result<(StringBankEncoding, usize), String> {
    if slice.len() < MIN_STRING_BANK_BYTES {
        return Err(format!(
            "string bank too short ({} < {} bytes)",
            slice.len(),
            MIN_STRING_BANK_BYTES
        ));
    }
    if *slice.last().unwrap_or(&1) != 0 {
        return Err("string bank does not end with NUL terminator".to_string());
    }

    let mut pos = 0usize;
    let mut string_count = 0usize;
    let mut distinct: HashSet<&[u8]> = HashSet::new();
    let mut all_ascii = true;
    let mut all_latin1 = true;
    let mut all_sjis = true;
    let mut total_content_bytes = 0usize;
    let mut total_nul_bytes = 0usize;
    let mut total_alpha = 0usize;
    let mut total_alnum_space = 0usize;
    let mut total_latin1_ext = 0usize;
    let mut total_spaces = 0usize;
    let mut total_sjis_mb_strings = 0usize;
    let mut total_sjis_mb_chars = 0usize;
    let mut total_sjis_common_jp = 0usize;
    let mut total_sjis_hw_kana = 0usize;
    let mut seen_bytes = [false; 256];
    let mut distinct_bytes = 0usize;

    while pos < slice.len() {
        let stats = parse_single_nul_string(slice, pos)
            .ok_or_else(|| format!("invalid string at +0x{pos:X}"))?;
        let content_end = stats.end_after_nul - 1;
        let content = &slice[pos..content_end];

        for &b in content {
            if !seen_bytes[b as usize] {
                seen_bytes[b as usize] = true;
                distinct_bytes += 1;
            }
        }

        string_count += 1;
        distinct.insert(content);
        total_content_bytes += content.len();
        total_nul_bytes += 1;
        if !stats.is_ascii {
            all_ascii = false;
        }
        if !stats.is_latin1 {
            all_latin1 = false;
        }
        if !stats.is_sjis {
            all_sjis = false;
        }
        total_alpha += stats.ascii_alpha;
        total_alnum_space += stats.ascii_alnum_space;
        total_latin1_ext += stats.latin1_ext_bytes;
        total_spaces += stats.space_bytes;
        if stats.sjis_multibyte_chars > 0 {
            total_sjis_mb_strings += 1;
            total_sjis_mb_chars += stats.sjis_multibyte_chars;
            total_sjis_common_jp += stats.sjis_common_jp_chars;
        }
        total_sjis_hw_kana += stats.sjis_halfwidth_kana;

        pos = stats.end_after_nul;
        // Consume up to MAX_INTER_STRING_PAD_NULS extra alignment NULs
        let mut pad = 0usize;
        while pos < slice.len() && slice[pos] == 0 && pad < MAX_INTER_STRING_PAD_NULS {
            pos += 1;
            pad += 1;
            total_nul_bytes += 1;
        }
        if pos < slice.len() && slice[pos] == 0 {
            return Err(format!("excessive NUL padding at +0x{pos:X}"));
        }
    }

    if string_count < MIN_STRING_BANK_COUNT {
        return Err(format!(
            "string bank has too few strings ({string_count} < {MIN_STRING_BANK_COUNT})"
        ));
    }
    if distinct.len() < MIN_STRING_BANK_DISTINCT {
        return Err(format!(
            "string bank has too few distinct strings ({} < {MIN_STRING_BANK_DISTINCT})",
            distinct.len()
        ));
    }
    if distinct_bytes < 10 {
        return Err(format!("string bank has too few distinct bytes ({distinct_bytes})"));
    }
    if total_content_bytes < string_count * 4 {
        return Err("string bank average string length < 4 bytes".to_string());
    }
    if total_nul_bytes * 100 > slice.len() * 45 {
        return Err("string bank NUL ratio exceeds 45%".to_string());
    }
    if region_has_code_signature(slice) {
        return Err("string bank contains ARM/Thumb code signatures".to_string());
    }

    if all_ascii {
        if total_alnum_space * 100 < total_content_bytes * 75 {
            return Err("ASCII string bank alphanumeric+space ratio < 75%".to_string());
        }
        if total_alpha * 100 < total_content_bytes * 50 {
            return Err("ASCII string bank letter ratio < 50%".to_string());
        }
        Ok((StringBankEncoding::Ascii, string_count))
    } else if all_latin1 && total_latin1_ext * 100 <= total_content_bytes * 25 {
        if total_alnum_space * 100 < total_content_bytes * 75 {
            return Err("Latin-1 string bank alphanumeric+space ratio < 75%".to_string());
        }
        if total_alpha * 100 < total_content_bytes * 50 {
            return Err("Latin-1 string bank letter ratio < 50%".to_string());
        }
        let (bi_total, bi_hits) = euro_bigram_stats(slice);
        let has_euro_structure = (total_spaces * 100 >= total_content_bytes * 3)
            || (bi_total >= 20 && bi_hits * 100 >= bi_total * 25);
        if !has_euro_structure {
            return Err("Latin-1 string bank lacks European word/bigram structure".to_string());
        }
        Ok((StringBankEncoding::Latin1, string_count))
    } else if all_sjis {
        if total_sjis_mb_strings < 4 || total_sjis_mb_chars < 12 {
            return Err("Shift-JIS string bank lacks sufficient JIS X 0208 characters".to_string());
        }
        if total_sjis_common_jp * 100 < total_sjis_mb_chars * 25 {
            return Err("Shift-JIS string bank lacks Hiragana/Katakana/L1 Kanji density".to_string());
        }
        let good_bytes = total_sjis_mb_chars * 2 + total_sjis_hw_kana + total_alnum_space;
        if good_bytes * 100 < total_content_bytes * 75 {
            return Err("Shift-JIS string bank language character ratio < 75%".to_string());
        }
        Ok((StringBankEncoding::ShiftJis, string_count))
    } else {
        Err("string bank failed ASCII/Latin-1/Shift-JIS encoding consistency".to_string())
    }
}

/// Evaluate whether a slice is a valid `text.gba-string-bank` (NUL-terminated bank
/// or continuous prose / Shift-JIS dialogue script stream).
fn validate_string_bank_internal(slice: &[u8]) -> Result<(StringBankEncoding, usize), String> {
    validate_nul_string_bank_internal(slice)
        .or_else(|_| validate_prose_or_script_stream(slice))
}

/// Validate a `text.gba-string-bank` slice for `gbakit map verify`.
pub fn validate_string_bank_slice(slice: &[u8]) -> Result<(), String> {
    validate_string_bank_internal(slice).map(|_| ())
}

/// Scan an unclaimed sub-range `[sub_start, sub_end)` for continuous ASCII/Latin-1
/// prose/dialogue streams or Shift-JIS dialogue/script streams (`>= 512 B`).
fn scan_prose_and_script_streams_in_subrange(
    rom: &[u8],
    sub_start: usize,
    sub_end: usize,
    out: &mut Vec<ContiguousStringBank>,
) {
    let mut pos = (sub_start.saturating_add(3)) & !3;
    if pos >= sub_end || sub_end - pos < MIN_PROSE_STREAM_BYTES {
        return;
    }

    while pos + PROSE_BLOCK_BYTES <= sub_end {
        let blk = &rom[pos..pos + PROSE_BLOCK_BYTES];
        let mode = if block_is_prose_stream(blk) {
            1u8 // ProseStream
        } else if block_is_sjis_script(blk) {
            2u8 // ShiftJisScript
        } else {
            pos += PROSE_SCAN_STEP;
            continue;
        };

        let run_start = pos;
        let mut run_end = pos + PROSE_BLOCK_BYTES;
        let mut cursor = run_end;
        let block_matches = |b: &[u8]| -> bool {
            if mode == 1 {
                block_is_prose_stream(b)
            } else {
                block_is_sjis_script(b)
            }
        };

        while cursor + PROSE_BLOCK_BYTES <= sub_end {
            let next_blk = &rom[cursor..cursor + PROSE_BLOCK_BYTES];
            if block_matches(next_blk) {
                run_end = cursor + PROSE_BLOCK_BYTES;
                cursor = run_end;
            } else if !window_has_code_signature(next_blk)
                && cursor + 2 * PROSE_BLOCK_BYTES <= sub_end
                && block_matches(&rom[cursor + PROSE_BLOCK_BYTES..cursor + 2 * PROSE_BLOCK_BYTES])
            {
                run_end = cursor + 2 * PROSE_BLOCK_BYTES;
                cursor = run_end;
            } else {
                break;
            }
        }

        let (trim_start, trim_end) = trim_table_padding(&rom[run_start..run_end], run_start);
        let run_len = trim_end.saturating_sub(trim_start);
        if run_len >= MIN_PROSE_STREAM_BYTES {
            if let Ok((encoding, est_count)) =
                validate_prose_or_script_stream(&rom[trim_start..trim_end])
            {
                out.push(ContiguousStringBank {
                    offset: trim_start,
                    size: run_len,
                    encoding,
                    string_count: est_count,
                });
                pos = (run_end.saturating_add(3)) & !3;
                continue;
            }
        }
        pos = (run_end.max(run_start + PROSE_SCAN_STEP).saturating_add(3)) & !3;
    }
}

/// Scan an unclaimed byte range `[range_start, range_end)` of `rom` for
/// standalone contiguous ASCII / Latin-1 / Shift-JIS string banks and
/// continuous prose / Shift-JIS script streams (`text.gba-string-bank`).
#[must_use]
pub fn scan_contiguous_string_banks_in_range(
    rom: &[u8],
    range_start: usize,
    range_end: usize,
) -> Vec<ContiguousStringBank> {
    let end = range_end.min(rom.len());
    let start = range_start.max(HEADER_SIZE);
    let mut pos = (start.saturating_add(3)) & !3;
    if pos >= end || end - pos < MIN_STRING_BANK_BYTES {
        return Vec::new();
    }

    let mut out = Vec::new();
    while pos + MIN_STRING_BANK_BYTES <= end {
        if rom[pos] == 0 {
            pos += 4;
            continue;
        }
        // Greedily extend a contiguous run of valid NUL-terminated strings
        let run_start = pos;
        let mut cursor = pos;
        let mut last_valid_end = pos;
        let mut count = 0usize;

        while cursor < end {
            let Some(stats) = parse_single_nul_string(&rom[..end], cursor) else {
                break;
            };
            if !stats.is_latin1 && !stats.is_sjis {
                break;
            }
            count += 1;
            last_valid_end = stats.end_after_nul;
            cursor = stats.end_after_nul;

            // Skip up to MAX_INTER_STRING_PAD_NULS extra alignment NULs
            let mut pad = 0usize;
            while cursor < end && rom[cursor] == 0 && pad < MAX_INTER_STRING_PAD_NULS {
                cursor += 1;
                pad += 1;
            }
            if cursor < end && rom[cursor] == 0 {
                // Excessive NUL run ends this string bank
                break;
            }
        }

        if count >= MIN_STRING_BANK_COUNT && last_valid_end - run_start >= MIN_STRING_BANK_BYTES {
            let slice = &rom[run_start..last_valid_end];
            if let Ok((encoding, verified_count)) = validate_nul_string_bank_internal(slice) {
                out.push(ContiguousStringBank {
                    offset: run_start,
                    size: last_valid_end - run_start,
                    encoding,
                    string_count: verified_count,
                });
                pos = (last_valid_end.saturating_add(3)) & !3;
                continue;
            }
        }

        // Advance past the failed run (or by 4 bytes if no string parsed)
        if last_valid_end > run_start {
            pos = (last_valid_end.saturating_add(3)) & !3;
        } else {
            pos += 4;
        }
    }

    // Second pass over remaining unclaimed sub-ranges for continuous prose/markup
    // and control-code-bearing Shift-JIS dialogue scripts.
    let mut prose_hits = Vec::new();
    let mut sub_cursor = start;
    for bank in &out {
        if bank.offset > sub_cursor {
            scan_prose_and_script_streams_in_subrange(rom, sub_cursor, bank.offset, &mut prose_hits);
        }
        sub_cursor = sub_cursor.max(bank.offset + bank.size);
    }
    if end > sub_cursor {
        scan_prose_and_script_streams_in_subrange(rom, sub_cursor, end, &mut prose_hits);
    }

    if !prose_hits.is_empty() {
        out.extend(prose_hits);
        out.sort_by_key(|b| b.offset);
    }

    out
}

/// Scan an entire ROM (past `0xC0`) for standalone contiguous string banks.
#[must_use]
pub fn scan_contiguous_string_banks(rom: &[u8]) -> Vec<ContiguousStringBank> {
    scan_contiguous_string_banks_in_range(rom, HEADER_SIZE, rom.len().min(MAX_ROM_SIZE))
}

// ---------------------------------------------------------------------------
// Scanner 2: `audio.gba-pcm8-pool` (Contiguous Raw PCM8 Audio Wave Pools)
// ---------------------------------------------------------------------------

/// Sample signedness of a contiguous 8-bit PCM wave pool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Pcm8Encoding {
    /// Signed 8-bit PCM (`i8`, centered around 0 — native GBA DirectSound FIFO).
    Signed,
    /// Unsigned 8-bit PCM (`u8`, centered around 128).
    Unsigned,
}

/// A discovered contiguous 8-bit PCM audio wave pool (`audio.gba-pcm8-pool`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContiguousPcm8Pool {
    /// ROM file offset where the wave pool begins (4-byte aligned).
    pub offset: usize,
    /// Exact byte length of the wave pool (`>= 4096`, 4-byte aligned).
    pub size: usize,
    /// Detected sample signedness (`Signed` or `Unsigned`).
    pub encoding: Pcm8Encoding,
}

fn is_ascii_like_block(blk: &[u8]) -> bool {
    let printable = blk
        .iter()
        .filter(|&&b| (0x20..=0x7E).contains(&b) || matches!(b, 0x00 | 0x09 | 0x0A | 0x0D))
        .count();
    printable * 100 >= blk.len() * 82
}

fn count_rom_pointers_in_block(blk: &[u8], effective_rom_len: usize) -> usize {
    let min_bus = ROM_BUS_BASE.saturating_add(HEADER_SIZE as u32);
    let max_bus = ROM_BUS_BASE.saturating_add(effective_rom_len as u32);
    blk.as_chunks::<4>()
        .0
        .iter()
        .filter(|&&w| {
            let v = u32::from_le_bytes(w);
            v >= min_bus && v < max_bus
        })
        .count()
}

/// Evaluate whether `blk` passes strict smooth PCM8 waveform statistics for `encoding`.
/// Returns `Some(mean_abs_dx)` (lower is smoother) on pass.
fn block_pcm8_score(blk: &[u8], encoding: Pcm8Encoding, effective_rom_len: usize) -> Option<f64> {
    let n = blk.len();
    if n < 256 {
        return None;
    }
    if pcm8_block_has_explicit_prologue(blk) || is_ascii_like_block(blk) {
        return None;
    }
    let words_n = n / 4;
    if words_n >= 16 && count_rom_pointers_in_block(blk, effective_rom_len) * 100 >= words_n * 20 {
        return None;
    }

    let mut seen = [false; 256];
    let mut distinct = 0usize;
    let mut same_nibble_bytes = 0usize;
    let mut center_bytes = 0usize;
    let mut same_adj = 0usize;

    let mut sum_x = 0.0f64;
    let mut sum_x2 = 0.0f64;
    let mut sum_abs_dx = 0.0f64;
    let mut sum_x_prev_curr = 0.0f64;
    let mut sum_x_lag8 = 0.0f64;
    let mut zcr_count = 0usize;
    let mut pos_count = 0usize;
    let mut neg_count = 0usize;

    let center_byte = match encoding {
        Pcm8Encoding::Signed => 0x00u8,
        Pcm8Encoding::Unsigned => 0x80u8,
    };

    let decode_sample = |b: u8| -> i32 {
        match encoding {
            Pcm8Encoding::Signed => i32::from(b as i8),
            Pcm8Encoding::Unsigned => i32::from(b) - 128,
        }
    };

    let mut prev_b = blk[0];
    let mut prev_x = decode_sample(prev_b);

    for (idx, &b) in blk.iter().enumerate() {
        if !seen[b as usize] {
            seen[b as usize] = true;
            distinct += 1;
        }
        if (b & 0x0F) == (b >> 4) {
            same_nibble_bytes += 1;
        }
        if b == center_byte {
            center_bytes += 1;
        }

        let x = decode_sample(b);
        let xf = f64::from(x);
        sum_x += xf;
        sum_x2 += xf * xf;
        if x > 2 {
            pos_count += 1;
        } else if x < -2 {
            neg_count += 1;
        }

        if idx > 0 {
            if b == prev_b {
                same_adj += 1;
            }
            let dx = (x - prev_x).abs();
            sum_abs_dx += f64::from(dx);
            sum_x_prev_curr += f64::from(prev_x) * xf;
            if (prev_x >= 0 && x < 0) || (prev_x < 0 && x >= 0) {
                zcr_count += 1;
            }
        }
        if idx >= 8 {
            let x8 = decode_sample(blk[idx - 8]);
            sum_x_lag8 += f64::from(x8) * xf;
        }
        prev_b = b;
        prev_x = x;
    }

    // Reject 4bpp/8bpp tiles, sparse tables, and constant fills
    if distinct < 16 {
        return None;
    }
    if center_bytes * 100 > n * 38 {
        return None;
    }
    if same_adj * 100 > n * 58 {
        return None;
    }
    if same_nibble_bytes * 100 > n * 22 {
        return None;
    }
    // Balanced oscillation around 0 (or 128)
    if pos_count * 100 < n * 15 || neg_count * 100 < n * 15 {
        return None;
    }

    let nf = n as f64;
    let mean_x = sum_x / nf;
    if mean_x.abs() > 20.0 {
        return None;
    }
    let var_x = (sum_x2 / nf) - mean_x * mean_x;
    if var_x <= 0.0 {
        return None;
    }
    let std_x = var_x.sqrt();
    if std_x < 6.0 {
        return None;
    }

    let pairs = (n - 1) as f64;
    let mean_abs_dx = sum_abs_dx / pairs;
    if mean_abs_dx > 28.0 || mean_abs_dx > 0.78 * std_x {
        return None;
    }

    // Lag-1 Pearson autocorrelation: real audio waves are strongly autocorrelated
    let cov1 = (sum_x_prev_curr / pairs) - mean_x * mean_x;
    let r1 = cov1 / var_x;
    if r1 < 0.65 {
        return None;
    }
    // Soft/quiet or low-sample-rate waveforms require stronger smoothness (`r1 >= 0.78`)
    if (std_x < 12.0 || distinct < 24 || same_adj * 100 > n * 52) && r1 < 0.78 {
        return None;
    }

    // 8bpp tile / Mode-4 bitmap rejection for Unsigned PCM8:
    // Native GBA DirectSound is signed i8; unsigned u8 PCM pools are rare and must
    // be tightly centered around 0x80 with very high lag-1 smoothness and strong
    // decay by lag 8 (rejects 8bpp textures/bitmaps with palette indices near 0x80).
    if encoding == Pcm8Encoding::Unsigned {
        if mean_x.abs() > 8.0 || r1 < 0.88 {
            return None;
        }
        if n > 8 {
            let pairs8 = (n - 8) as f64;
            let cov8 = (sum_x_lag8 / pairs8) - mean_x * mean_x;
            let r8 = cov8 / var_x;
            if r8 >= r1 * 0.70 {
                return None;
            }
        }
    }

    // Zero-crossing rate in audio band (rejects DC ramps and white noise)
    let zcr = (zcr_count as f64) / pairs;
    if !(0.005..=0.32).contains(&zcr) {
        return None;
    }

    Some(mean_abs_dx)
}

#[inline]
fn block_passes_pcm8(blk: &[u8], encoding: Pcm8Encoding, effective_rom_len: usize) -> bool {
    block_pcm8_score(blk, encoding, effective_rom_len).is_some()
}

/// Detect whether a 512 B block is a valid PCM8 waveform block and return its best encoding.
fn classify_pcm8_block(blk: &[u8], effective_rom_len: usize) -> Option<Pcm8Encoding> {
    let s = block_pcm8_score(blk, Pcm8Encoding::Signed, effective_rom_len);
    let u = block_pcm8_score(blk, Pcm8Encoding::Unsigned, effective_rom_len);
    match (s, u) {
        (Some(sdx), Some(udx)) => {
            if sdx <= udx {
                Some(Pcm8Encoding::Signed)
            } else {
                Some(Pcm8Encoding::Unsigned)
            }
        }
        (Some(_), None) => Some(Pcm8Encoding::Signed),
        (None, Some(_)) => Some(Pcm8Encoding::Unsigned),
        (None, None) => None,
    }
}

/// Validate a `audio.gba-pcm8-pool` slice for `gbakit map verify`.
pub fn validate_pcm8_pool_slice(slice: &[u8], rom_len: usize) -> Result<Pcm8Encoding, String> {
    if slice.len() < MIN_PCM8_POOL_BYTES {
        return Err(format!(
            "PCM8 pool too short ({} < {} bytes)",
            slice.len(),
            MIN_PCM8_POOL_BYTES
        ));
    }
    if !slice.len().is_multiple_of(4) {
        return Err(format!("PCM8 pool size {} is not 4-byte aligned", slice.len()));
    }
    // Check every 512 B window for explicit ARM/Thumb function prologues
    let mut check_pos = 0usize;
    while check_pos < slice.len() {
        let check_end = (check_pos + PCM8_BLOCK_BYTES).min(slice.len());
        if pcm8_block_has_explicit_prologue(&slice[check_pos..check_end]) {
            return Err("PCM8 pool contains ARM/Thumb code prologues".to_string());
        }
        check_pos += PCM8_BLOCK_BYTES;
    }

    let effective_len = rom_len.min(MAX_ROM_SIZE).max(slice.len());
    let mut best: Option<(Pcm8Encoding, f64)> = None;
    for encoding in [Pcm8Encoding::Signed, Pcm8Encoding::Unsigned] {
        let Some(agg_dx) = block_pcm8_score(slice, encoding, effective_len) else {
            continue;
        };
        let mut total_blocks = 0usize;
        let mut valid_blocks = 0usize;
        let mut pos = 0usize;
        while pos + PCM8_BLOCK_BYTES <= slice.len() {
            total_blocks += 1;
            if block_passes_pcm8(&slice[pos..pos + PCM8_BLOCK_BYTES], encoding, effective_len) {
                valid_blocks += 1;
            }
            pos += PCM8_BLOCK_BYTES;
        }
        if total_blocks >= 4
            && valid_blocks * 100 >= total_blocks * 75
            && best.is_none_or(|(_, b_dx)| agg_dx < b_dx)
        {
            best = Some((encoding, agg_dx));
        }
    }

    best.map(|(enc, _)| enc)
        .ok_or_else(|| "slice failed smooth PCM8 waveform validation".to_string())
}

/// Scan an unclaimed byte range `[range_start, range_end)` of `rom` for
/// contiguous 8-bit PCM audio wave pools (`audio.gba-pcm8-pool`).
#[must_use]
pub fn scan_contiguous_pcm8_pools_in_range(
    rom: &[u8],
    range_start: usize,
    range_end: usize,
) -> Vec<ContiguousPcm8Pool> {
    let effective_len = rom.len().min(MAX_ROM_SIZE);
    let end = range_end.min(effective_len);
    let start = range_start.max(HEADER_SIZE);
    let mut pos = (start.saturating_add(3)) & !3;
    if pos >= end || end - pos < MIN_PCM8_POOL_BYTES {
        return Vec::new();
    }

    let mut out = Vec::new();
    while pos + MIN_PCM8_POOL_BYTES <= end {
        let Some(enc) = classify_pcm8_block(&rom[pos..pos + PCM8_BLOCK_BYTES], effective_len)
        else {
            pos += PCM8_SCAN_STEP;
            continue;
        };

        // Extend forward in 512 B blocks while matching `enc` (allowing at most 1
        // non-code quiet/transition block bridged by another valid block).
        let run_start = pos;
        let mut run_end = pos + PCM8_BLOCK_BYTES;
        let mut cursor = run_end;
        while cursor + PCM8_BLOCK_BYTES <= end {
            let blk = &rom[cursor..cursor + PCM8_BLOCK_BYTES];
            if block_passes_pcm8(blk, enc, effective_len) {
                run_end = cursor + PCM8_BLOCK_BYTES;
                cursor = run_end;
            } else if !pcm8_block_has_explicit_prologue(blk)
                && cursor + 2 * PCM8_BLOCK_BYTES <= end
                && block_passes_pcm8(
                    &rom[cursor + PCM8_BLOCK_BYTES..cursor + 2 * PCM8_BLOCK_BYTES],
                    enc,
                    effective_len,
                )
            {
                run_end = cursor + 2 * PCM8_BLOCK_BYTES;
                cursor = run_end;
            } else {
                break;
            }
        }

        let (trim_start, trim_end) = trim_table_padding(&rom[run_start..run_end], run_start);
        let run_len = trim_end.saturating_sub(trim_start);
        if run_len >= MIN_PCM8_POOL_BYTES {
            if let Ok(verified_enc) =
                validate_pcm8_pool_slice(&rom[trim_start..trim_end], effective_len)
            {
                out.push(ContiguousPcm8Pool {
                    offset: trim_start,
                    size: run_len,
                    encoding: verified_enc,
                });
                pos = run_end;
                continue;
            }
        }
        pos = run_end.max(run_start + PCM8_SCAN_STEP);
    }

    out
}

/// Scan an entire ROM (past `0xC0`) for contiguous PCM8 wave pools.
#[must_use]
pub fn scan_contiguous_pcm8_pools(rom: &[u8]) -> Vec<ContiguousPcm8Pool> {
    scan_contiguous_pcm8_pools_in_range(rom, HEADER_SIZE, rom.len().min(MAX_ROM_SIZE))
}

// ---------------------------------------------------------------------------
// Scanner 3: `rom.data-table` (Enhanced Fixed-Stride Record Tables)
// ---------------------------------------------------------------------------

/// A discovered unclaimed fixed-stride record table (`rom.data-table`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContiguousDataTable {
    /// ROM file offset where the table begins (4-byte aligned).
    pub offset: usize,
    /// Exact byte length (`stride * count`, `>= 1024`).
    pub size: usize,
    /// Detected even record stride in `8..=128`.
    pub stride: usize,
    /// Number of complete records (`>= 16`).
    pub count: usize,
    /// Coprime entropy drop `min(H_col(stride+1), H_col(stride-1)) - H_col(stride)`.
    pub coprime_drop: f64,
}

fn column_entropies_vec(records: &RuntimeFixedRecords<'_>) -> Vec<f64> {
    let stride = records.stride();
    let row_count = records.len();
    if row_count == 0 || stride == 0 {
        return vec![0.0; stride];
    }
    let n = row_count as f64;
    let mut entropies = Vec::with_capacity(stride);
    let mut counts = [0u32; 256];
    for col in 0..stride {
        counts.fill(0);
        for row in records.iter() {
            counts[row[col] as usize] += 1;
        }
        let mut h = 0.0f64;
        for &c in &counts {
            if c > 0 {
                let p = f64::from(c) / n;
                h -= p * p.log2();
            }
        }
        entropies.push(h);
    }
    entropies
}

fn mean_col_entropy_at(slice: &[u8], stride: usize) -> Option<f64> {
    if stride == 0 || slice.len() < stride.checked_mul(8)? {
        return None;
    }
    let aligned = (slice.len() / stride) * stride;
    let recs = RuntimeFixedRecords::new(&slice[..aligned], stride).ok()?;
    let cols = column_entropies_vec(&recs);
    Some(cols.iter().sum::<f64>() / (stride as f64))
}

fn is_padding_or_uniform_table(bytes: &[u8]) -> bool {
    let mut seen = [false; 256];
    let mut distinct = 0usize;
    let mut pad = 0usize;
    for &b in bytes {
        if !seen[b as usize] {
            seen[b as usize] = true;
            distinct += 1;
        }
        if b == 0x00 || b == 0xFF {
            pad += 1;
        }
    }
    distinct <= 3 || pad * 100 >= bytes.len() * 90
}

fn trim_table_padding(slice: &[u8], base: usize) -> (usize, usize) {
    let mut s = 0usize;
    let mut e = slice.len();
    while s + 8 <= e {
        let b = slice[s];
        if (b == 0x00 || b == 0xFF) && slice[s..s + 8].iter().all(|&x| x == b) {
            let mut run = s + 8;
            while run < e && slice[run] == b {
                run += 1;
            }
            s = run & !3;
        } else {
            break;
        }
    }
    while e >= s + 8 {
        let b = slice[e - 1];
        if (b == 0x00 || b == 0xFF) && slice[e - 8..e].iter().all(|&x| x == b) {
            let mut run = e - 8;
            while run > s && slice[run - 1] == b {
                run -= 1;
            }
            e = (run.saturating_add(3).min(slice.len())) & !3;
            if e < run {
                e = run;
            }
        } else {
            break;
        }
    }
    (base + s, base + e)
}

/// Evaluate whether `slice` is a strictly valid fixed-stride record table at `stride`,
/// assuming window-level padding/ASCII/code/PCM8 checks already passed and `h_overall`
/// is provided (or computed on demand).
fn evaluate_data_table_stride_core(
    aligned: &[u8],
    stride: usize,
    rows: usize,
    h_overall: f64,
    effective_rom_len: usize,
) -> Option<f64> {
    let records = RuntimeFixedRecords::new(aligned, stride).ok()?;
    let col_h = column_entropies_vec(&records);
    let mean_col = col_h.iter().sum::<f64>() / (stride as f64);
    let min_col = col_h.iter().copied().fold(f64::INFINITY, f64::min);
    let max_col = col_h.iter().copied().fold(0.0f64, f64::max);

    if mean_col < 0.25 || min_col >= 1.8 || max_col < 1.2 {
        return None;
    }
    // Strong column-to-column contrast (rejects 4bpp/8bpp tilesets whose columns have uniform entropy)
    if max_col - min_col < 2.0 {
        return None;
    }

    let entropy_drop = h_overall - mean_col;
    if entropy_drop < 0.85 || mean_col > h_overall * 0.78 {
        return None;
    }

    let h_plus = mean_col_entropy_at(aligned, stride + 1)?;
    let coprime_plus = h_plus - mean_col;
    if coprime_plus < 0.65 {
        return None;
    }
    let h_minus = mean_col_entropy_at(aligned, stride - 1)?;
    let coprime_minus = h_minus - mean_col;
    let coprime_drop = coprime_plus.min(coprime_minus);
    if coprime_drop < 0.65 {
        return None;
    }

    // Count structured/constrained columns, varying columns, and ROM pointer columns
    let min_bus = ROM_BUS_BASE.saturating_add(HEADER_SIZE as u32);
    let max_bus = ROM_BUS_BASE.saturating_add(effective_rom_len as u32);
    let mut ptr_cols = 0usize;
    let mut ptr_col_mask = vec![false; stride];
    for col in (0..stride).step_by(4) {
        if col + 4 > stride {
            break;
        }
        let mut valid_ptrs = 0usize;
        let mut nulls = 0usize;
        for row in records.iter() {
            let v = u32::from_le_bytes([row[col], row[col + 1], row[col + 2], row[col + 3]]);
            if v >= min_bus && v < max_bus {
                valid_ptrs += 1;
            } else if v == 0 {
                nulls += 1;
            }
        }
        if valid_ptrs * 100 >= rows * 60 && (valid_ptrs + nulls) * 100 >= rows * 90 {
            ptr_cols += 1;
            for m in &mut ptr_col_mask[col..col + 4] {
                *m = true;
            }
        }
    }

    let mut structured_cols = 0usize;
    let mut varying_cols = 0usize;
    for col in 0..stride {
        let mut zero_or_ff = 0usize;
        for row in records.iter() {
            let b = row[col];
            if b == 0x00 || b == 0xFF {
                zero_or_ff += 1;
            }
        }
        if col_h[col] <= 1.2 || zero_or_ff * 100 >= rows * 85 || ptr_col_mask[col] {
            structured_cols += 1;
        }
        if col_h[col] >= 2.2 {
            varying_cols += 1;
        }
    }

    if structured_cols < (stride / 4).max(2) {
        return None;
    }
    if varying_cols < 2 && !(varying_cols >= 1 && ptr_cols >= 1) {
        return None;
    }

    // Extra 4bpp/8bpp tile guard for multiples of 32 bytes (32, 64, 96, 128)
    if stride.is_multiple_of(32) && ptr_cols == 0 && (coprime_drop < 0.90 || max_col - min_col < 2.5)
    {
        return None;
    }

    // Distinct rows check (rejects repeating fill/tile patterns)
    let mut row_counts: BTreeMap<&[u8], usize> = BTreeMap::new();
    let mut max_freq = 0usize;
    for row in records.iter() {
        let c = row_counts.entry(row).or_insert(0);
        *c += 1;
        if *c > max_freq {
            max_freq = *c;
        }
    }
    let min_distinct = (rows / 4).max(8).min(rows);
    if row_counts.len() < min_distinct || max_freq * 100 >= rows * 35 {
        return None;
    }

    Some(coprime_drop)
}

/// Evaluate whether `slice` is a strictly valid fixed-stride record table at `stride`.
/// Returns `Some(coprime_drop)` on pass.
fn evaluate_data_table_stride(
    slice: &[u8],
    stride: usize,
    effective_rom_len: usize,
    min_rows: usize,
    min_bytes: usize,
) -> Option<f64> {
    if !(4..=128).contains(&stride) || !DATA_TABLE_STRIDES.contains(&stride) {
        return None;
    }
    let rows = slice.len() / stride;
    let byte_len = rows * stride;
    if rows < min_rows || byte_len < min_bytes {
        return None;
    }
    let aligned = &slice[..byte_len];
    if is_padding_or_uniform_table(aligned) || is_ascii_like_block(aligned) {
        return None;
    }
    if table_has_code_signature(aligned) {
        return None;
    }
    // Reject smooth PCM8 audio waveforms
    if aligned.len() >= PCM8_BLOCK_BYTES
        && (block_passes_pcm8(&aligned[..PCM8_BLOCK_BYTES], Pcm8Encoding::Signed, effective_rom_len)
            || block_passes_pcm8(
                &aligned[..PCM8_BLOCK_BYTES],
                Pcm8Encoding::Unsigned,
                effective_rom_len,
            ))
    {
        return None;
    }

    let h_overall = shannon_entropy(aligned);
    if !(1.2..=7.2).contains(&h_overall) {
        return None;
    }

    evaluate_data_table_stride_core(aligned, stride, rows, h_overall, effective_rom_len)
}

/// Evaluate whether `slice` is a standalone non-monotonic `0x08xxxxxx` ROM data
/// pointer array (`>= 64 B`, `% 4 == 0`, `>= 75%` valid in-bounds 4-byte-aligned
/// ROM data pointers, remainder `0x00000000`/`0xFFFFFFFF`, `>= 4` distinct targets,
/// no code signatures).
fn is_valid_standalone_ptr_table(slice: &[u8], effective_rom_len: usize) -> bool {
    if slice.len() < MIN_PTR_TABLE_BYTES || !slice.len().is_multiple_of(4) {
        return false;
    }
    if table_has_code_signature(slice) {
        return false;
    }
    let words = slice.as_chunks::<4>().0;
    let total = words.len();
    if total < 16 {
        return false;
    }
    let min_bus = ROM_BUS_BASE.saturating_add(HEADER_SIZE as u32);
    let max_bus = ROM_BUS_BASE.saturating_add(effective_rom_len as u32);
    let mut valid_ptrs = 0usize;
    let mut sentinels = 0usize;
    let mut distinct: HashSet<u32> = HashSet::new();
    for &wb in words {
        if wb[0] == wb[1] && wb[1] == wb[2] && wb[2] == wb[3] {
            let v = u32::from_le_bytes(wb);
            if v == 0 || v == 0xFFFF_FFFF {
                sentinels += 1;
            }
            continue;
        }
        let v = u32::from_le_bytes(wb);
        // Require 4-byte-aligned targets (`(v & 3) == 0`): rejects all odd-bit Thumb
        // code pointers (`addr | 1`) and 2-byte-aligned Thumb switch jump targets.
        if v >= min_bus && v < max_bus && (v & 3) == 0 {
            valid_ptrs += 1;
            if distinct.len() < 16 {
                distinct.insert(v);
            }
        }
    }
    distinct.len() >= 4
        && valid_ptrs * 100 >= total * 75
        && (valid_ptrs + sentinels) * 100 >= total * 95
}

/// Reject GCC Thumb/ARM switch jump tables and function-pointer vtables:
/// - Reject if `>= 25%` of targets point within `+-32 KiB` of the table itself.
/// - Reject if `>= 2` sampled targets begin with a Thumb/ARM function prologue.
/// - Reject if the `256 B` immediately before or after the table has code signatures.
fn standalone_ptr_table_looks_like_code_table(
    rom: &[u8],
    start: usize,
    end: usize,
    effective_len: usize,
) -> bool {
    // Check immediate surrounding code context
    let pre_start = start.saturating_sub(256).max(HEADER_SIZE);
    if start - pre_start >= 64 && window_has_code_signature(&rom[pre_start..start]) {
        return true;
    }
    let post_end = end.saturating_add(256).min(effective_len);
    if post_end - end >= 64 && window_has_code_signature(&rom[end..post_end]) {
        return true;
    }

    let min_bus = ROM_BUS_BASE.saturating_add(HEADER_SIZE as u32);
    let max_bus = ROM_BUS_BASE.saturating_add(effective_len as u32);
    let words = rom[start..end].as_chunks::<4>().0;
    let mut valid_ptrs = 0usize;
    let mut nearby_ptrs = 0usize;
    let mut prologue_targets = 0usize;
    let mut checked_targets: HashSet<usize> = HashSet::new();
    for &wb in words {
        let v = u32::from_le_bytes(wb);
        if v >= min_bus && v < max_bus && (v & 3) == 0 {
            let target = (v - ROM_BUS_BASE) as usize;
            valid_ptrs += 1;
            if target.abs_diff(start) < 32 * 1024 {
                nearby_ptrs += 1;
            }
            if checked_targets.len() < 16 && checked_targets.insert(target) && target + 4 <= rom.len()
            {
                let hw0 = u16::from_le_bytes([rom[target], rom[target + 1]]);
                let w0 = u32::from_le_bytes([
                    rom[target],
                    rom[target + 1],
                    rom[target + 2],
                    rom[target + 3],
                ]);
                if (hw0 & 0xFF00) == 0xB500 || (w0 & 0xFFFF_4000) == 0xE92D_4000 {
                    prologue_targets += 1;
                }
            }
        }
    }
    if valid_ptrs == 0 {
        return true;
    }
    (nearby_ptrs * 100 >= valid_ptrs * 25) || prologue_targets >= 2
}

/// Scan an unclaimed range `[start, end)` for standalone non-monotonic `0x08xxxxxx`
/// data pointer arrays (`>= 16` entries = `>= 64 B`).
fn scan_standalone_ptr_tables_in_range(
    rom: &[u8],
    start: usize,
    end: usize,
    effective_len: usize,
) -> Vec<ContiguousDataTable> {
    let min_bus = ROM_BUS_BASE.saturating_add(HEADER_SIZE as u32);
    let max_bus = ROM_BUS_BASE.saturating_add(effective_len as u32);
    let is_ptr_or_sentinel = |off: usize| -> (bool, bool) {
        if off + 4 > end {
            return (false, false);
        }
        let wb = [rom[off], rom[off + 1], rom[off + 2], rom[off + 3]];
        let v = u32::from_le_bytes(wb);
        if v == 0 || v == 0xFFFF_FFFF {
            return (false, true);
        }
        if wb[0] == wb[1] && wb[1] == wb[2] && wb[2] == wb[3] {
            return (false, false);
        }
        (v >= min_bus && v < max_bus && (v & 3) == 0, false)
    };

    let mut out = Vec::new();
    let mut pos = (start.saturating_add(3)) & !3;
    while pos + MIN_PTR_TABLE_BYTES <= end {
        let (is_ptr, _) = is_ptr_or_sentinel(pos);
        if !is_ptr {
            pos += 4;
            continue;
        }
        let run_start = pos;
        let mut cursor = pos;
        let mut last_ptr_end = pos;
        let mut consec_sentinels = 0usize;
        while cursor + 4 <= end {
            let (p, s) = is_ptr_or_sentinel(cursor);
            if p {
                consec_sentinels = 0;
                cursor += 4;
                last_ptr_end = cursor;
            } else if s && consec_sentinels < 3 {
                consec_sentinels += 1;
                cursor += 4;
            } else {
                break;
            }
        }
        let run_len = last_ptr_end.saturating_sub(run_start);
        if run_len >= MIN_PTR_TABLE_BYTES
            && is_valid_standalone_ptr_table(&rom[run_start..last_ptr_end], effective_len)
            && !standalone_ptr_table_looks_like_code_table(
                rom,
                run_start,
                last_ptr_end,
                effective_len,
            )
        {
            out.push(ContiguousDataTable {
                offset: run_start,
                size: run_len,
                stride: 4,
                count: run_len / 4,
                coprime_drop: 2.0,
            });
            pos = last_ptr_end;
        } else {
            pos = cursor.max(run_start + 4);
        }
    }
    out
}

fn detect_best_stride_in_window(
    window: &[u8],
    effective_rom_len: usize,
) -> Option<(usize, f64)> {
    // Hoist window-level checks ONCE before testing all 26 candidate strides
    if window.len() < MIN_DATA_TABLE_BYTES
        || is_padding_or_uniform_table(window)
        || is_ascii_like_block(window)
        || table_has_code_signature(window)
    {
        return None;
    }
    if window.len() >= PCM8_BLOCK_BYTES
        && (block_passes_pcm8(&window[..PCM8_BLOCK_BYTES], Pcm8Encoding::Signed, effective_rom_len)
            || block_passes_pcm8(
                &window[..PCM8_BLOCK_BYTES],
                Pcm8Encoding::Unsigned,
                effective_rom_len,
            ))
    {
        return None;
    }
    let h_overall = shannon_entropy(window);
    if !(1.2..=7.2).contains(&h_overall) {
        return None;
    }

    let min_bytes = window.len().min(MIN_DATA_TABLE_BYTES);
    let mut best: Vec<(usize, f64)> = Vec::new();
    for &stride in DATA_TABLE_STRIDES {
        let rows = window.len() / stride;
        let byte_len = rows * stride;
        if rows < 12 || byte_len < min_bytes {
            continue;
        }
        if let Some(drop) = evaluate_data_table_stride_core(
            &window[..byte_len],
            stride,
            rows,
            h_overall,
            effective_rom_len,
        ) {
            best.push((stride, drop));
        }
    }
    if best.is_empty() {
        return None;
    }
    let &(best_stride, best_drop) = best
        .iter()
        .max_by(|a, b| a.1.total_cmp(&b.1).then_with(|| b.0.cmp(&a.0)))?;

    // Prefer a smaller exact divisor when its coprime drop is essentially tied
    let mut chosen = (best_stride, best_drop);
    for &(s, d) in &best {
        if s < chosen.0 && chosen.0.is_multiple_of(s) && d >= best_drop * 0.88 {
            chosen = (s, d);
        }
    }
    Some(chosen)
}

/// Validate a `rom.data-table` slice for `gbakit map verify`.
pub fn validate_data_table_slice(slice: &[u8], rom_len: usize) -> Result<usize, String> {
    let effective_len = rom_len.min(MAX_ROM_SIZE).max(slice.len());
    if slice.len() >= MIN_PTR_TABLE_BYTES && is_valid_standalone_ptr_table(slice, effective_len) {
        return Ok(4);
    }
    if slice.len() < MIN_DATA_TABLE_BYTES {
        return Err(format!(
            "data table too short ({} < {} bytes)",
            slice.len(),
            MIN_DATA_TABLE_BYTES
        ));
    }
    for &stride in DATA_TABLE_STRIDES {
        let min_rows = if stride >= 32 { 12 } else { MIN_DATA_TABLE_ROWS };
        if slice.len().is_multiple_of(stride)
            && evaluate_data_table_stride(
                slice,
                stride,
                effective_len,
                min_rows,
                MIN_DATA_TABLE_BYTES,
            )
            .is_some()
        {
            return Ok(stride);
        }
    }
    Err("slice failed fixed-stride record table validation".to_string())
}

/// Scan an unclaimed byte range `[range_start, range_end)` of `rom` for
/// fixed-stride record tables and standalone non-monotonic `0x08xxxxxx` pointer
/// tables (`rom.data-table`).
#[must_use]
pub fn scan_contiguous_data_tables_in_range(
    rom: &[u8],
    range_start: usize,
    range_end: usize,
) -> Vec<ContiguousDataTable> {
    let effective_len = rom.len().min(MAX_ROM_SIZE);
    let end = range_end.min(effective_len);
    let start = range_start.max(HEADER_SIZE);
    let start_aligned = (start.saturating_add(3)) & !3;
    if start_aligned >= end || end - start_aligned < MIN_PTR_TABLE_BYTES {
        return Vec::new();
    }

    let mut candidates: Vec<ContiguousDataTable> =
        scan_standalone_ptr_tables_in_range(rom, start_aligned, end, effective_len);

    if end - start_aligned >= MIN_DATA_TABLE_BYTES {
        const WIN_LARGE: usize = 2048;
        const WIN_STEP: usize = 256;

        let mut hits: Vec<(usize, usize, usize)> = Vec::new(); // (win_start, win_end, stride)
        let mut pos = start_aligned;
        while pos + MIN_DATA_TABLE_BYTES <= end {
            let win_len = (end - pos).min(WIN_LARGE);
            let win = &rom[pos..pos + win_len];
            if let Some((stride, _)) = detect_best_stride_in_window(win, effective_len) {
                hits.push((pos, pos + win_len, stride));
            }
            pos += WIN_STEP;
        }

        // Merge adjacent/overlapping windows sharing the same winning stride
        let mut merged: Vec<(usize, usize, usize)> = Vec::new();
        for (ws, we, stride) in hits {
            if let Some(last) = merged.last_mut() {
                if last.2 == stride && ws <= last.1 {
                    if we > last.1 {
                        last.1 = we;
                    }
                    continue;
                }
            }
            merged.push((ws, we, stride));
        }

        // Validate each merged region strictly
        for (ms, me, stride) in merged {
            let (ts, te) = trim_table_padding(&rom[ms..me], ms);
            if te <= ts {
                continue;
            }
            let min_rows = if stride >= 32 { 12 } else { MIN_DATA_TABLE_ROWS };
            let rows = (te - ts) / stride;
            let byte_len = rows * stride;
            if rows < min_rows || byte_len < MIN_DATA_TABLE_BYTES {
                continue;
            }
            if let Some(drop) = evaluate_data_table_stride(
                &rom[ts..ts + byte_len],
                stride,
                effective_len,
                min_rows,
                MIN_DATA_TABLE_BYTES,
            ) {
                candidates.push(ContiguousDataTable {
                    offset: ts,
                    size: byte_len,
                    stride,
                    count: rows,
                    coprime_drop: drop,
                });
            }
        }
    }

    if candidates.is_empty() {
        return Vec::new();
    }

    // Resolve any overlapping candidates deterministically (strongest coprime_drop wins)
    candidates.sort_by(|a, b| {
        b.coprime_drop
            .total_cmp(&a.coprime_drop)
            .then_with(|| b.size.cmp(&a.size))
            .then_with(|| a.stride.cmp(&b.stride))
            .then_with(|| a.offset.cmp(&b.offset))
    });

    let mut accepted: Vec<ContiguousDataTable> = Vec::new();
    for cand in candidates {
        let c_end = cand.offset + cand.size;
        let overlaps = accepted
            .iter()
            .any(|a| cand.offset < a.offset + a.size && a.offset < c_end);
        if !overlaps {
            accepted.push(cand);
        }
    }
    accepted.sort_by_key(|t| t.offset);
    accepted
}

/// Scan an entire ROM (past `0xC0`) for unclaimed fixed-stride data tables.
#[must_use]
pub fn scan_contiguous_data_tables(rom: &[u8]) -> Vec<ContiguousDataTable> {
    scan_contiguous_data_tables_in_range(rom, HEADER_SIZE, rom.len().min(MAX_ROM_SIZE))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_base_rom(size: usize) -> Vec<u8> {
        let mut rom = vec![0xFFu8; size];
        // Minimal header placeholder
        rom[..HEADER_SIZE].fill(0x00);
        rom
    }

    #[test]
    fn detects_contiguous_ascii_string_bank() {
        let mut rom = make_base_rom(0x4000);
        let strings = [
            "New Game",
            "Continue Adventure",
            "Options and Sound Settings",
            "Player One Ready",
            "Select Your Character",
            "Stage Clear Bonus Points",
            "High Score Table",
            "Press Start Button",
            "Game Over Try Again",
            "Thank You For Playing",
            "Secret Level Unlocked",
            "Inventory Management",
        ];
        let mut off = 0x1000usize;
        for s in strings {
            rom[off..off + s.len()].copy_from_slice(s.as_bytes());
            off += s.len();
            rom[off] = 0;
            off += 1;
            // 4-byte align with NULs
            while !off.is_multiple_of(4) {
                rom[off] = 0;
                off += 1;
            }
        }

        let banks = scan_contiguous_string_banks(&rom);
        assert_eq!(banks.len(), 1);
        assert_eq!(banks[0].offset, 0x1000);
        assert_eq!(banks[0].encoding, StringBankEncoding::Ascii);
        assert_eq!(banks[0].string_count, strings.len());
        assert!(validate_string_bank_slice(&rom[banks[0].offset..banks[0].offset + banks[0].size]).is_ok());
    }

    #[test]
    fn detects_contiguous_sjis_string_bank() {
        let mut rom = make_base_rom(0x4000);
        // Valid JIS X 0208 Hiragana/Katakana Shift-JIS strings (each >= 8 bytes)
        let sjis_strings: &[&[u8]] = &[
            &[0x82, 0xA0, 0x82, 0xA2, 0x82, 0xA4, 0x82, 0xA6, 0x82, 0xA8, 0x82, 0xA9, 0x82, 0xAB, 0x82, 0xAD],
            &[0x82, 0xB1, 0x82, 0xF1, 0x82, 0xC9, 0x82, 0xBF, 0x82, 0xCD, 0x82, 0xA0, 0x82, 0xA2, 0x82, 0xA4],
            &[0x83, 0x41, 0x83, 0x43, 0x83, 0x65, 0x83, 0x80, 0x83, 0x58, 0x83, 0x67, 0x83, 0x8B, 0x83, 0x40],
            &[0x83, 0x51, 0x81, 0x5B, 0x83, 0x80, 0x83, 0x58, 0x83, 0x5E, 0x81, 0x5B, 0x83, 0x67, 0x82, 0xB3],
            &[0x82, 0xC4, 0x82, 0xC6, 0x82, 0xC8, 0x82, 0xCA, 0x82, 0xCC, 0x82, 0xCE, 0x82, 0xD0, 0x82, 0xD2],
            &[0x83, 0x70, 0x83, 0x8F, 0x81, 0x5B, 0x83, 0x41, 0x83, 0x62, 0x83, 0x76, 0x82, 0xB5, 0x82, 0xBD],
            &[0x82, 0xDC, 0x82, 0xDD, 0x82, 0xDE, 0x82, 0xDF, 0x82, 0xE0, 0x82, 0xE2, 0x82, 0xE4, 0x82, 0xE6],
            &[0x83, 0x8C, 0x83, 0x78, 0x83, 0x8B, 0x83, 0x41, 0x83, 0x62, 0x83, 0x76, 0x82, 0xA2, 0x82, 0xA4],
            &[0x82, 0xE7, 0x82, 0xE8, 0x82, 0xE9, 0x82, 0xEA, 0x82, 0xEB, 0x82, 0xED, 0x82, 0xF0, 0x82, 0xF1],
            &[0x83, 0x5A, 0x81, 0x5B, 0x83, 0x75, 0x82, 0xB5, 0x82, 0xDC, 0x82, 0xB7, 0x82, 0xA9, 0x81, 0x48],
            &[0x82, 0xA1, 0x82, 0xA3, 0x82, 0xA5, 0x82, 0xA7, 0x82, 0xA9, 0x82, 0xAB, 0x82, 0xAD, 0x82, 0xAF],
            &[0x82, 0xB0, 0x82, 0xB2, 0x82, 0xB4, 0x82, 0xB6, 0x82, 0xB8, 0x82, 0xBA, 0x82, 0xBC, 0x82, 0xBE],
            &[0x83, 0x42, 0x83, 0x44, 0x83, 0x46, 0x83, 0x48, 0x83, 0x4A, 0x83, 0x4C, 0x83, 0x4E, 0x83, 0x50],
            &[0x83, 0x52, 0x83, 0x54, 0x83, 0x56, 0x83, 0x58, 0x83, 0x5A, 0x83, 0x5C, 0x83, 0x5E, 0x83, 0x60],
            &[0x83, 0x62, 0x83, 0x64, 0x83, 0x66, 0x83, 0x68, 0x83, 0x6A, 0x83, 0x6C, 0x83, 0x6E, 0x83, 0x70],
            &[0x83, 0x72, 0x83, 0x74, 0x83, 0x76, 0x83, 0x78, 0x83, 0x7A, 0x83, 0x7C, 0x83, 0x7E, 0x83, 0x80],
        ];
        let mut off = 0x1000usize;
        for s in sjis_strings {
            rom[off..off + s.len()].copy_from_slice(s);
            off += s.len();
            rom[off] = 0;
            off += 1;
        }

        let banks = scan_contiguous_string_banks(&rom);
        assert_eq!(banks.len(), 1);
        assert_eq!(banks[0].offset, 0x1000);
        assert_eq!(banks[0].encoding, StringBankEncoding::ShiftJis);
        assert_eq!(banks[0].string_count, sjis_strings.len());
        assert!(validate_string_bank_slice(&rom[banks[0].offset..banks[0].offset + banks[0].size]).is_ok());
    }

    #[test]
    fn detects_signed_and_unsigned_pcm8_pools() {
        let mut rom = make_base_rom(0x10000);
        // Signed 8-bit sine+harmonic wave at 0x1000 (6 KiB)
        for i in 0..6144usize {
            let t = (i as f64) * 0.12;
            let sample = (t.sin() * 68.0 + (t * 2.3).sin() * 24.0).round().clamp(-127.0, 127.0) as i8;
            rom[0x1000 + i] = sample as u8;
        }
        // Unsigned 8-bit sine+harmonic wave at 0x4000 (6 KiB)
        for i in 0..6144usize {
            let t = (i as f64) * 0.15;
            let sample = (128.0 + t.sin() * 64.0 + (t * 1.9).cos() * 22.0).round().clamp(1.0, 254.0) as u8;
            rom[0x4000 + i] = sample;
        }

        let pools = scan_contiguous_pcm8_pools(&rom);
        assert_eq!(pools.len(), 2, "pools={pools:?}");
        assert_eq!(pools[0].offset, 0x1000);
        assert!((5632..=6144).contains(&pools[0].size));
        assert_eq!(pools[0].encoding, Pcm8Encoding::Signed);
        assert_eq!(pools[1].offset, 0x4000);
        assert!((5632..=6144).contains(&pools[1].size));
        assert_eq!(pools[1].encoding, Pcm8Encoding::Unsigned);
        assert!(validate_pcm8_pool_slice(&rom[0x1000..0x2800], rom.len()).is_ok());
        assert!(validate_pcm8_pool_slice(&rom[0x4000..0x5800], rom.len()).is_ok());
    }

    #[test]
    fn detects_fixed_stride_data_table_and_rejects_code_tiles_noise() {
        let mut rom = make_base_rom(0x20000);
        // 1. Clean 24-byte-stride enemy/item struct table at 0x1000 (128 rows = 3072 B)
        let stride = 24usize;
        let rows = 128usize;
        for r in 0..rows {
            let base = 0x1000 + r * stride;
            // u32 ROM pointer at +0
            let ptr = ROM_BUS_BASE + 0x10000 + (r as u32) * 32;
            rom[base..base + 4].copy_from_slice(&ptr.to_le_bytes());
            // u16 hp at +4 (high byte 0x00)
            let hp = (20u16 + (r as u16 * 7) % 230).to_le_bytes();
            rom[base + 4..base + 6].copy_from_slice(&hp);
            // u16 mp at +6 (high byte 0x00)
            let mp = (10u16 + (r as u16 * 13) % 180).to_le_bytes();
            rom[base + 6..base + 8].copy_from_slice(&mp);
            // u8 atk, def, spd, flags
            rom[base + 8] = ((r * 19 + 5) % 200) as u8;
            rom[base + 9] = 0x00;
            rom[base + 10] = ((r * 31 + 11) % 200) as u8;
            rom[base + 11] = 0x00;
            rom[base + 12] = (r % 4) as u8;
            rom[base + 13] = 0x00;
            rom[base + 14] = 0x00;
            rom[base + 15] = 0x01;
            // u32 second pointer at +16
            let ptr2 = ROM_BUS_BASE + 0x14000 + (r as u32) * 16;
            rom[base + 16..base + 20].copy_from_slice(&ptr2.to_le_bytes());
            // u16 exp + u16 reserved zero
            let exp = ((r as u16 * 37 + 17) % 250).to_le_bytes();
            rom[base + 20..base + 22].copy_from_slice(&exp);
            rom[base + 22] = 0x00;
            rom[base + 23] = 0x00;
        }

        // 2. Thumb code region at 0x4000 (4 KiB of PUSH {lr} / BL / POP {pc} functions)
        for f in 0..64usize {
            let base = 0x4000 + f * 64;
            rom[base..base + 2].copy_from_slice(&0xB510u16.to_le_bytes()); // PUSH {r4, lr}
            rom[base + 2..base + 4].copy_from_slice(&0x1C04u16.to_le_bytes()); // MOV r4, r0
            rom[base + 4..base + 6].copy_from_slice(&0xF000u16.to_le_bytes()); // BL hi
            rom[base + 6..base + 8].copy_from_slice(&0xF810u16.to_le_bytes()); // BL lo
            rom[base + 62..base + 64].copy_from_slice(&0xBD10u16.to_le_bytes()); // POP {r4, pc}
        }

        // 3. Pseudorandom noise at 0x8000 (8 KiB)
        let mut rng = 0x1234_5678u32;
        for b in &mut rom[0x8000..0xA000] {
            rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            *b = (rng >> 24) as u8;
        }

        // 4. Synthetic 4bpp tileset at 0xC000 (4 KiB: 128 tiles of 32 bytes with solid nibbles)
        for t in 0..128usize {
            let base = 0xC000 + t * 32;
            for i in 0..32usize {
                let nib = ((t + i) % 8) as u8;
                rom[base + i] = if i % 4 == 0 { 0x00 } else { (nib << 4) | nib };
            }
        }

        let tables = scan_contiguous_data_tables(&rom);
        assert_eq!(tables.len(), 1, "expected only the real table, got {tables:?}");
        assert_eq!(tables[0].offset, 0x1000);
        assert_eq!(tables[0].stride, 24);
        assert!(tables[0].size >= 2048);
        assert!(validate_data_table_slice(&rom[tables[0].offset..tables[0].offset + tables[0].size], rom.len()).is_ok());

        // None of the code, noise, or 4bpp tile regions should be detected by PCM8 or string scanners
        assert!(scan_contiguous_pcm8_pools(&rom).is_empty());
        assert!(scan_contiguous_string_banks(&rom).is_empty());
    }

    #[test]
    fn detects_latin1_prose_and_sjis_script_banks() {
        // 1. Latin-1 European multi-5 NUL-terminated string bank
        let mut rom = make_base_rom(0x8000);
        let euro_strings: &[&[u8]] = &[
            b"Le monstre \xe9quip\xe9 par cette carte gagne 500 points.",
            b"Biete 1 offenes Monster auf deiner Spielfeldseite an.",
            b"Mische dein Deck anschlie\xdfend gr\xfcndlich durch.",
            b"Toma el control de 1 monstruo de FUEGO en el Campo.",
            b"Questa carta non pu\xf2 essere evocata tramite Evocazione.",
            b"Selecciona una carta m\xe1gica de tu Cementerio ahora.",
            b"L'\xe9p\xe9e l\xe9gendaire augmente l'attaque du guerrier.",
            b"D\xe9truisez tous les monstres face recto sur le terrain.",
        ];
        let mut off = 0x1000usize;
        for s in euro_strings {
            rom[off..off + s.len()].copy_from_slice(s);
            off += s.len();
            rom[off] = 0;
            rom[off + 1] = 0;
            off += 2;
        }
        let banks = scan_contiguous_string_banks(&rom);
        assert_eq!(banks.len(), 1, "expected 1 Latin-1 bank, got {banks:?}");
        assert_eq!(banks[0].encoding, StringBankEncoding::Latin1);
        assert!(validate_string_bank_slice(&rom[banks[0].offset..banks[0].offset + banks[0].size]).is_ok());

        // 2. Continuous HTML/markup prose stream without NUL terminators (>= 512 B)
        let mut rom2 = make_base_rom(0x4000);
        let prose = b"<P><Z><h>Binomial<H><p>A binomial is any algebraic expression which consists of exactly two terms joined by addition or subtraction. In elementary algebra, polynomials are studied extensively across mathematics and physics courses. <P><Z><h>Periodic Table<H><p>The periodic table arranges all known chemical elements in order of increasing atomic number in a periodic manner so that elements with similar properties fall into vertical columns called groups. Every element has a unique symbol and atomic weight used throughout chemistry and engineering. These fundamental principles form the foundation of modern science and laboratory research. ";
        rom2[0x1000..0x1000 + prose.len()].copy_from_slice(prose);
        let banks2 = scan_contiguous_string_banks(&rom2);
        assert_eq!(banks2.len(), 1, "expected 1 prose bank, got {banks2:?}");
        assert_eq!(banks2[0].encoding, StringBankEncoding::ProseStream);
        assert!(validate_string_bank_slice(&rom2[banks2[0].offset..banks2[0].offset + banks2[0].size]).is_ok());
    }

    #[test]
    fn detects_soft_signed_pcm8_and_negative_i32_table_and_standalone_ptr_table() {
        let mut rom = make_base_rom(0x20000);

        // 1. Soft signed 8-bit PCM waveform (2.5 KiB, amplitude ~14) at 0x1000
        for i in 0..2560usize {
            let t = (i as f64) * 0.14;
            let sample = (t.sin() * 14.0 + (t * 2.1).cos() * 5.0).round() as i8;
            rom[0x1000 + i] = sample as u8;
        }
        let pools = scan_contiguous_pcm8_pools(&rom);
        assert_eq!(pools.len(), 1, "expected 1 soft signed PCM8 pool, got {pools:?}");
        assert_eq!(pools[0].encoding, Pcm8Encoding::Signed);
        assert!(validate_pcm8_pool_slice(&rom[pools[0].offset..pools[0].offset + pools[0].size], rom.len()).is_ok());

        // 2. 16-byte stride 3D fixed-point table with negative i32 (`0xFFFE`/`0xFFFF`) at 0x4000
        for r in 0..128usize {
            let base = 0x4000 + r * 16;
            rom[base..base + 4].copy_from_slice(&0x0000_0135u32.to_le_bytes());
            rom[base + 4..base + 8].copy_from_slice(&0u32.to_le_bytes());
            let neg_x = (-0x0001_0E38i32 - (r as i32) * 137).to_le_bytes();
            let neg_y = (-0x0001_14A0i32 - (r as i32) * 251).to_le_bytes();
            rom[base + 8..base + 12].copy_from_slice(&neg_x);
            rom[base + 12..base + 16].copy_from_slice(&neg_y);
        }

        // 3. Standalone non-monotonic 4-byte-aligned data pointer table (20 entries) at 0x6000
        //    pointing to distant data offsets (>= 32 KiB away)
        for i in 0..20usize {
            let target = 0x10000 + ((i * 7) % 20) * 64;
            let bus = ROM_BUS_BASE + target as u32;
            rom[0x6000 + i * 4..0x6000 + i * 4 + 4].copy_from_slice(&bus.to_le_bytes());
        }

        let tables = scan_contiguous_data_tables(&rom);
        assert!(
            tables
                .iter()
                .any(|t| (0x4000..0x4800).contains(&t.offset) && t.stride == 16 && t.size >= 1024),
            "expected negative-i32 16B stride table, got {tables:?}"
        );
        assert!(
            tables.iter().any(|t| t.offset == 0x6000 && t.stride == 4 && t.count == 20),
            "expected standalone non-monotonic pointer table, got {tables:?}"
        );
        for t in &tables {
            assert!(validate_data_table_slice(&rom[t.offset..t.offset + t.size], rom.len()).is_ok());
        }
    }
}
