//! Banpresto Super Robot Taisen `0xE0` 12-bit encoded text/script bank scanner (`text.srw-e0`).
//!
//! Strictly engine-gated on the 24-byte Thumb SRW `0xE0` string width-measurement prologue
//! (`AOGE` `0x08004168`), then validates contiguous ROM-pointer-referenced banks of
//! `0xFF`-terminated `0xE0..0xEF` 12-bit glyph-encoded dialogue/script strings.

#![forbid(unsafe_code)]

use std::collections::BTreeSet;

use formatkit_core::{Error, Result};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_SRW_E0_TEXT};

/// 24-byte Thumb prologue of Banpresto SRW `0xE0` 12-bit text measurement routine (`AOGE`).
const SRW_E0_ENGINE_SIG: &[u8] = &[
    0x70, 0xB5, 0x01, 0x1C, 0x00, 0x29, 0x01, 0xD1, 0x00, 0x20, 0x4E, 0xE0, 0x00, 0x23, 0x08,
    0x78, 0xFF, 0x28, 0x48, 0xD0, 0x19, 0x4E, 0x0C, 0x1C,
];

const MAX_STRING_LEN: usize = 4096;
const MIN_BANK_BYTES: usize = 64;

/// Returns `true` if `rom` embeds the Banpresto SRW `0xE0` text engine.
#[must_use]
pub fn has_srw_e0_engine(rom: &[u8]) -> bool {
    rom.windows(SRW_E0_ENGINE_SIG.len())
        .any(|w| w == SRW_E0_ENGINE_SIG)
}

/// Decoded SRW `0xE0` text/script bank (`text.srw-e0`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SrwE0TextBank {
    pub raw: Vec<u8>,
    pub string_count: usize,
    pub glyph_count: usize,
}

impl SrwE0TextBank {
    #[must_use]
    pub fn consumed_end(&self) -> usize {
        self.raw.len()
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Validate a single `0xFF`-terminated SRW `0xE0` encoded string at `slice[0..]`.
/// Returns `(consumed_bytes_including_0xff, glyph_count, e0_pair_count)`.
fn parse_one_string(slice: &[u8]) -> Option<(usize, usize, usize)> {
    let limit = slice.len().min(MAX_STRING_LEN);
    let mut i = 0usize;
    let mut glyphs = 0usize;
    let mut e0_pairs = 0usize;

    while i < limit {
        let b = slice[i];
        if b == 0xFF {
            if glyphs == 0 {
                return None;
            }
            return Some((i + 1, glyphs, e0_pairs));
        }
        if (0xE0..=0xEF).contains(&b) {
            if i + 1 >= limit {
                return None;
            }
            let lo = slice[i + 1];
            let glyph_id = (((b & 0x0F) as u16) << 8) | (lo as u16);
            if glyph_id > 0x0FFF {
                return None;
            }
            i += 2;
            glyphs += 1;
            e0_pairs += 1;
        } else if (0x58..=0x5F).contains(&b) || b < 0xE0 || b == 0xFD || b == 0xFE {
            i += 1;
            glyphs += 1;
        } else {
            // Unexpected control byte outside SRW text alphabet
            return None;
        }
    }
    None
}

/// Parse a Banpresto SRW `0xE0` encoded text bank from `slice`.
pub fn parse(slice: &[u8]) -> Result<SrwE0TextBank> {
    let mut pos = 0usize;
    let mut string_count = 0usize;
    let mut glyph_count = 0usize;
    let mut total_e0 = 0usize;

    while pos < slice.len() {
        let Some((len, g, e0)) = parse_one_string(&slice[pos..]) else {
            break;
        };
        if e0 == 0 && len < 4 {
            break;
        }
        pos += len;
        string_count += 1;
        glyph_count += g;
        total_e0 += e0;
    }

    if string_count == 0 || total_e0 == 0 {
        return Err(Error::InvalidField {
            what: "srw_e0_text_empty",
            value: 0,
        });
    }
    Ok(SrwE0TextBank {
        raw: slice[..pos].to_vec(),
        string_count,
        glyph_count,
    })
}

/// Scan a GBA ROM for verified Banpresto SRW `0xE0` encoded text/script banks.
#[must_use]
pub fn scan_srw_e0_text(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    if !has_srw_e0_engine(rom) || rom.len() < 0x1000 {
        return Vec::new();
    }
    let rlen = rom.len();

    // Collect 4-byte-aligned ROM pointers whose target starts with a valid SRW `0xE0` string.
    let mut seeds = BTreeSet::new();
    let mut off = 0usize;
    while off + 4 <= rlen {
        let ptr = u32::from_le_bytes([rom[off], rom[off + 1], rom[off + 2], rom[off + 3]]);
        if ptr >= 0x0804_0000 && (ptr & 3) == 0 {
            let target = (ptr - 0x0800_0000) as usize;
            if target + 8 <= rlen {
                if let Some((_, g, e0)) = parse_one_string(&rom[target..]) {
                    if e0 >= 2 && g >= 4 && e0 * 3 >= g {
                        seeds.insert(target);
                    }
                }
            }
        }
        off += 4;
    }

    if seeds.len() < 16 {
        return Vec::new();
    }

    // Group contiguous / near-contiguous verified SRW `0xE0` strings into banks.
    let mut out = Vec::new();
    let mut covered_end = 0usize;

    for seed in seeds {
        if seed < covered_end {
            continue;
        }
        let mut cur = seed;
        let bank_start = seed;
        let mut bank_end = seed;
        let mut strings = 0usize;
        let mut total_e0 = 0usize;
        let mut total_g = 0usize;

        while cur + 4 <= rlen {
            let Some((len, g, e0)) = parse_one_string(&rom[cur..]) else {
                break;
            };
            if e0 == 0 || e0 * 4 < g {
                break;
            }
            cur += len;
            strings += 1;
            total_e0 += e0;
            total_g += g;
            bank_end = cur;
            // Skip up to 3 alignment zero/0xFF padding bytes between strings
            let aligned = align_up_4(cur).min(rlen);
            if aligned > cur && rom[cur..aligned].iter().all(|&b| b == 0x00 || b == 0xFF) {
                cur = aligned;
            }
        }

        let size = bank_end.saturating_sub(bank_start);
        if size >= MIN_BANK_BYTES && strings >= 2 && total_e0 * 3 >= total_g {
            out.push(DetectedFormatExtent {
                format_id: FORMAT_ID_SRW_E0_TEXT,
                offset: bank_start,
                size,
                subkind: "srw_e0_text_bank",
            });
            covered_end = covered_end.max(align_up_4(bank_end));
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_synthetic_srw_e0_text_bank() {
        let mut rom = vec![0u8; 0x50000];
        rom[0x4000..0x4000 + SRW_E0_ENGINE_SIG.len()].copy_from_slice(SRW_E0_ENGINE_SIG);

        // Build 20 contiguous SRW `0xE0` strings starting at 0x42000
        let mut cur = 0x42000usize;
        for i in 0..20usize {
            let ptr_off = 0x10000 + i * 4;
            rom[ptr_off..ptr_off + 4].copy_from_slice(&(0x0800_0000u32 + cur as u32).to_le_bytes());
            for k in 0..8u8 {
                rom[cur] = 0xE0;
                rom[cur + 1] = 0x10 + k;
                cur += 2;
            }
            rom[cur] = 0xFF;
            cur += 1;
            cur = align_up_4(cur);
        }

        let hits = scan_srw_e0_text(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, 0x42000);
        assert!(hits[0].size >= 300);
    }
}
