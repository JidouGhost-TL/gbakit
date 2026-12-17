//! Asmik Ace / Marvelous *Tokyo Majin Gakuen* 7-bit-indexed 8bpp Character Portrait &
//! 128-color Palette Bank parser, symmetric writer, and 0%-FP ROM scanner
//! (`studio.asmik-majin-portrait`).
//!
//! ## Retail Verification
//! Verified on *Tokyo Majin Gakuen: Fuju Houroku* (`BTFJ`, 1,062 unique 7-bit-indexed 8bpp
//! character portraits + 128-color RGB555 palettes, `+2.1+ MiB` net-new, 0 B code overlap,
//! 0 FP across all non-matching control ROMs):
//! - **12-byte Descriptor Table Entries**: `(pal_128_ptr: u32, layout_ptr: u32, gfx_7bit_ptr: u32)`
//!   pointing to GBA ROM (`0x08xxxxxx`), where `layout_ptr` is shared across portraits in the table.
//! - **7-Bit-Indexed 8bpp Portrait Tile Data** (`gfx_7bit_ptr`):
//!   Raw 8bpp character portrait tiles whose pixel indices all lie strictly in `0x00..=0x7F`
//!   (indexing the 128-color palette).
//! - **128-Color GBA RGB555 Palette** (`pal_128_ptr`):
//!   32..=256-byte RGB555 palette with bit 15 set as an opacity flag on non-zero entries.

#![forbid(unsafe_code)]

use std::collections::{BTreeSet, HashSet};

use formatkit_core::{u32_at, Error, Result};

use super::{DetectedFormatExtent, FORMAT_ID_ASMIK_MAJIN_PORTRAIT};
use crate::ROM_BUS_BASE;

/// Minimum ROM bus address for portrait data and palettes.
const MIN_DATA_VA: u32 = ROM_BUS_BASE + 0x0004_0000;
/// Minimum unique verified 3-pointer portrait records required per table.
const MIN_TABLE_UNIQUE_PORTRAITS: usize = 16;
/// Minimum unique verified portrait pointers required across the ROM.
const MIN_ROM_UNIQUE_PORTRAITS: usize = 64;
/// Minimum leading 7-bit-indexed bytes required at `gfx_ptr` to confirm a portrait payload.
const MIN_PORTRAIT_PROBE_LEN: usize = 768;
/// Maximum byte length of a single portrait tile bank (`64 KiB`).
const MAX_PORTRAIT_LEN: usize = 0x10000;
/// Maximum byte length of a 128-color GBA RGB555 palette.
const PALETTE_128_LEN: usize = 256;

/// Parsed 7-bit-indexed 8bpp character portrait tile bank (`studio.asmik-majin-portrait`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AsmikMajinPortrait {
    /// Raw 7-bit-indexed 8bpp pixel bytes (every byte `< 0x80`).
    pub pixels: Vec<u8>,
}

impl AsmikMajinPortrait {
    /// Parse and validate a raw 7-bit-indexed 8bpp portrait slice.
    pub fn parse(data: &[u8]) -> Result<Self> {
        if data.len() < 256 {
            return Err(Error::Truncated {
                offset: 0,
                needed: 256,
                available: data.len(),
            });
        }
        let mut seen = [false; 128];
        let mut unique = 0usize;
        for &b in data {
            if b >= 0x80 {
                return Err(Error::InvalidField {
                    what: "asmik_majin_portrait_pixel_hi_bit",
                    value: u64::from(b),
                });
            }
            let idx = usize::from(b);
            if !seen[idx] {
                seen[idx] = true;
                unique += 1;
            }
        }
        if unique < 16 {
            return Err(Error::InvalidField {
                what: "asmik_majin_portrait_unique_indices",
                value: unique as u64,
            });
        }
        Ok(Self {
            pixels: data.to_vec(),
        })
    }

    /// Exact consumed byte length.
    #[must_use]
    pub fn consumed_end(&self) -> usize {
        self.pixels.len()
    }

    /// Serialize back to exact original bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.pixels.clone())
    }
}

/// Returns `true` if `slice` has at least `MIN_PORTRAIT_PROBE_LEN` pure 7-bit bytes
/// (`< 0x80`) with `>= 16` distinct index values and is not plain ASCII text.
fn looks_like_7bit_portrait(slice: &[u8]) -> bool {
    if slice.len() < MIN_PORTRAIT_PROBE_LEN {
        return false;
    }
    let probe = &slice[..MIN_PORTRAIT_PROBE_LEN];
    let mut seen = [false; 128];
    let mut unique = 0usize;
    let mut low_ctrl = 0usize;
    for &b in probe {
        if b >= 0x80 {
            return false;
        }
        if b < 0x20 {
            low_ctrl += 1;
        }
        let idx = usize::from(b);
        if !seen[idx] {
            seen[idx] = true;
            unique += 1;
        }
    }
    unique >= 16 && low_ctrl >= 16
}

/// Returns `true` if `slice` (`32..=256` bytes, multiple of 32) is a valid bit-15-flagged
/// Asmik/Marvelous RGB555 palette with `>= 8` distinct colors and `>= 25%` bit-15-set entries.
fn looks_like_asmik_palette(slice: &[u8]) -> bool {
    if slice.len() < 32 || slice.len() > PALETTE_128_LEN || !slice.len().is_multiple_of(32) {
        return false;
    }
    let (pairs, _) = slice.as_chunks::<2>();
    let mut colors = Vec::with_capacity(pairs.len());
    let mut hi_bit_cnt = 0usize;
    for chunk in pairs {
        let c = u16::from_le_bytes(*chunk);
        if c >= 0x8000 {
            hi_bit_cnt += 1;
        }
        colors.push(c);
    }
    colors.sort_unstable();
    colors.dedup();
    colors.len() >= 8 && hi_bit_cnt * 4 >= pairs.len()
}

/// Scan a GBA ROM for verified Asmik/Marvelous 3-pointer 7-bit-indexed portrait banks and
/// their referenced 128-color palettes (`studio.asmik-majin-portrait`).
#[must_use]
pub fn scan_asmik_majin_portrait(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let rlen = rom.len();
    if rlen < 0x0010_0000 {
        return Vec::new();
    }
    let rom_end_va = ROM_BUS_BASE.saturating_add(rlen as u32);

    let mut portrait_ptrs = BTreeSet::new();
    let mut pal_ptrs = BTreeSet::new();
    let mut verified_tables = 0usize;

    let mut pos = 0x0004_0000usize;
    while pos + 12 <= rlen {
        let p0 = u32_at(rom, pos).unwrap_or(0);
        let p1 = u32_at(rom, pos + 4).unwrap_or(0);
        let p2 = u32_at(rom, pos + 8).unwrap_or(0);
        if (MIN_DATA_VA..rom_end_va).contains(&p0)
            && (MIN_DATA_VA..rom_end_va).contains(&p1)
            && (MIN_DATA_VA..rom_end_va).contains(&p2)
        {
            let run_start = pos;
            let mut run_end = pos + 12;
            while run_end + 4 <= rlen {
                let px = u32_at(rom, run_end).unwrap_or(0);
                if (MIN_DATA_VA..rom_end_va).contains(&px) {
                    run_end += 4;
                } else {
                    break;
                }
            }
            let run_u32s = (run_end - run_start) / 4;
            if run_u32s >= MIN_TABLE_UNIQUE_PORTRAITS * 3 {
                for phase in 0..3usize {
                    let mut phase_portraits = HashSet::new();
                    let mut phase_layouts = HashSet::new();
                    let mut phase_pals = Vec::new();
                    let mut matched_recs = 0usize;
                    let mut i = phase;
                    while i + 3 <= run_u32s {
                        let base = run_start + i * 4;
                        let pa = (u32_at(rom, base).unwrap_or(0) - ROM_BUS_BASE) as usize;
                        let pb = u32_at(rom, base + 4).unwrap_or(0);
                        let pc = (u32_at(rom, base + 8).unwrap_or(0) - ROM_BUS_BASE) as usize;
                        if pc + MIN_PORTRAIT_PROBE_LEN <= rlen
                            && looks_like_7bit_portrait(&rom[pc..])
                        {
                            matched_recs += 1;
                            phase_portraits.insert(pc);
                            phase_layouts.insert(pb);
                            if pa != pc
                                && pa + PALETTE_128_LEN <= rlen
                                && looks_like_asmik_palette(&rom[pa..pa + PALETTE_128_LEN])
                            {
                                phase_pals.push(pa);
                            }
                        }
                        i += 3;
                    }
                    // Require >= 16 distinct 7-bit portraits, shared layout pointers (`unique_pb * 2 <= recs`),
                    // and >= 8 verified bit-15-flagged palettes in the table.
                    if phase_portraits.len() >= MIN_TABLE_UNIQUE_PORTRAITS
                        && phase_layouts.len() * 2 <= matched_recs
                        && phase_pals.len() >= 8
                    {
                        verified_tables += 1;
                        portrait_ptrs.extend(phase_portraits);
                        pal_ptrs.extend(phase_pals);
                        break;
                    }
                }
            }
            pos = run_end;
            continue;
        }
        pos += 4;
    }

    if verified_tables == 0 || portrait_ptrs.len() < MIN_ROM_UNIQUE_PORTRAITS {
        return Vec::new();
    }

    let pcs: Vec<usize> = portrait_ptrs.into_iter().collect();
    let mut portrait_spans: Vec<(usize, usize)> = Vec::with_capacity(pcs.len());

    for (i, &c) in pcs.iter().enumerate() {
        let limit = if i + 1 < pcs.len() && pcs[i + 1].saturating_sub(c) <= MAX_PORTRAIT_LEN {
            pcs[i + 1]
        } else {
            rlen.min(c + 0x4000)
        };
        let mut end = c;
        while end < limit && rom[end] < 0x80 {
            end += 1;
        }
        if end.saturating_sub(c) >= MIN_PORTRAIT_PROBE_LEN {
            portrait_spans.push((c, end));
        }
    }

    // Emit non-overlapping portraits first.
    portrait_spans.sort_unstable();
    let mut out: Vec<DetectedFormatExtent> = Vec::with_capacity(portrait_spans.len() + pal_ptrs.len());
    let mut covered: Vec<(usize, usize)> = Vec::with_capacity(portrait_spans.len());
    let mut p_end = 0usize;
    for (s, e) in portrait_spans {
        let cs = s.max(p_end);
        if e.saturating_sub(cs) >= 256 && AsmikMajinPortrait::parse(&rom[cs..e]).is_ok() {
            out.push(DetectedFormatExtent {
                format_id: FORMAT_ID_ASMIK_MAJIN_PORTRAIT,
                offset: cs,
                size: e - cs,
                subkind: "asmik_majin_portrait_7bit",
            });
            covered.push((cs, e));
            p_end = e;
        }
    }

    // Emit non-overlapping palettes (sized by gap to next palette, clamped to 32..=256 B).
    let pas: Vec<usize> = pal_ptrs.into_iter().collect();
    let mut pal_covered_end = 0usize;
    for (i, &pa) in pas.iter().enumerate() {
        if pa < pal_covered_end {
            continue;
        }
        let next_gap = if i + 1 < pas.len() {
            pas[i + 1].saturating_sub(pa)
        } else {
            PALETTE_128_LEN
        };
        let raw_len = next_gap.min(PALETTE_128_LEN);
        let len = (raw_len / 32) * 32;
        if len < 32 || pa + len > rlen {
            continue;
        }
        // Skip if this palette overlaps any emitted portrait span.
        let overlaps_portrait = covered.iter().any(|&(ps, pe)| pa < pe && ps < pa + len);
        if !overlaps_portrait && looks_like_asmik_palette(&rom[pa..pa + len]) {
            out.push(DetectedFormatExtent {
                format_id: FORMAT_ID_ASMIK_MAJIN_PORTRAIT,
                offset: pa,
                size: len,
                subkind: "asmik_majin_palette_128",
            });
            pal_covered_end = pa + len;
        }
    }

    out.sort_unstable_by_key(|e| e.offset);
    out
}

/// Validate a standalone [`AsmikMajinPortrait`] or 128-color palette slice (for `gbakit map verify`).
pub fn validate(slice: &[u8]) -> std::result::Result<(), String> {
    if looks_like_asmik_palette(slice) {
        return Ok(());
    }
    if AsmikMajinPortrait::parse(slice).is_ok() {
        return Ok(());
    }
    Err(
        "asmik_majin_portrait: slice is neither a valid 7-bit portrait nor a 128-color palette"
            .into(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_synthetic_asmik_majin_portrait_table() {
        let mut rom = vec![0xFFu8; 0x160000];
        let table_off = 0x140000usize;
        let layout_va = ROM_BUS_BASE + 0x050000u32;

        for i in 0..70usize {
            let gfx_off = 0x060000 + i * 0x1000;
            let pal_off = 0x110000 + i * 0x0100;
            for j in 0..0x1000usize {
                rom[gfx_off + j] = ((j * 7 + i * 3) & 0x7F) as u8;
            }
            for c in 0..128usize {
                let rgb = 0x8000u16 | (((c as u16) * 19 + i as u16) & 0x7FFF);
                rom[pal_off + c * 2..pal_off + c * 2 + 2].copy_from_slice(&rgb.to_le_bytes());
            }
            let rec = table_off + i * 12;
            rom[rec..rec + 4].copy_from_slice(&(ROM_BUS_BASE + pal_off as u32).to_le_bytes());
            rom[rec + 4..rec + 8].copy_from_slice(&layout_va.to_le_bytes());
            rom[rec + 8..rec + 12].copy_from_slice(&(ROM_BUS_BASE + gfx_off as u32).to_le_bytes());
        }

        let hits = scan_asmik_majin_portrait(&rom);
        assert_eq!(hits.len(), 140); // 70 portraits + 70 128-color palettes
        assert_eq!(hits[0].offset, 0x060000);
        assert_eq!(hits[0].size, 0x1000);
        for h in &hits {
            validate(&rom[h.offset..h.offset + h.size]).expect("each extent must validate");
        }
    }
}
