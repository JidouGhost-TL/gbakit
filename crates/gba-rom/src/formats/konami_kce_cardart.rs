//! Code-anchored Konami KCE 6bpp/8bpp card-art mega-bank parser, symmetric 6bpp codec, and ROM
//! scanner (`studio.konami-kce-cardart`).
//!
//! Structure:
//! - Palette bank: `card_count × 0x80` bytes (`64 × u16 LE` BGR555 palette per card).
//! - 6bpp art bank: `card_count × 0x12C0` bytes (`80 × 80` pixels packed 4 pixels per 3 bytes).
//! - Optional 8bpp mini-art bank: `card_count × 0xA80` bytes immediately following the 6bpp bank
//!   when bounded by the adjacent index table pointer.
//! - Banks are contiguous in ROM in either `(palette, 6bpp[, 8bpp])` or `(6bpp, palette)` order
//!   and anchored by ROM pointers adjacent to the Thumb 6bpp unpacker mask literal `0x00003F3F`
//!   (and optionally loop-bound literal `0x0000031F`).

use std::collections::HashSet;

use formatkit_core::{u16_at, u32_at, Error, Result};

use super::{DetectedFormatExtent, FORMAT_ID_KONAMI_KCE_CARDART};

/// Bytes per card palette (`64` × 16-bit BGR555 colors).
pub const PALETTE_STRIDE: usize = 0x80;
/// Bytes per card 6bpp artwork (`80 × 80 × 6 / 8 = 4,800` bytes).
pub const ART_6BPP_STRIDE: usize = 0x12C0;
/// Bytes per card compact 6bpp artwork (`72 × 80 × 6 / 8 = 4,320` bytes).
pub const ART_6BPP_COMPACT_STRIDE: usize = 0x10E0;
/// Bytes per card optional 8bpp mini artwork (`2,688` bytes).
pub const MINI_8BPP_STRIDE: usize = 0xA80;

/// Combined per-card stride without optional 8bpp mini-art (`0x1340` = 4,928 bytes).
pub const BANK_STRIDE_NO_MINI: usize = PALETTE_STRIDE + ART_6BPP_STRIDE;
/// Combined per-card stride for compact 72×80 6bpp art (`0x1160` = 4,448 bytes).
pub const BANK_STRIDE_COMPACT: usize = PALETTE_STRIDE + ART_6BPP_COMPACT_STRIDE;
/// Combined per-card stride with optional 8bpp mini-art (`0x1DC0` = 7,616 bytes).
pub const BANK_STRIDE_WITH_MINI: usize = PALETTE_STRIDE + ART_6BPP_STRIDE + MINI_8BPP_STRIDE;

const MIN_CARDS: usize = 100;
const MAX_CARDS: usize = 10_000;
const MAX_EXTRA_PALETTES: usize = 16;
const UNPACK_MASK_LITERAL: u32 = 0x0000_3F3F;
const CODE_SCAN_LIMIT: usize = 0x20_0000;
const POOL_WINDOW_BYTES: usize = 80;
const ROM_BASE: u32 = 0x0800_0000;

/// Detected section ordering for a contiguous card-art mega-bank.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardArtLayout {
    /// Palette bank followed by 6bpp art bank (`card_count × 0x1340`).
    PaletteThenArt6,
    /// Palette bank followed by 6bpp art bank and 8bpp mini-art bank (`card_count × 0x1DC0`).
    PaletteArt6Mini8,
    /// 6bpp art bank followed by palette bank (`card_count × 0x1340`).
    Art6ThenPalette,
}

/// Parsed contiguous Konami KCE card-art mega-bank.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardArtBank {
    /// Number of cards in the bank.
    pub card_count: usize,
    /// Contiguous bank layout variant.
    pub layout: CardArtLayout,
    /// Raw bank payload preserved for exact byte-identical repacking.
    pub data: Vec<u8>,
    /// Exact consumed byte length (`data.len()`).
    pub consumed_end: usize,
}

impl CardArtBank {
    /// Exact consumed byte length of this card-art bank.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Serialize this bank back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.data.clone())
    }
}

/// Unpack a 6bpp packed-pixel stream (`3` bytes -> `4` pixels in `0..=63`) to 8bpp indices.
pub fn decode_6bpp_to_8bpp(src: &[u8]) -> Result<Vec<u8>> {
    if !src.len().is_multiple_of(3) {
        return Err(Error::InvalidField { what: "invalid header", value: 0 });
    }
    let mut out = Vec::with_capacity((src.len() / 3) * 4);
    let (chunks, _) = src.as_chunks::<3>();
    for chunk in chunks {
        let bits = (chunk[0] as u32) | ((chunk[1] as u32) << 8) | ((chunk[2] as u32) << 16);
        out.push((bits & 0x3F) as u8);
        out.push(((bits >> 6) & 0x3F) as u8);
        out.push(((bits >> 12) & 0x3F) as u8);
        out.push(((bits >> 18) & 0x3F) as u8);
    }
    Ok(out)
}

/// Pack an 8bpp pixel index stream (values `0..=63`, length multiple of `4`) to 6bpp bytes.
pub fn encode_8bpp_to_6bpp(src: &[u8]) -> Result<Vec<u8>> {
    if !src.len().is_multiple_of(4) {
        return Err(Error::InvalidField { what: "invalid header", value: 0 });
    }
    let mut out = Vec::with_capacity((src.len() / 4) * 3);
    let (chunks, _) = src.as_chunks::<4>();
    for (idx, chunk) in chunks.iter().enumerate() {
        for &px in chunk {
            if px > 0x3F {
                return Err(Error::InvalidField { what: "invalid header", value: (idx * 4) as u64 });
            }
        }
        let bits = (chunk[0] as u32)
            | ((chunk[1] as u32) << 6)
            | ((chunk[2] as u32) << 12)
            | ((chunk[3] as u32) << 18);
        out.push((bits & 0xFF) as u8);
        out.push(((bits >> 8) & 0xFF) as u8);
        out.push(((bits >> 16) & 0xFF) as u8);
    }
    Ok(out)
}

fn is_plausible_palette_bank(pal: &[u8]) -> bool {
    if pal.len() < MIN_CARDS * PALETTE_STRIDE || !pal.len().is_multiple_of(PALETTE_STRIDE) {
        return false;
    }
    // Sample up to 64 palettes across the bank to verify non-trivial color variety.
    let sample_bytes = pal.len().min(64 * PALETTE_STRIDE);
    let mut unique = HashSet::with_capacity(256);
    let mut nonzero = 0usize;
    let total_words = sample_bytes / 2;
    for pos in (0..sample_bytes).step_by(2) {
        if let Ok(w) = u16_at(pal, pos) {
            if w != 0 {
                nonzero += 1;
            }
            unique.insert(w & 0x7FFF);
        }
    }
    nonzero * 2 >= total_words && unique.len() >= 64
}

fn is_non_uniform_art(art: &[u8]) -> bool {
    if art.len() < ART_6BPP_COMPACT_STRIDE {
        return false;
    }
    let sample = &art[..art.len().min(32_768)];
    let first = sample[0];
    sample.iter().any(|&b| b != first)
}

/// Parse a verified Konami KCE card-art mega-bank slice.
pub fn parse(slice: &[u8]) -> Result<CardArtBank> {
    let min_len = MIN_CARDS * BANK_STRIDE_COMPACT;
    if slice.len() < min_len {
        return Err(Error::Truncated {
            offset: 0,
            needed: min_len,
            available: slice.len(),
        });
    }
    if !slice.len().is_multiple_of(0x20) {
        return Err(Error::InvalidField {
            what: "card-art bank alignment",
            value: slice.len() as u64,
        });
    }

    let (card_count, layout) = if slice.len().is_multiple_of(BANK_STRIDE_WITH_MINI) {
        let count = slice.len() / BANK_STRIDE_WITH_MINI;
        if !(MIN_CARDS..=MAX_CARDS).contains(&count) {
            return Err(Error::InvalidField {
                what: "invalid card count",
                value: count as u64,
            });
        }
        (count, CardArtLayout::PaletteArt6Mini8)
    } else if slice.len().is_multiple_of(BANK_STRIDE_NO_MINI) {
        let count = slice.len() / BANK_STRIDE_NO_MINI;
        if !(MIN_CARDS..=MAX_CARDS).contains(&count) {
            return Err(Error::InvalidField {
                what: "invalid card count",
                value: count as u64,
            });
        }
        let pal_first_len = count * PALETTE_STRIDE;
        let layout = if is_plausible_palette_bank(&slice[..pal_first_len]) {
            CardArtLayout::PaletteThenArt6
        } else {
            CardArtLayout::Art6ThenPalette
        };
        (count, layout)
    } else if slice.len().is_multiple_of(BANK_STRIDE_COMPACT) {
        let count = slice.len() / BANK_STRIDE_COMPACT;
        if !(MIN_CARDS..=MAX_CARDS).contains(&count) {
            return Err(Error::InvalidField {
                what: "invalid card count",
                value: count as u64,
            });
        }
        let pal_first_len = count * PALETTE_STRIDE;
        let layout = if is_plausible_palette_bank(&slice[..pal_first_len]) {
            CardArtLayout::PaletteThenArt6
        } else {
            CardArtLayout::Art6ThenPalette
        };
        (count, layout)
    } else {
        // Palette + 6bpp + 8bpp bank with up to MAX_EXTRA_PALETTES extra palette slots.
        let mut matched = None;
        for extra in 1..=MAX_EXTRA_PALETTES {
            if let Some(rem) = slice.len().checked_sub(extra * PALETTE_STRIDE) {
                if rem.is_multiple_of(BANK_STRIDE_WITH_MINI) {
                    let count = rem / BANK_STRIDE_WITH_MINI;
                    if (MIN_CARDS..=MAX_CARDS).contains(&count) {
                        matched = Some((count, CardArtLayout::PaletteArt6Mini8));
                        break;
                    }
                }
            }
        }
        matched.ok_or(Error::InvalidField {
            what: "card-art bank length",
            value: slice.len() as u64,
        })?
    };

    if !is_non_uniform_art(slice) {
        return Err(Error::InvalidField {
            what: "card-art bank payload is uniform",
            value: 0,
        });
    }

    Ok(CardArtBank {
        card_count,
        layout,
        consumed_end: slice.len(),
        data: slice.to_vec(),
    })
}

/// Scan a GBA ROM image for code-anchored Konami KCE 6bpp/8bpp card-art mega-banks.
pub fn scan_konami_kce_cardart(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    if rom.len() < MIN_CARDS * BANK_STRIDE_NO_MINI {
        return Vec::new();
    }
    let scan_end = rom.len().min(CODE_SCAN_LIMIT);
    let rom_end_bus = ROM_BASE.saturating_add(rom.len() as u32);
    let mut best: Vec<DetectedFormatExtent> = Vec::new();

    for off in (0..scan_end.saturating_sub(3)).step_by(4) {
        let Ok(word) = u32_at(rom, off) else {
            continue;
        };
        if word != UNPACK_MASK_LITERAL {
            continue;
        }

        // Collect unique 4-byte-aligned ROM pointers in the surrounding literal pool.
        let win_lo = off.saturating_sub(POOL_WINDOW_BYTES) & !3;
        let win_hi = (off + POOL_WINDOW_BYTES + 4).min(rom.len()) & !3;
        let mut ptrs: Vec<usize> = Vec::new();
        for p in (win_lo..win_hi).step_by(4) {
            if let Ok(w) = u32_at(rom, p) {
                if w >= ROM_BASE && w < rom_end_bus {
                    let rom_off = (w - ROM_BASE) as usize;
                    if rom_off >= 0x1000 && (rom_off & 3) == 0 {
                        ptrs.push(rom_off);
                    }
                }
            }
        }
        ptrs.sort_unstable();
        ptrs.dedup();
        if ptrs.len() < 2 {
            continue;
        }

        for i in 0..ptrs.len() {
            for j in (i + 1)..ptrs.len() {
                let a = ptrs[i];
                let b = ptrs[j];
                let diff = b - a;

                // Layout A: palette bank [a..b], 6bpp art bank [b..b + count * art_stride],
                // optional 8bpp mini-art bank [..c] when another pool pointer c satisfies
                // c - b == art_count * (0x12C0 + 0xA80) with pal_count - art_count <= 16.
                if diff.is_multiple_of(PALETTE_STRIDE) {
                    let pal_count = diff / PALETTE_STRIDE;
                    if (MIN_CARDS..=MAX_CARDS).contains(&pal_count) {
                        if let Some(art6_len) = pal_count.checked_mul(ART_6BPP_STRIDE) {
                            if let Some(art6_end) = b.checked_add(art6_len) {
                                if art6_end <= rom.len()
                                    && is_plausible_palette_bank(&rom[a..b])
                                    && is_non_uniform_art(&rom[b..art6_end])
                                {
                                    let combined_art_stride = ART_6BPP_STRIDE + MINI_8BPP_STRIDE;
                                    let mini_end = ptrs.iter().copied().find(|&c| {
                                        c > b
                                            && c <= rom.len()
                                            && (c - b).is_multiple_of(combined_art_stride)
                                            && {
                                                let art_count = (c - b) / combined_art_stride;
                                                art_count <= pal_count
                                                    && pal_count - art_count <= MAX_EXTRA_PALETTES
                                            }
                                    });
                                    let (end, subkind) = match mini_end {
                                        Some(me) => (me, "konami_kce_cardart_6bpp_8bpp"),
                                        None => (art6_end, "konami_kce_cardart_6bpp"),
                                    };
                                    let size = end - a;
                                    record_best(&mut best, a, size, subkind);
                                }
                            }
                        }
                    }
                }

                // Layout B: 6bpp art bank [a..b] (80x80 or 72x80), palette bank [b..b + count * 0x80].
                for art_stride in [ART_6BPP_STRIDE, ART_6BPP_COMPACT_STRIDE] {
                    if diff.is_multiple_of(art_stride) {
                        let count = diff / art_stride;
                        if (MIN_CARDS..=MAX_CARDS).contains(&count) {
                            if let Some(pal_len) = count.checked_mul(PALETTE_STRIDE) {
                                if let Some(pal_end) = b.checked_add(pal_len) {
                                    if pal_end <= rom.len()
                                        && is_plausible_palette_bank(&rom[b..pal_end])
                                        && is_non_uniform_art(&rom[a..b])
                                    {
                                        let size = pal_end - a;
                                        record_best(&mut best, a, size, "konami_kce_cardart_6bpp");
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    best.sort_by_key(|e| e.offset);
    best
}

fn record_best(
    best: &mut Vec<DetectedFormatExtent>,
    offset: usize,
    size: usize,
    subkind: &'static str,
) {
    if let Some(existing) = best.iter_mut().find(|e| e.offset == offset) {
        if size > existing.size {
            existing.size = size;
            existing.subkind = subkind;
        }
        return;
    }
    best.push(DetectedFormatExtent {
        format_id: FORMAT_ID_KONAMI_KCE_CARDART,
        subkind,
        offset,
        size,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_6bpp_pixel_codec() {
        let pixels: Vec<u8> = (0u8..64).collect();
        let packed = encode_8bpp_to_6bpp(&pixels).expect("encode 6bpp");
        assert_eq!(packed.len(), 48);
        let unpacked = decode_6bpp_to_8bpp(&packed).expect("decode 6bpp");
        assert_eq!(unpacked, pixels);
    }

    #[test]
    fn scans_and_roundtrips_synthetic_cardart_rom() {
        let count = MIN_CARDS;
        let pal_off = 0x2000usize;
        let art_off = pal_off + count * PALETTE_STRIDE;
        let idx_off = art_off + count * (ART_6BPP_STRIDE + MINI_8BPP_STRIDE);
        let mut rom = vec![0u8; idx_off + 0x100];

        // Populate literal pool at 0x200
        rom[0x200..0x204].copy_from_slice(&(ROM_BASE + pal_off as u32).to_le_bytes());
        rom[0x204..0x208].copy_from_slice(&(ROM_BASE + art_off as u32).to_le_bytes());
        rom[0x208..0x20C].copy_from_slice(&(ROM_BASE + idx_off as u32).to_le_bytes());
        rom[0x20C..0x210].copy_from_slice(&0x0000_031Fu32.to_le_bytes());
        rom[0x210..0x214].copy_from_slice(&UNPACK_MASK_LITERAL.to_le_bytes());

        // Populate diverse BGR555 palette words
        for i in 0..(count * PALETTE_STRIDE / 2) {
            let color = ((i * 37 + 1) & 0x7FFF) as u16;
            rom[pal_off + i * 2..pal_off + i * 2 + 2].copy_from_slice(&color.to_le_bytes());
        }
        // Populate non-uniform art bytes
        for (i, b) in rom[art_off..idx_off].iter_mut().enumerate() {
            *b = (i as u8).wrapping_mul(13).wrapping_add(7);
        }

        let hits = scan_konami_kce_cardart(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, pal_off);
        assert_eq!(hits[0].size, idx_off - pal_off);
        assert_eq!(hits[0].subkind, "konami_kce_cardart_6bpp_8bpp");

        let slice = &rom[hits[0].offset..hits[0].offset + hits[0].size];
        let parsed = parse(slice).expect("parse cardart bank");
        assert_eq!(parsed.card_count, count);
        assert_eq!(parsed.layout, CardArtLayout::PaletteArt6Mini8);
        assert_eq!(parsed.to_bytes().expect("repack"), slice);
    }

    #[test]
    fn rejects_invalid_and_truncated_inputs() {
        assert!(parse(&[]).is_err());
        assert!(parse(&vec![0u8; 1024]).is_err());
        assert!(encode_8bpp_to_6bpp(&[0, 1, 2]).is_err());
        assert!(encode_8bpp_to_6bpp(&[0, 64, 0, 0]).is_err());
        assert!(decode_6bpp_to_8bpp(&[0, 1]).is_err());
    }
}
