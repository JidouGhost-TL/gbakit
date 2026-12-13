//! Konami Pawapoke custom tag-byte RLE codec and descriptor-driven ROM scanner
//! (`compress.konami-pawapoke-rle`).
//!
//! ## Ghidra Verification
//! Verified from retail Konami Pawapoke decompilations (`BP7J::FUN_080014ee`,
//! `BP7J::FUN_080014dc`), present with an identical 24-byte Thumb decompressor core
//! across all 7 retail Pawapoke titles (`AP3J`, `AP4J`, `A5PJ`, `B8PJ`, `BBQJ`,
//! `BP6J`, `BP7J`):
//!
//! ### Descriptor Record (12 bytes, little-endian)
//! - `+0x00`: `src_ptr: u32` — GBA Wait State 0 ROM pointer (`0x08xxxxxx`)
//! - `+0x04`: `dst_addr: u32` — target GBA VRAM (`0x06000000..0x06018000`),
//!   Palette RAM (`0x05000000..0x05000400`), or EWRAM (`0x02000000..0x02040000`)
//! - `+0x08`: `uncompressed_size: u32` — exact decoded byte length
//!
//! ### Tag-Byte RLE Stream
//! - `0x01..=0x7F`: literal run of `tag` bytes
//! - `0x80`: repeat `0x00` 64 times (`0x40` bytes)
//! - `0x81`: repeat `0xFF` 64 times (`0x40` bytes)
//! - `0x82..=0xBF`: read next byte `val`, emit `(tag & 0x3F) + 1` copies (`3..=64`)
//! - `0xC0..=0xFF`: emit 3 copies of `tag & 0x3F`
//! - Optional trailing `0x00` end-of-stream marker checked after `out_len == uncompressed_size`.

use std::collections::BTreeMap;

use formatkit_core::{u32_at, Error, Result};

use super::{DetectedFormatExtent, FORMAT_ID_KONAMI_PAWAPOKE_RLE};

/// 24-byte Thumb core of the Konami Pawapoke RLE decompressor (`BP7J@0x1508..0x1520`),
/// verified present in all 7 retail Pawapoke titles (`0%` FP).
pub const PAWAPOKE_RLE_THUMB_SIG: [u8; 24] = [
    0x80, 0x46, 0x8A, 0x42, 0x5B, 0xD2, 0x46, 0x46, 0x3F, 0x20, 0x84, 0x46, 0x29, 0x78, 0x01, 0x35,
    0x08, 0x06, 0x00, 0x28, 0x12, 0xDB, 0x00, 0x22,
];

/// GBA ROM bus base address.
const ROM_BASE: u32 = 0x0800_0000;
/// Maximum ROM prefix searched for [`PAWAPOKE_RLE_THUMB_SIG`] (`256 KiB`).
const ENGINE_SIG_SCAN_LIMIT: usize = 256 * 1024;
/// Minimum uncompressed size accepted by the descriptor scanner.
pub const MIN_UNCOMP_SIZE: usize = 32;
/// Maximum uncompressed size accepted by the decoder and scanner (`256 KiB`).
pub const MAX_UNCOMP_SIZE: usize = 256 * 1024;
/// Maximum uncompressed size accepted by the descriptor scanner (`128 KiB`).
const MAX_SCAN_UNCOMP_SIZE: usize = 128 * 1024;

/// Returns `true` if `rom` contains the verified 24-byte Konami Pawapoke RLE Thumb signature.
#[must_use]
pub fn has_pawapoke_rle_engine_sig(rom: &[u8]) -> bool {
    let limit = rom.len().min(ENGINE_SIG_SCAN_LIMIT);
    if limit < PAWAPOKE_RLE_THUMB_SIG.len() {
        return false;
    }
    rom[..limit]
        .windows(PAWAPOKE_RLE_THUMB_SIG.len())
        .any(|w| w == PAWAPOKE_RLE_THUMB_SIG)
}

/// Decoded result for a single Konami Pawapoke RLE stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PawapokeRleDecoded {
    /// Decompressed output bytes (`len == expected_uncomp`).
    pub output: Vec<u8>,
    /// Exact consumed byte length from input (including optional trailing `0x00` marker).
    pub consumed: usize,
    /// Number of RLE command tokens (`>= 0x80`) executed.
    pub rle_ops: usize,
}

/// Decompress a Konami Pawapoke RLE stream starting at byte `0` of `data` to exact
/// `expected_uncomp` output bytes.
pub fn decode_pawapoke_rle(data: &[u8], expected_uncomp: usize) -> Result<PawapokeRleDecoded> {
    if expected_uncomp == 0 || expected_uncomp > MAX_UNCOMP_SIZE {
        return Err(Error::InvalidField {
            what: "pawapoke_rle_uncomp_size",
            value: expected_uncomp as u64,
        });
    }

    let mut pos = 0usize;
    let mut out = Vec::with_capacity(expected_uncomp.min(65_536));
    let mut rle_ops = 0usize;

    while out.len() < expected_uncomp {
        if pos >= data.len() {
            return Err(Error::Truncated {
                offset: pos,
                needed: 1,
                available: 0,
            });
        }
        let tag = data[pos];
        pos += 1;

        if (tag & 0x80) != 0 {
            rle_ops += 1;
            if (tag & 0x40) == 0 {
                if tag == 0x80 {
                    out.resize(out.len() + 0x40, 0x00);
                } else if tag == 0x81 {
                    out.resize(out.len() + 0x40, 0xFF);
                } else {
                    if pos >= data.len() {
                        return Err(Error::Truncated {
                            offset: pos,
                            needed: 1,
                            available: 0,
                        });
                    }
                    let val = data[pos];
                    pos += 1;
                    let count = usize::from(tag & 0x3F) + 1;
                    out.resize(out.len() + count, val);
                }
            } else {
                let val = tag & 0x3F;
                out.extend_from_slice(&[val, val, val]);
            }
        } else {
            if tag == 0 {
                return Err(Error::InvalidField {
                    what: "pawapoke_rle_premature_zero",
                    value: 0,
                });
            }
            let count = usize::from(tag);
            if pos + count > data.len() {
                return Err(Error::Truncated {
                    offset: pos,
                    needed: count,
                    available: data.len() - pos,
                });
            }
            out.extend_from_slice(&data[pos..pos + count]);
            pos += count;
        }
    }

    if out.len() != expected_uncomp {
        return Err(Error::InvalidField {
            what: "pawapoke_rle_output_overshoot",
            value: out.len() as u64,
        });
    }

    // Optional trailing 0x00 sentinel checked by BP7J::FUN_080014ee.
    if data.get(pos) == Some(&0) {
        pos += 1;
    }

    Ok(PawapokeRleDecoded {
        output: out,
        consumed: pos,
        rle_ops,
    })
}

/// Compress raw bytes into a Konami Pawapoke RLE stream (with trailing `0x00` marker).
#[must_use]
pub fn encode_pawapoke_rle(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len() + 8);
    let mut i = 0usize;
    let n = raw.len();

    while i < n {
        // Count run of identical bytes starting at `i`.
        let b = raw[i];
        let mut run = 1usize;
        while i + run < n && raw[i + run] == b && run < 64 {
            run += 1;
        }

        if run == 64 && b == 0x00 {
            out.push(0x80);
            i += 64;
        } else if run == 64 && b == 0xFF {
            out.push(0x81);
            i += 64;
        } else if run == 3 && b < 0x40 {
            out.push(0xC0 | b);
            i += 3;
        } else if run >= 3 {
            out.push(0x80 | ((run - 1) as u8));
            out.push(b);
            i += run;
        } else {
            // Accumulate a literal run (1..=127) stopping before any profitable RLE run.
            let lit_start = i;
            let mut lit_len = 0usize;
            while i < n && lit_len < 127 {
                let cb = raw[i];
                let mut crun = 1usize;
                while i + crun < n && raw[i + crun] == cb && crun < 3 {
                    crun += 1;
                }
                if crun >= 3 {
                    break;
                }
                i += 1;
                lit_len += 1;
            }
            out.push(lit_len as u8);
            out.extend_from_slice(&raw[lit_start..lit_start + lit_len]);
        }
    }

    out.push(0x00);
    out
}

/// Validate a standalone Konami Pawapoke RLE slice (decodes every token to the end of
/// `slice` — stopping on the optional trailing `0x00` marker — and verifies lossless
/// re-encode/decode round-trip).
pub fn validate_slice(slice: &[u8]) -> Result<Vec<u8>> {
    if slice.is_empty() {
        return Err(Error::Truncated {
            offset: 0,
            needed: 1,
            available: 0,
        });
    }
    let mut pos = 0usize;
    let mut out = Vec::new();
    while pos < slice.len() {
        let tag = slice[pos];
        pos += 1;
        if tag == 0 {
            if pos != slice.len() {
                return Err(Error::InvalidField {
                    what: "pawapoke_rle_trailing_bytes_after_zero",
                    value: (slice.len() - pos) as u64,
                });
            }
            break;
        }
        if (tag & 0x80) != 0 {
            if (tag & 0x40) == 0 {
                if tag == 0x80 {
                    out.resize(out.len() + 0x40, 0x00);
                } else if tag == 0x81 {
                    out.resize(out.len() + 0x40, 0xFF);
                } else {
                    if pos >= slice.len() {
                        return Err(Error::Truncated {
                            offset: pos,
                            needed: 1,
                            available: 0,
                        });
                    }
                    let val = slice[pos];
                    pos += 1;
                    let count = usize::from(tag & 0x3F) + 1;
                    out.resize(out.len() + count, val);
                }
            } else {
                let val = tag & 0x3F;
                out.extend_from_slice(&[val, val, val]);
            }
        } else {
            let count = usize::from(tag);
            if pos + count > slice.len() {
                return Err(Error::Truncated {
                    offset: pos,
                    needed: count,
                    available: slice.len() - pos,
                });
            }
            out.extend_from_slice(&slice[pos..pos + count]);
            pos += count;
        }
        if out.len() > MAX_UNCOMP_SIZE {
            return Err(Error::InvalidField {
                what: "pawapoke_rle_uncomp_overflow",
                value: out.len() as u64,
            });
        }
    }
    if out.is_empty() {
        return Err(Error::InvalidField {
            what: "pawapoke_rle_empty_output",
            value: 0,
        });
    }
    let reencoded = encode_pawapoke_rle(&out);
    let redecoded = decode_pawapoke_rle(&reencoded, out.len())?;
    if redecoded.output != out {
        return Err(Error::InvalidField {
            what: "pawapoke_rle_roundtrip_mismatch",
            value: out.len() as u64,
        });
    }
    Ok(out)
}

/// Target memory class of a Pawapoke RLE descriptor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PawapokeDstKind {
    /// GBA Video RAM (`0x0600_0000..0x0601_8000`).
    Vram,
    /// GBA Palette RAM (`0x0500_0000..0x0500_0400`).
    Palette,
    /// GBA External WRAM (`0x0200_0000..0x0204_0000`).
    Ewram,
}

fn classify_dst(dst: u32) -> Option<PawapokeDstKind> {
    if (0x0600_0000..0x0601_8000).contains(&dst) {
        Some(PawapokeDstKind::Vram)
    } else if (0x0500_0000..0x0500_0400).contains(&dst) {
        Some(PawapokeDstKind::Palette)
    } else if (0x0200_0000..0x0204_0000).contains(&dst) {
        Some(PawapokeDstKind::Ewram)
    } else {
        None
    }
}

/// Fast validation-only decoder used by the ROM scanner (avoids allocating output buffers).
fn verify_pawapoke_rle(data: &[u8], expected_uncomp: usize) -> Option<(usize, usize)> {
    if expected_uncomp == 0 || expected_uncomp > MAX_SCAN_UNCOMP_SIZE {
        return None;
    }
    let mut pos = 0usize;
    let mut out_len = 0usize;
    let mut rle_ops = 0usize;

    while out_len < expected_uncomp {
        let tag = *data.get(pos)?;
        pos += 1;
        if (tag & 0x80) != 0 {
            rle_ops += 1;
            if (tag & 0x40) == 0 {
                if tag == 0x80 || tag == 0x81 {
                    out_len += 0x40;
                } else {
                    if pos >= data.len() {
                        return None;
                    }
                    pos += 1;
                    out_len += usize::from(tag & 0x3F) + 1;
                }
            } else {
                out_len += 3;
            }
        } else {
            if tag == 0 {
                return None;
            }
            let count = usize::from(tag);
            if pos + count > data.len() {
                return None;
            }
            pos += count;
            out_len += count;
        }
    }

    if out_len != expected_uncomp {
        return None;
    }
    if data.get(pos) == Some(&0) {
        pos += 1;
    }
    Some((pos, rle_ops))
}

/// Scan a GBA ROM for Konami Pawapoke RLE streams (`compress.konami-pawapoke-rle`).
///
/// Strictly gated on [`has_pawapoke_rle_engine_sig`] and driven by verified 12-byte
/// `(src_rom_ptr, dst_addr, uncomp_size)` descriptors (`0%` FP, non-overlapping).
#[must_use]
pub fn scan_konami_pawapoke_rle(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    if rom.len() < 0x1000 || !has_pawapoke_rle_engine_sig(rom) {
        return Vec::new();
    }

    let rom_end_bus = ROM_BASE.saturating_add(rom.len() as u32);
    let mut by_src: BTreeMap<usize, (usize, usize, PawapokeDstKind, u32)> = BTreeMap::new();

    let mut off = 0x1000usize;
    while off + 12 <= rom.len() {
        let Ok(w0) = u32_at(rom, off) else { break };
        let Ok(w1) = u32_at(rom, off + 4) else { break };
        let Ok(w2) = u32_at(rom, off + 8) else { break };

        if (0x0802_0000..rom_end_bus).contains(&w0) {
            if let Some(dst_kind) = classify_dst(w1) {
                let uncomp = w2 as usize;
                if (MIN_UNCOMP_SIZE..=MAX_SCAN_UNCOMP_SIZE).contains(&uncomp) && (uncomp & 3) == 0 {
                    let src = (w0 - ROM_BASE) as usize;
                    if let std::collections::btree_map::Entry::Vacant(e) = by_src.entry(src) {
                        if let Some((consumed, rle_ops)) = verify_pawapoke_rle(&rom[src..], uncomp)
                        {
                            if consumed >= 8 && rle_ops >= 1 && consumed <= uncomp {
                                e.insert((consumed, uncomp, dst_kind, w1));
                            }
                        }
                    }
                }
            }
        }
        off += 4;
    }

    // Filter out any overlapping extents (preferring earlier start offset).
    let mut out = Vec::with_capacity(by_src.len());
    let mut last_end = 0usize;
    for (src, (consumed, _uncomp, dst_kind, _dst_addr)) in by_src {
        if src < last_end {
            continue;
        }
        let subkind = match dst_kind {
            PawapokeDstKind::Vram => "pawapoke_rle_vram",
            PawapokeDstKind::Palette => "pawapoke_rle_pal",
            PawapokeDstKind::Ewram => "pawapoke_rle_wram",
        };
        out.push(DetectedFormatExtent {
            format_id: FORMAT_ID_KONAMI_PAWAPOKE_RLE,
            subkind,
            offset: src,
            size: consumed,
        });
        last_end = src + consumed;
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pawapoke_rle_roundtrip_all_opcodes() {
        let mut raw = Vec::new();
        raw.extend_from_slice(&[0x00; 64]); // 0x80
        raw.extend_from_slice(&[0xFF; 64]); // 0x81
        raw.extend_from_slice(&[0x15, 0x15, 0x15]); // 0xC0 | 0x15
        raw.extend_from_slice(&[0xAB; 19]); // 0x80 | 18, 0xAB
        raw.extend_from_slice(&[0x01, 0x23, 0x45, 0x67, 0x89]); // literals
        raw.extend_from_slice(&[0x00; 64]); // 0x80

        let comp = encode_pawapoke_rle(&raw);
        assert!(comp.len() < raw.len());
        let dec = decode_pawapoke_rle(&comp, raw.len()).expect("decode Pawapoke RLE");
        assert_eq!(dec.output, raw);
        assert_eq!(dec.consumed, comp.len());
        assert!(dec.rle_ops >= 5);
    }

    #[test]
    fn scanner_detects_descriptor_streams_with_sig_and_rejects_without() {
        let mut tile_raw = vec![0u8; 256];
        tile_raw[64..96].fill(0x33);
        tile_raw[128..192].fill(0xFF);
        let comp = encode_pawapoke_rle(&tile_raw);

        let mut rom = vec![0u8; 0x30000];
        let src_off = 0x22000usize;
        rom[src_off..src_off + comp.len()].copy_from_slice(&comp);

        let desc_off = 0x28000usize;
        rom[desc_off..desc_off + 4].copy_from_slice(&(ROM_BASE + src_off as u32).to_le_bytes());
        rom[desc_off + 4..desc_off + 8].copy_from_slice(&0x0600_0000u32.to_le_bytes());
        rom[desc_off + 8..desc_off + 12].copy_from_slice(&(tile_raw.len() as u32).to_le_bytes());

        // Without engine signature: 0 hits.
        assert!(scan_konami_pawapoke_rle(&rom).is_empty());

        // With engine signature: 1 hit.
        rom[0x1508..0x1508 + PAWAPOKE_RLE_THUMB_SIG.len()]
            .copy_from_slice(&PAWAPOKE_RLE_THUMB_SIG);
        let hits = scan_konami_pawapoke_rle(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, src_off);
        assert_eq!(hits[0].size, comp.len());
        assert_eq!(hits[0].subkind, "pawapoke_rle_vram");
        assert_eq!(hits[0].format_id, FORMAT_ID_KONAMI_PAWAPOKE_RLE);
        let validated = validate_slice(&rom[src_off..src_off + comp.len()]).expect("validate");
        assert_eq!(validated, tile_raw);
    }

    #[test]
    fn rejects_overshoot_and_premature_zero() {
        assert!(decode_pawapoke_rle(&[0x00, 0x01], 4).is_err());
        assert!(decode_pawapoke_rle(&[0x80], 32).is_err());
    }
}
