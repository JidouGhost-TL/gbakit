//! Konami / Mobile21 ELF-wrapped M4A-header 4-bit ADPCM voice bank scanner
//! (`studio.m4a-elf-adpcm4`).
//!
//! Clean-room structural parser verified on *Mini Moni. - Mika no Happy Morning Chatty*
//! (`AHCJ`), which embeds `471` contiguous voice clips (`~3.33 MiB`) built from stripped
//! ELF `.o` object files containing:
//! 1. **16-byte M4A `WaveData` header**:
//!    - `+0x00`: `type_stat: u32 = 0`
//!    - `+0x04`: `freq: u32` (M4A pitch-scaled sample rate, e.g. `0x00D1_0C00`)
//!    - `+0x08`: `loop_start: u32` (`0` or `< num_samples`)
//!    - `+0x0C`: `num_samples: u32` (`256..=262_144`)
//! 2. **4-bit ADPCM nibble payload**: `ceil(num_samples / 2)` bytes immediately at `+0x10`.
//! 3. **Alignment / length glue (`4..=12` bytes)** followed by an **ELF32 `.o` metadata tail**
//!    starting with `\0.symtab\0.strtab\0.shstrtab\0.text\0.data\0.bss\0.rodata\0`,
//!    section header table (`8 × 40 B`), `.symtab` (`6 × 16 B`), and `.strtab`
//!    (`\0<ascii_symbol>\0`), 4-byte aligned to the exact start of the next entry.

#![forbid(unsafe_code)]

use formatkit_core::u32_at;

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_M4A_ELF_ADPCM4};
use crate::HEADER_SIZE;

/// Exact 49-byte ELF32 `.shstrtab` section-name table signature in the embedded `.o` tail.
const ELF_SHSTRTAB_SIG: &[u8] =
    b"\x00.symtab\x00.strtab\x00.shstrtab\x00.text\x00.data\x00.bss\x00.rodata\x00";

/// Minimum plausible M4A pitch-scaled frequency (`~2 kHz`).
const MIN_M4A_FREQ: u32 = 0x0020_0000;

/// Maximum plausible M4A pitch-scaled frequency (`~64 kHz`).
const MAX_M4A_FREQ: u32 = 0x0400_0000;

/// Minimum sample count per voice clip.
const MIN_SAMPLES: usize = 256;

/// Maximum sample count per voice clip (`256 KiB` samples = `128 KiB` packed ADPCM).
const MAX_SAMPLES: usize = 256 * 1024;

/// Offset from `ELF_SHSTRTAB_SIG` to the `.strtab` leading NUL + ASCII symbol name.
const STRTAB_REL_MIN: usize = 460;
const STRTAB_REL_MAX: usize = 476;

/// Parse one ELF-wrapped M4A 4-bit ADPCM entry at `slice[0]`, returning its exact
/// consumed byte length (aligned to 4 bytes relative to `base_offset`).
fn parse_entry_len(slice: &[u8], base_offset: usize) -> Option<usize> {
    if slice.len() < 16 + 128 + ELF_SHSTRTAB_SIG.len() + STRTAB_REL_MAX {
        return None;
    }
    let type_stat = u32_at(slice, 0).ok()?;
    let freq = u32_at(slice, 4).ok()?;
    let loop_start = u32_at(slice, 8).ok()? as usize;
    let num_samples = u32_at(slice, 12).ok()? as usize;

    if type_stat != 0
        || !(MIN_M4A_FREQ..=MAX_M4A_FREQ).contains(&freq)
        || (freq & 0xFF) != 0
        || !(MIN_SAMPLES..=MAX_SAMPLES).contains(&num_samples)
        || loop_start >= num_samples
    {
        return None;
    }

    let adpcm_end = 16 + num_samples.div_ceil(2);
    let search_lo = adpcm_end + 4;
    let search_hi = (adpcm_end + 16 + ELF_SHSTRTAB_SIG.len()).min(slice.len());
    if search_lo + ELF_SHSTRTAB_SIG.len() > search_hi {
        return None;
    }

    let rel_sig = slice[search_lo..search_hi]
        .windows(ELF_SHSTRTAB_SIG.len())
        .position(|w| w == ELF_SHSTRTAB_SIG)?;
    let sig_pos = search_lo + rel_sig;

    let tail_end_limit = (sig_pos + STRTAB_REL_MAX + 32).min(slice.len());
    if sig_pos + STRTAB_REL_MIN + 4 > tail_end_limit {
        return None;
    }

    // Locate the `.strtab` NUL-terminated ASCII symbol name near `sig_pos + 468`.
    for k in STRTAB_REL_MIN..=STRTAB_REL_MAX {
        let p = sig_pos + k;
        if p + 2 >= tail_end_limit {
            break;
        }
        if slice[p] == 0 && (0x21..=0x7E).contains(&slice[p + 1]) {
            let mut end = p + 1;
            while end < tail_end_limit && end - (p + 1) <= 24 && slice[end] != 0 {
                if !(0x20..=0x7E).contains(&slice[end]) {
                    end = tail_end_limit;
                    break;
                }
                end += 1;
            }
            if end < tail_end_limit && slice[end] == 0 && end > p + 1 {
                let raw_end = end + 1;
                let abs_aligned = align_up_4(base_offset + raw_end);
                let aligned_len = abs_aligned - base_offset;
                if aligned_len <= slice.len() {
                    return Some(aligned_len);
                }
                return Some(raw_end);
            }
        }
    }

    None
}

/// Validate a standalone `studio.m4a-elf-adpcm4` slice.
pub fn validate(slice: &[u8]) -> Result<(), String> {
    let consumed = parse_entry_len(slice, 0)
        .ok_or_else(|| "invalid m4a-elf-adpcm4 header or ELF metadata tail".to_string())?;
    // Allow 0..=3 byte alignment slack because `base_offset % 4` is 0 for standalone validation.
    if slice.len() < consumed.saturating_sub(3) || slice.len() > consumed + 3 {
        return Err(format!(
            "m4a-elf-adpcm4 consumed {consumed} incompatible with slice len {}",
            slice.len()
        ));
    }
    Ok(())
}

/// Scan a GBA ROM image for verified ELF-wrapped M4A 4-bit ADPCM voice clips.
pub fn scan_m4a_elf_adpcm4(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let n = rom.len();
    if n < HEADER_SIZE + 1024 {
        return Vec::new();
    }

    let mut out = Vec::new();
    let mut off = align_up_4(HEADER_SIZE);

    while off + 16 + 128 + ELF_SHSTRTAB_SIG.len() + STRTAB_REL_MAX <= n {
        // Fast pre-filter: type_stat == 0 and freq low byte == 0.
        if rom[off] == 0 && rom[off + 1] == 0 && rom[off + 2] == 0 && rom[off + 3] == 0 && rom[off + 4] == 0 {
            if let Some(len) = parse_entry_len(&rom[off..], off) {
                out.push(DetectedFormatExtent {
                    offset: off,
                    size: len,
                    format_id: FORMAT_ID_M4A_ELF_ADPCM4,
                    subkind: "m4a_elf_adpcm4",
                });
                off = align_up_4(off + len);
                continue;
            }
        }
        off += 4;
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_synthetic_entry(num_samples: usize, sym: &[u8]) -> Vec<u8> {
        let mut buf = Vec::new();
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&0x00D1_0C00u32.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&(num_samples as u32).to_le_bytes());
        let adpcm_bytes = num_samples.div_ceil(2);
        buf.extend(std::iter::repeat_n(0x91u8, adpcm_bytes));
        // 4-byte glue
        buf.extend_from_slice(&[0x01, 0x00, 0x00, 0x00]);
        let sig_pos = buf.len();
        buf.extend_from_slice(ELF_SHSTRTAB_SIG);
        // Pad up to sig_pos + 468
        buf.resize(sig_pos + 468, 0);
        buf.push(0);
        buf.extend_from_slice(sym);
        buf.push(0);
        while (buf.len() & 3) != 0 {
            buf.push(0);
        }
        buf
    }

    #[test]
    fn parses_and_scans_synthetic_elf_adpcm4_entries() {
        let mut rom = vec![0xFFu8; 0x2000];
        let e1 = build_synthetic_entry(1024, b"a001");
        let e2 = build_synthetic_entry(1535, b"a002");
        let o1 = 0x200usize;
        rom[o1..o1 + e1.len()].copy_from_slice(&e1);
        let o2 = o1 + e1.len();
        rom[o2..o2 + e2.len()].copy_from_slice(&e2);

        let hits = scan_m4a_elf_adpcm4(&rom);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].offset, o1);
        assert_eq!(hits[0].size, e1.len());
        assert_eq!(hits[1].offset, o2);
        assert_eq!(hits[1].size, e2.len());
        for h in &hits {
            validate(&rom[h.offset..h.offset + h.size]).expect("validate");
        }
    }
}
