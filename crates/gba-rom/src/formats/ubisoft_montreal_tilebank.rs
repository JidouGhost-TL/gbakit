//! Ubisoft Montreal dual-BPP GBA tile bank parser, symmetric writer, and 0%-FP ROM scanner
//! (`studio.ubisoft-montreal-tilebank`).
//!
//! ## Ghidra Verification
//! Verified from retail Ubisoft Montreal GBA decompilation (`BPYE-r1-36d0d7abff2b6cfa`,
//! Prince of Persia: The Sands of Time, `FUN_0808f1e6`):
//! - `count_4bpp = *(u16 *)(hdr + 0x00)` -> `count_4bpp * 0x20` bytes of 4bpp 8×8 GBA tiles
//! - `count_8bpp = *(u16 *)(hdr + 0x02)` -> `count_8bpp * 0x40` bytes of 8bpp 8×8 GBA tiles
//! - `extra_hdr  = *(u8  *)(hdr + 0x06)` -> tile payload begins at `hdr + 8 + extra_hdr`
//! - `tiles_4bpp_ptr = dst`, `tiles_8bpp_ptr = dst + count_4bpp * 0x20`
//!
//! ## Binary Layout (little-endian)
//! - `+0x00`: `tag: u32` (`0`)
//! - `+0x04`: `payload_size: u32` (`== (8 + extra_hdr) + count_4bpp * 32 + count_8bpp * 64`)
//! - `+0x08`: `count_4bpp: u16`
//! - `+0x0A`: `count_8bpp: u16`
//! - `+0x0C`: `flags_lo: u16` (`(flags_lo & 0xFF) == 0`)
//! - `+0x0E`: `extra_hdr_len: u8` (`0 | 4 | 8 | 12 | 16`, typically `4` or `8`)
//! - `+0x0F`: `flags_hi: u8`
//! - `+0x10..+(0x10 + extra_hdr_len)`: `extra_hdr` bytes (preserved verbatim)
//! - `tiles_4bpp`: `count_4bpp * 32` bytes of raw 4bpp 8×8 GBA tiles
//! - `tiles_8bpp`: `count_8bpp * 64` bytes of raw 8bpp 8×8 GBA tiles
//!
//! In retail Ubisoft Montreal ROMs (`BPYE`, `B2QP`, `BE3E`, `BCKE`, `BKQE`, `BEXE`, `AO4E`,
//! `BSLE`, `BOAE`, `AYZE`, `BX5E`, `BWZP`, `BATE`, `BXUE`, `A3BE`), each tile bank is
//! immediately followed by a `[count, word_offsets[count], pal_size, pal_count, RGB555...]`
//! level/palette header and/or preceded by two empty `[0, 4, 0]` chunk headers.

use formatkit_core::{u16_at, u32_at, Error, Result};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_UBISOFT_MONTREAL_TILEBANK};

/// Minimum valid tile bank payload size (`12` header bytes + one 32-byte 4bpp tile).
pub const MIN_PAYLOAD_SIZE: u32 = 44;
/// Maximum valid tile bank payload size (`2 MiB`).
pub const MAX_PAYLOAD_SIZE: u32 = 2 * 1024 * 1024;
/// Minimum number of valid banks required in a ROM by the scanner (`0%` FP guard).
pub const MIN_SCAN_BANKS: usize = 2;

/// Two consecutive empty Ubisoft Montreal `[tag=0, size=4, val=0]` chunks (24 bytes).
const EMPTY_PRE_CHUNKS: [u8; 24] = [
    0, 0, 0, 0, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 4, 0, 0, 0, 0, 0, 0, 0,
];

/// Parsed Ubisoft Montreal dual-BPP tile bank (`studio.ubisoft-montreal-tilebank`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UbisoftMontrealTileBank {
    /// Number of 4bpp 8×8 GBA tiles (`32` bytes each).
    pub count_4bpp: u16,
    /// Number of 8bpp 8×8 GBA tiles (`64` bytes each).
    pub count_8bpp: u16,
    /// Header word at `+0x0C` (low byte is `0`).
    pub flags_lo: u16,
    /// Header byte at `+0x0F`.
    pub flags_hi: u8,
    /// Extra header bytes (`0`, `4`, `8`, `12`, or `16` bytes) preserved verbatim.
    pub extra_hdr: Vec<u8>,
    /// Raw 4bpp 8×8 GBA tile bytes (`count_4bpp * 32`).
    pub tiles_4bpp: Vec<u8>,
    /// Raw 8bpp 8×8 GBA tile bytes (`count_8bpp * 64`).
    pub tiles_8bpp: Vec<u8>,
    /// Exact consumed byte length (`8 + payload_size`).
    pub consumed_end: usize,
}

impl UbisoftMontrealTileBank {
    /// Parse a Ubisoft Montreal dual-BPP tile bank starting at byte `0` of `data`.
    pub fn parse(data: &[u8]) -> Result<Self> {
        if data.len() < 16 {
            return Err(Error::Truncated {
                offset: 0,
                needed: 16,
                available: data.len(),
            });
        }
        let tag = u32_at(data, 0)?;
        if tag != 0 {
            return Err(Error::InvalidField {
                what: "ubi_montreal_tilebank_tag",
                value: u64::from(tag),
            });
        }
        let payload_size = u32_at(data, 4)?;
        if !(MIN_PAYLOAD_SIZE..=MAX_PAYLOAD_SIZE).contains(&payload_size) {
            return Err(Error::InvalidField {
                what: "ubi_montreal_tilebank_payload_size",
                value: u64::from(payload_size),
            });
        }
        let consumed_end = 8usize
            .checked_add(payload_size as usize)
            .ok_or(Error::InvalidField {
                what: "ubi_montreal_tilebank_overflow",
                value: u64::from(payload_size),
            })?;
        if consumed_end > data.len() {
            return Err(Error::Truncated {
                offset: 8,
                needed: payload_size as usize,
                available: data.len().saturating_sub(8),
            });
        }

        let count_4bpp = u16_at(data, 8)?;
        let count_8bpp = u16_at(data, 10)?;
        let flags_lo = u16_at(data, 12)?;
        let extra_len = data[14] as usize;
        let flags_hi = data[15];

        if !matches!(extra_len, 0 | 4 | 8 | 12 | 16) {
            return Err(Error::InvalidField {
                what: "ubi_montreal_tilebank_extra_hdr_len",
                value: extra_len as u64,
            });
        }
        if (flags_lo & 0x00FF) != 0 {
            return Err(Error::InvalidField {
                what: "ubi_montreal_tilebank_flags_lo",
                value: u64::from(flags_lo),
            });
        }
        if count_4bpp == 0 && count_8bpp == 0 {
            return Err(Error::InvalidField {
                what: "ubi_montreal_tilebank_empty_counts",
                value: 0,
            });
        }

        let bytes_4bpp = usize::from(count_4bpp) * 32;
        let bytes_8bpp = usize::from(count_8bpp) * 64;
        let expected_payload = 8usize + extra_len + bytes_4bpp + bytes_8bpp;
        if expected_payload != payload_size as usize {
            return Err(Error::InvalidField {
                what: "ubi_montreal_tilebank_size_mismatch",
                value: u64::from(payload_size),
            });
        }

        let extra_start = 16;
        let tiles_4_start = extra_start + extra_len;
        let tiles_8_start = tiles_4_start + bytes_4bpp;

        Ok(Self {
            count_4bpp,
            count_8bpp,
            flags_lo,
            flags_hi,
            extra_hdr: data[extra_start..tiles_4_start].to_vec(),
            tiles_4bpp: data[tiles_4_start..tiles_8_start].to_vec(),
            tiles_8bpp: data[tiles_8_start..consumed_end].to_vec(),
            consumed_end,
        })
    }

    /// Serialize this tile bank back to its exact original little-endian bytes.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let payload_size = 8 + self.extra_hdr.len() + self.tiles_4bpp.len() + self.tiles_8bpp.len();
        let mut out = Vec::with_capacity(8 + payload_size);
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&(payload_size as u32).to_le_bytes());
        out.extend_from_slice(&self.count_4bpp.to_le_bytes());
        out.extend_from_slice(&self.count_8bpp.to_le_bytes());
        out.extend_from_slice(&self.flags_lo.to_le_bytes());
        out.push(self.extra_hdr.len() as u8);
        out.push(self.flags_hi);
        out.extend_from_slice(&self.extra_hdr);
        out.extend_from_slice(&self.tiles_4bpp);
        out.extend_from_slice(&self.tiles_8bpp);
        out
    }

    /// Exact consumed byte length (`8 + payload_size`).
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }
}

/// Returns `true` if `rom[nxt..]` begins with a valid Ubisoft Montreal post-tilebank
/// `[count, word_offsets[count], pal_size == 4 + pal_count * 2, pal_count]` block.
fn has_post_palette_table(rom: &[u8], nxt: usize) -> bool {
    if nxt + 16 > rom.len() {
        return false;
    }
    let Ok(scnt) = u32_at(rom, nxt) else {
        return false;
    };
    if !(1..=64).contains(&scnt) {
        return false;
    }
    let Some(after_tbl) = nxt
        .checked_add(4)
        .and_then(|o| o.checked_add((scnt as usize) * 4))
    else {
        return false;
    };
    if after_tbl + 8 > rom.len() {
        return false;
    }
    let (Ok(psz), Ok(pcnt)) = (u32_at(rom, after_tbl), u32_at(rom, after_tbl + 4)) else {
        return false;
    };
    if !(16..=256).contains(&pcnt) || psz != 4 + pcnt * 2 {
        return false;
    }
    after_tbl
        .checked_add(4 + psz as usize)
        .is_some_and(|end| end <= rom.len())
}

/// Scan a GBA ROM for Ubisoft Montreal dual-BPP tile banks (`studio.ubisoft-montreal-tilebank`).
///
/// Requires exact `FUN_0808f1e6` header/size consistency plus Ubisoft Montreal surrounding
/// chunk/palette-table context and at least [`MIN_SCAN_BANKS`] valid banks per ROM (`0%` FP).
#[must_use]
pub fn scan_ubisoft_montreal_tilebanks(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    if rom.len() < 0x1040 {
        return Vec::new();
    }

    let mut out = Vec::new();
    let mut pos = 0x1000usize;
    let limit = rom.len();

    while pos + 52 <= limit {
        if let Ok(tag) = u32_at(rom, pos) {
            if tag == 0 {
                if let Ok(bank) = UbisoftMontrealTileBank::parse(&rom[pos..]) {
                    let nxt = align_up_4(pos + bank.consumed_end);
                    let has_post = has_post_palette_table(rom, nxt);
                    let has_pre = pos >= EMPTY_PRE_CHUNKS.len()
                        && rom[pos - EMPTY_PRE_CHUNKS.len()..pos] == EMPTY_PRE_CHUNKS;
                    if has_post || has_pre {
                        out.push(DetectedFormatExtent {
                            format_id: FORMAT_ID_UBISOFT_MONTREAL_TILEBANK,
                            subkind: "ubisoft_montreal_tilebank",
                            offset: pos,
                            size: bank.consumed_end,
                        });
                        pos = nxt;
                        continue;
                    }
                }
            }
        }
        pos += 4;
    }

    if out.len() < MIN_SCAN_BANKS {
        return Vec::new();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_bank(c4: u16, c8: u16, extra: &[u8]) -> Vec<u8> {
        let bank = UbisoftMontrealTileBank {
            count_4bpp: c4,
            count_8bpp: c8,
            flags_lo: 0x0100,
            flags_hi: 0x00,
            extra_hdr: extra.to_vec(),
            tiles_4bpp: vec![0x55; usize::from(c4) * 32],
            tiles_8bpp: vec![0xAA; usize::from(c8) * 64],
            consumed_end: 16 + extra.len() + usize::from(c4) * 32 + usize::from(c8) * 64,
        };
        bank.to_bytes()
    }

    #[test]
    fn parse_and_roundtrip_dual_bpp_tilebank() {
        let raw = make_bank(3, 2, &[0x00, 0x01, 0x00, 0x00]);
        let parsed = UbisoftMontrealTileBank::parse(&raw).expect("parse");
        assert_eq!(parsed.count_4bpp, 3);
        assert_eq!(parsed.count_8bpp, 2);
        assert_eq!(parsed.extra_hdr, vec![0x00, 0x01, 0x00, 0x00]);
        assert_eq!(parsed.tiles_4bpp.len(), 96);
        assert_eq!(parsed.tiles_8bpp.len(), 128);
        assert_eq!(parsed.consumed_end(), raw.len());
        assert_eq!(parsed.to_bytes(), raw);
    }

    #[test]
    fn reject_size_mismatch_and_bad_extra_len() {
        let mut raw = make_bank(2, 1, &[0, 0, 0, 0]);
        raw[14] = 5; // invalid extra_hdr_len
        assert!(UbisoftMontrealTileBank::parse(&raw).is_err());

        let mut raw2 = make_bank(2, 1, &[0, 0, 0, 0]);
        raw2[4] = raw2[4].wrapping_add(32);
        assert!(UbisoftMontrealTileBank::parse(&raw2).is_err());
    }

    #[test]
    fn scanner_finds_multiple_banks_with_post_palette_context() {
        let mut rom = vec![0xFFu8; 0x1000];
        for _ in 0..2 {
            let b = make_bank(4, 2, &[0, 0, 0, 0]);
            rom.extend_from_slice(&b);
            // Post-tilebank [cnt=1, off=0x100, pal_sz=516, pal_cnt=256, 512B palette]
            rom.extend_from_slice(&1u32.to_le_bytes());
            rom.extend_from_slice(&0x100u32.to_le_bytes());
            rom.extend_from_slice(&516u32.to_le_bytes());
            rom.extend_from_slice(&256u32.to_le_bytes());
            rom.extend_from_slice(&vec![0x1F; 512]);
        }
        let hits = scan_ubisoft_montreal_tilebanks(&rom);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].format_id, FORMAT_ID_UBISOFT_MONTREAL_TILEBANK);
        assert_eq!(hits[0].offset, 0x1000);
    }

    #[test]
    fn scanner_rejects_single_isolated_bank_and_noise() {
        let mut rom = vec![0xFFu8; 0x2000];
        let b = make_bank(2, 1, &[0, 0, 0, 0]);
        rom[0x1000..0x1000 + b.len()].copy_from_slice(&b);
        assert!(scan_ubisoft_montreal_tilebanks(&rom).is_empty());
    }
}
