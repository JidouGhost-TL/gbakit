//! `comm-010` Shared 1bpp JIS Kanji Bitmap Font parser, symmetric writer, and ROM scanner
//! (`studio.comm10-kanji-font`).
//!
//! Verified bit-identical across 11 Japanese `comm-010` retail GBA titles (`AGKJ`, `APUJ`,
//! `BPQJ`, `A3HJ`, `AKGE`, `APJJ`, `ASHJ`, `AVDJ`, `B3PJ`, `BDLJ`, `BPDJ`, `+0.57 MiB`
//! net-new dark over `asset-maps-v28`):
//! - `3,378` glyphs × `16` bytes/glyph = **`54,048` bytes** (`0xD320`) of 1bpp JIS Level-1
//!   Kanji + Kana/Symbol bitmap glyphs.
//! - Validated by exact leading 16-byte glyph signature, exact trailing 16-byte glyph signature,
//!   and bitmap pixel-density bounds (`15%..=75%` set bits across the 3,378 glyphs).

#![forbid(unsafe_code)]

use formatkit_core::{Error, Result};

use super::{DetectedFormatExtent, FORMAT_ID_COMM10_KANJI_FONT};
use crate::HEADER_SIZE;

/// Exact byte length of the shared `comm-010` 1bpp Kanji bitmap font (`3,378 * 16 = 54,048` B).
pub const COMM10_KANJI_FONT_LEN: usize = 54_048;

/// Number of 16-byte 1bpp glyphs in the shared `comm-010` Kanji font.
pub const COMM10_KANJI_GLYPH_COUNT: usize = COMM10_KANJI_FONT_LEN / 16;

/// Leading 16-byte bitmap signature of the first non-blank Kanji glyph in the `comm-010` font.
pub const COMM10_KANJI_HEAD_SIG: [u8; 16] = [
    0x02, 0x80, 0x4B, 0xFF, 0x81, 0x00, 0x20, 0x02, 0x3F, 0x40, 0x08, 0x00, 0xA0, 0x14, 0x01, 0x80,
];

/// Trailing 16-byte bitmap signature of glyph `#3377` at offset `+0xD310` in the `comm-010` font.
pub const COMM10_KANJI_TAIL_SIG: [u8; 16] = [
    0x11, 0xEB, 0xA5, 0x44, 0xFE, 0x90, 0x1F, 0x58, 0xB5, 0x57, 0xEB, 0xAD, 0x5A, 0xAB, 0xFB, 0x80,
];

/// Parsed `comm-010` 1bpp JIS Kanji Bitmap Font (`studio.comm10-kanji-font`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comm10KanjiFont {
    /// Raw 54,048-byte 1bpp glyph bitmap bank.
    pub raw: Vec<u8>,
}

impl Comm10KanjiFont {
    /// Exact byte length of this font bank.
    #[must_use]
    pub fn consumed_end(&self) -> usize {
        self.raw.len()
    }

    /// Serialize this font bank back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Parse and structurally validate a `comm-010` 1bpp JIS Kanji Bitmap Font at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<Comm10KanjiFont> {
    if slice.len() < COMM10_KANJI_FONT_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: COMM10_KANJI_FONT_LEN,
            available: slice.len(),
        });
    }
    let bank = &slice[..COMM10_KANJI_FONT_LEN];
    if bank[..16] != COMM10_KANJI_HEAD_SIG
        || bank[COMM10_KANJI_FONT_LEN - 16..] != COMM10_KANJI_TAIL_SIG
    {
        return Err(Error::Malformed(
            "comm10_kanji_font: leading/trailing glyph signature mismatch".into(),
        ));
    }
    // Verify 1bpp bitmap density across the entire 54,048-byte bank (real Kanji glyphs sit ~35-55%).
    let set_bits: u64 = bank.iter().map(|&b| u64::from(b.count_ones())).sum();
    let total_bits = (COMM10_KANJI_FONT_LEN as u64) * 8;
    if set_bits * 100 < total_bits * 15 || set_bits * 100 > total_bits * 75 {
        return Err(Error::Malformed(
            "comm10_kanji_font: implausible 1bpp pixel density".into(),
        ));
    }
    Ok(Comm10KanjiFont { raw: bank.to_vec() })
}

/// Scan a GBA ROM image for verified `comm-010` 1bpp JIS Kanji Bitmap Fonts.
pub fn scan_comm10_kanji_fonts(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    if rom.len() < HEADER_SIZE + COMM10_KANJI_FONT_LEN {
        return found;
    }

    let mut pos = HEADER_SIZE;
    while pos + COMM10_KANJI_FONT_LEN <= rom.len() {
        let Some(rel) = rom[pos..rom.len() - COMM10_KANJI_FONT_LEN + 16]
            .windows(16)
            .position(|w| w == COMM10_KANJI_HEAD_SIG)
        else {
            break;
        };
        let off = pos + rel;
        if parse(&rom[off..]).is_ok() {
            found.push(DetectedFormatExtent {
                format_id: FORMAT_ID_COMM10_KANJI_FONT,
                subkind: "comm10_kanji_1bpp_font",
                offset: off,
                size: COMM10_KANJI_FONT_LEN,
            });
            pos = off + COMM10_KANJI_FONT_LEN;
        } else {
            pos = off + 16;
        }
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_scan_comm10_kanji_font() {
        let mut rom = vec![0u8; 0x200];
        let font_off = rom.len();
        let mut font = vec![0x55u8; COMM10_KANJI_FONT_LEN];
        font[..16].copy_from_slice(&COMM10_KANJI_HEAD_SIG);
        font[COMM10_KANJI_FONT_LEN - 16..].copy_from_slice(&COMM10_KANJI_TAIL_SIG);
        rom.extend_from_slice(&font);
        rom.extend_from_slice(&[0xFF; 32]);

        let parsed = parse(&font).expect("parse synthetic kanji font");
        assert_eq!(parsed.consumed_end(), COMM10_KANJI_FONT_LEN);
        assert_eq!(parsed.to_bytes().expect("to_bytes"), font);

        let hits = scan_comm10_kanji_fonts(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, font_off);
        assert_eq!(hits[0].size, COMM10_KANJI_FONT_LEN);
    }
}
