//! Code-anchored Konami KCEO `0xF0` variable-length LZ/RLE stream & strip-chain
//! parser, decompressor, and ROM scanner (`studio.konami-kceo-f0`).
//!
//! Full-screen frames are stored as contiguous back-to-back `0xF0` strips that
//! share sliding-window history across strips.

use formatkit_core::{Error, Result};
use gba_compress::{
    decode_konami_kceo_f0_chunk_into, validate_konami_kceo_f0_chunk, KONAMI_KCEO_F0_ARM_SIG,
    KONAMI_KCEO_F0_CMP_SIG, KONAMI_KCEO_F0_MAX_OUTPUT, MAGIC_KONAMI_KCEO_F0,
};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_KONAMI_KCEO_F0};

const CODE_SCAN_LIMIT: usize = 0x20_0000;
const CMP_WINDOW_BYTES: usize = 48;
const SCAN_START_OFFSET: usize = 0x1000;
const MIN_CHUNK_PROBE_LEN: usize = 8;
const MIN_FIRST_COMP_LEN: usize = 32;
const MIN_FIRST_LZ_OPS: usize = 3;
const MIN_SINGLE_COMP_LEN: usize = 64;
const MIN_SINGLE_LZ_OPS: usize = 4;
const MIN_CHAIN_COMP_LEN: usize = 8;
const MIN_CHAIN_LZ_OPS: usize = 1;
const MIN_SHORT_LEAD_CHAIN_STRIPS: usize = 4;
const MIN_SHORT_LEAD_CHAIN_BYTES: usize = 64;

/// Metadata for a single `0xF0` strip inside a [`KonamiKceoF0Asset`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KonamiKceoF0Strip {
    /// Byte offset of this strip relative to the start of the asset.
    pub rel_offset: usize,
    /// Exact compressed byte length of this strip.
    pub compressed_len: usize,
    /// Exact uncompressed byte length of this strip.
    pub uncompressed_len: usize,
    /// Number of LZ back-reference commands executed in this strip.
    pub lz_ops: usize,
}

/// Parsed Konami KCEO `0xF0` single stream or multi-strip chain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KonamiKceoF0Asset {
    /// Ordered strips (1 for a standalone stream, `>= 2` for a strip-chained frame).
    pub strips: Vec<KonamiKceoF0Strip>,
    /// Raw encoded bytes preserved for exact byte-identical repacking.
    pub raw: Vec<u8>,
    /// Exact consumed byte length (`raw.len()`).
    pub consumed_end: usize,
}

impl KonamiKceoF0Asset {
    /// Exact consumed byte length of this stream or strip chain.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Total uncompressed byte length across all strips.
    #[must_use]
    pub fn total_uncompressed_len(&self) -> usize {
        self.strips.iter().map(|s| s.uncompressed_len).sum()
    }

    /// Decompress all strips sequentially into a single contiguous buffer,
    /// preserving cross-strip sliding-window history.
    pub fn decode(&self) -> Result<Vec<u8>> {
        let mut history = Vec::new();
        for strip in &self.strips {
            let end = strip
                .rel_offset
                .checked_add(strip.compressed_len)
                .filter(|&e| e <= self.raw.len())
                .ok_or(Error::Truncated {
                    offset: strip.rel_offset,
                    needed: strip.compressed_len,
                    available: self.raw.len().saturating_sub(strip.rel_offset),
                })?;
            decode_konami_kceo_f0_chunk_into(
                &self.raw[strip.rel_offset..end],
                &mut history,
                KONAMI_KCEO_F0_MAX_OUTPUT,
            )?;
        }
        Ok(history)
    }

    /// Decompress all strips, returning each strip's decoded bytes separately
    /// while maintaining shared sliding-window history across strips.
    pub fn decode_strips(&self) -> Result<Vec<Vec<u8>>> {
        let mut history = Vec::new();
        let mut out = Vec::with_capacity(self.strips.len());
        for strip in &self.strips {
            let start = history.len();
            let end = strip
                .rel_offset
                .checked_add(strip.compressed_len)
                .filter(|&e| e <= self.raw.len())
                .ok_or(Error::Truncated {
                    offset: strip.rel_offset,
                    needed: strip.compressed_len,
                    available: self.raw.len().saturating_sub(strip.rel_offset),
                })?;
            decode_konami_kceo_f0_chunk_into(
                &self.raw[strip.rel_offset..end],
                &mut history,
                KONAMI_KCEO_F0_MAX_OUTPUT,
            )?;
            out.push(history[start..].to_vec());
        }
        Ok(out)
    }

    /// Serialize this asset back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

fn has_kceo_f0_code_anchor_in_slice(slice: &[u8]) -> bool {
    let code = &slice[..slice.len().min(CODE_SCAN_LIMIT)];
    if code.len() < KONAMI_KCEO_F0_ARM_SIG.len() {
        return false;
    }
    let mut search_from = 0usize;
    while search_from + KONAMI_KCEO_F0_ARM_SIG.len() <= code.len() {
        let Some(rel) = code[search_from..]
            .windows(KONAMI_KCEO_F0_ARM_SIG.len())
            .position(|w| w == KONAMI_KCEO_F0_ARM_SIG)
        else {
            return false;
        };
        let pos = search_from + rel;
        let win_end = (pos + CMP_WINDOW_BYTES).min(code.len());
        if code[pos..win_end]
            .windows(KONAMI_KCEO_F0_CMP_SIG.len())
            .any(|w| w == KONAMI_KCEO_F0_CMP_SIG)
        {
            return true;
        }
        search_from = pos + 1;
    }
    false
}

/// Check whether `rom` (or any bank-aligned multicart sub-ROM inside `rom`) contains
/// the Konami KCEO `0xF0` ARM IWRAM decompressor signature.
#[must_use]
pub fn has_kceo_f0_code_anchor(rom: &[u8]) -> bool {
    if has_kceo_f0_code_anchor_in_slice(rom) {
        return true;
    }
    crate::scan_multicart_subroms(rom).into_iter().any(|sub| {
        sub.offset
            .checked_add(sub.length)
            .filter(|&end| end <= rom.len())
            .is_some_and(|end| has_kceo_f0_code_anchor_in_slice(&rom[sub.offset..end]))
    })
}

/// Parse and validate a Konami KCEO `0xF0` stream or contiguous strip chain starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<KonamiKceoF0Asset> {
    if slice.len() < MIN_CHUNK_PROBE_LEN || slice[0] != MAGIC_KONAMI_KCEO_F0 {
        return Err(Error::InvalidField {
            what: "Konami KCEO F0 header",
            value: slice.first().copied().map_or(0, u64::from),
        });
    }

    let mut history = Vec::new();
    let first = decode_konami_kceo_f0_chunk_into(slice, &mut history, KONAMI_KCEO_F0_MAX_OUTPUT)?;
    if first.consumed < MIN_CHAIN_COMP_LEN
        || first.lz_ops < MIN_CHAIN_LZ_OPS
        || first.consumed >= first.out_len
    {
        return Err(Error::InvalidField {
            what: "Konami KCEO F0 first strip validation",
            value: first.consumed as u64,
        });
    }

    let mut strips = vec![KonamiKceoF0Strip {
        rel_offset: 0,
        compressed_len: first.consumed,
        uncompressed_len: first.out_len,
        lz_ops: first.lz_ops,
    }];
    let mut chain_end = first.consumed;

    loop {
        let aligned = align_up_4(chain_end);
        let candidates: &[usize] = if aligned == chain_end {
            &[chain_end]
        } else {
            &[chain_end, aligned]
        };

        let mut chained = false;
        for &cand in candidates {
            if cand + MIN_CHUNK_PROBE_LEN <= slice.len() && slice[cand] == MAGIC_KONAMI_KCEO_F0 {
                let hist_before = history.len();
                if let Ok(st) = decode_konami_kceo_f0_chunk_into(
                    &slice[cand..],
                    &mut history,
                    KONAMI_KCEO_F0_MAX_OUTPUT,
                ) {
                    if st.consumed >= MIN_CHAIN_COMP_LEN && st.lz_ops >= MIN_CHAIN_LZ_OPS {
                        strips.push(KonamiKceoF0Strip {
                            rel_offset: cand,
                            compressed_len: st.consumed,
                            uncompressed_len: st.out_len,
                            lz_ops: st.lz_ops,
                        });
                        chain_end = cand + st.consumed;
                        chained = true;
                        break;
                    }
                    // Strip decoded cleanly but failed chain threshold; roll back history.
                    history.truncate(hist_before);
                }
            }
        }
        if !chained {
            break;
        }
    }

    let strong_first =
        first.consumed >= MIN_FIRST_COMP_LEN && first.lz_ops >= MIN_FIRST_LZ_OPS;
    let accept = if strong_first {
        strips.len() >= 2
            || (first.consumed >= MIN_SINGLE_COMP_LEN && first.lz_ops >= MIN_SINGLE_LZ_OPS)
    } else {
        strips.len() >= MIN_SHORT_LEAD_CHAIN_STRIPS && chain_end >= MIN_SHORT_LEAD_CHAIN_BYTES
    };
    if !accept {
        return Err(Error::InvalidField {
            what: "Konami KCEO F0 standalone stream threshold",
            value: first.consumed as u64,
        });
    }

    Ok(KonamiKceoF0Asset {
        strips,
        raw: slice[..chain_end].to_vec(),
        consumed_end: chain_end,
    })
}

fn scan_konami_kceo_f0_region(slice: &[u8], base_offset: usize) -> Vec<DetectedFormatExtent> {
    let n = slice.len();
    let mut found = Vec::new();
    let mut off = SCAN_START_OFFSET;

    while off + MIN_CHUNK_PROBE_LEN <= n {
        if slice[off] == MAGIC_KONAMI_KCEO_F0 {
            if let Ok(first) =
                validate_konami_kceo_f0_chunk(&slice[off..], 0, KONAMI_KCEO_F0_MAX_OUTPUT)
            {
                if first.consumed >= MIN_CHAIN_COMP_LEN
                    && first.lz_ops >= MIN_CHAIN_LZ_OPS
                    && first.consumed < first.out_len
                {
                    let chain_start = off;
                    let mut chain_end = off + first.consumed;
                    let mut chain_cnt = 1usize;
                    let mut hist_len = first.out_len;

                    loop {
                        let aligned = align_up_4(chain_end);
                        let candidates: &[usize] = if aligned == chain_end {
                            &[chain_end]
                        } else {
                            &[chain_end, aligned]
                        };

                        let mut chained = false;
                        for &cand in candidates {
                            if cand + MIN_CHUNK_PROBE_LEN <= n
                                && slice[cand] == MAGIC_KONAMI_KCEO_F0
                            {
                                if let Ok(st) = validate_konami_kceo_f0_chunk(
                                    &slice[cand..],
                                    hist_len,
                                    KONAMI_KCEO_F0_MAX_OUTPUT,
                                ) {
                                    if st.consumed >= MIN_CHAIN_COMP_LEN
                                        && st.lz_ops >= MIN_CHAIN_LZ_OPS
                                    {
                                        chain_end = cand + st.consumed;
                                        chain_cnt += 1;
                                        hist_len = hist_len.saturating_add(st.out_len);
                                        chained = true;
                                        break;
                                    }
                                }
                            }
                        }
                        if !chained {
                            break;
                        }
                    }

                    let strong_first =
                        first.consumed >= MIN_FIRST_COMP_LEN && first.lz_ops >= MIN_FIRST_LZ_OPS;
                    let total_comp = chain_end - chain_start;
                    let accept = if strong_first {
                        chain_cnt >= 2
                            || (first.consumed >= MIN_SINGLE_COMP_LEN
                                && first.lz_ops >= MIN_SINGLE_LZ_OPS)
                    } else {
                        chain_cnt >= MIN_SHORT_LEAD_CHAIN_STRIPS
                            && total_comp >= MIN_SHORT_LEAD_CHAIN_BYTES
                    };

                    if accept {
                        found.push(DetectedFormatExtent {
                            format_id: FORMAT_ID_KONAMI_KCEO_F0,
                            subkind: if chain_cnt >= 2 {
                                "kceo_f0_chain"
                            } else {
                                "kceo_f0_stream"
                            },
                            offset: base_offset + chain_start,
                            size: total_comp,
                        });
                        off = (chain_end + 1) & !1;
                        continue;
                    }
                }
            }
        }
        off += 2;
    }

    found
}

/// Scan a GBA ROM image (and any bank-aligned multicart sub-ROMs) for code-anchored
/// Konami KCEO `0xF0` streams and strip chains.
///
/// For multicart compilations, each sub-ROM is checked independently for the KCEO `0xF0`
/// code anchor and only sub-ROMs carrying the anchor are scanned, preventing false
/// positives in sibling sub-ROMs that use unrelated engines.
pub fn scan_konami_kceo_f0(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let subroms = crate::scan_multicart_subroms(rom);
    if subroms.is_empty() {
        if !has_kceo_f0_code_anchor_in_slice(rom) {
            return Vec::new();
        }
        return scan_konami_kceo_f0_region(rom, 0);
    }

    let mut found = Vec::new();
    let root_end = subroms[0].offset.min(rom.len());
    if has_kceo_f0_code_anchor_in_slice(&rom[..root_end]) {
        found.extend(scan_konami_kceo_f0_region(&rom[..root_end], 0));
    }

    for sub in subroms {
        let Some(sub_end) = sub.offset.checked_add(sub.length) else {
            continue;
        };
        if sub_end > rom.len() {
            continue;
        }
        let sub_slice = &rom[sub.offset..sub_end];
        if has_kceo_f0_code_anchor_in_slice(sub_slice) {
            found.extend(scan_konami_kceo_f0_region(sub_slice, sub.offset));
        }
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use gba_compress::{encode_konami_kceo_f0, encode_konami_kceo_f0_with_history};

    fn make_complex_strip(seed: u8, len: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(len);
        for i in 0..len {
            // Mix literals and repeating motifs so encoder emits >= 4 LZ backrefs and >= 64B.
            let blk = i / 32;
            let pos = i % 32;
            if pos < 12 {
                out.push(seed.wrapping_add((blk as u8).wrapping_mul(17)).wrapping_add(pos as u8));
            } else {
                out.push(seed.wrapping_add(((pos - 12) % 7) as u8));
            }
        }
        out
    }

    #[test]
    fn scans_and_decodes_multi_strip_chain() {
        let strip0 = make_complex_strip(0x11, 2048);
        let mut strip1 = make_complex_strip(0x22, 1024);
        strip1.extend_from_slice(&strip0[0..1024]); // cross-strip backref into strip 0!
        let mut strip2 = make_complex_strip(0x33, 1024);
        strip2.extend_from_slice(&strip0[256..768]);
        strip2.extend_from_slice(&strip1[0..512]); // cross-strip backref into strip 0 + 1!

        let enc0 = encode_konami_kceo_f0(&strip0).unwrap();
        let enc1 = encode_konami_kceo_f0_with_history(&strip1, &strip0).unwrap();
        let mut hist01 = strip0.clone();
        hist01.extend_from_slice(&strip1);
        let enc2 = encode_konami_kceo_f0_with_history(&strip2, &hist01).unwrap();

        let mut rom = vec![0x00u8; 0x8000];
        // Plant ARM code anchor + CMP signature within 48 bytes
        rom[0x400..0x400 + KONAMI_KCEO_F0_ARM_SIG.len()].copy_from_slice(&KONAMI_KCEO_F0_ARM_SIG);
        rom[0x418..0x418 + KONAMI_KCEO_F0_CMP_SIG.len()].copy_from_slice(&KONAMI_KCEO_F0_CMP_SIG);

        // Place strip0 at 0x2000, strip1 immediately back-to-back, strip2 4-byte aligned!
        let mut cur = 0x2000usize;
        rom[cur..cur + enc0.len()].copy_from_slice(&enc0);
        cur += enc0.len();
        rom[cur..cur + enc1.len()].copy_from_slice(&enc1);
        cur = align_up_4(cur + enc1.len());
        rom[cur..cur + enc2.len()].copy_from_slice(&enc2);
        let end = cur + enc2.len();

        let hits = scan_konami_kceo_f0(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].format_id, FORMAT_ID_KONAMI_KCEO_F0);
        assert_eq!(hits[0].subkind, "kceo_f0_chain");
        assert_eq!(hits[0].offset, 0x2000);
        assert_eq!(hits[0].size, end - 0x2000);

        let parsed = parse(&rom[hits[0].offset..hits[0].offset + hits[0].size]).unwrap();
        assert_eq!(parsed.strips.len(), 3);
        assert_eq!(parsed.consumed_end(), hits[0].size);
        assert_eq!(parsed.total_uncompressed_len(), 2048 * 3);
        assert_eq!(
            parsed.to_bytes().unwrap(),
            &rom[hits[0].offset..hits[0].offset + hits[0].size]
        );

        let strips_dec = parsed.decode_strips().unwrap();
        assert_eq!(strips_dec[0], strip0);
        assert_eq!(strips_dec[1], strip1);
        assert_eq!(strips_dec[2], strip2);
    }

    #[test]
    fn code_anchor_prevents_false_positives() {
        let strip0 = make_complex_strip(0x11, 2048);
        let enc0 = encode_konami_kceo_f0(&strip0).unwrap();
        let mut rom = vec![0x00u8; 0x8000];
        rom[0x2000..0x2000 + enc0.len()].copy_from_slice(&enc0);
        // No code anchor -> 0 hits!
        assert!(scan_konami_kceo_f0(&rom).is_empty());
    }

    fn write_synthetic_agb_header(buf: &mut [u8], base: usize, code: &[u8; 4]) {
        buf[base..base + 4].copy_from_slice(&0xEA00_002Eu32.to_le_bytes());
        buf[base + crate::AGB_LOGO_OFFSET..base + crate::AGB_LOGO_OFFSET + crate::AGB_LOGO_LEN]
            .copy_from_slice(&crate::AGB_NINTENDO_LOGO);
        buf[base + 0xAC..base + 0xB0].copy_from_slice(code);
        buf[base + 0xB0..base + 0xB2].copy_from_slice(b"A4");
        buf[base + 0xB2] = crate::FIXED_VALUE;
        buf[base + 0xBD] = crate::compute_header_complement(&buf[base + 0xA0..base + 0xBD]);
    }

    #[test]
    fn scans_multicart_subrom_only_where_code_anchor_present() {
        let strip0 = make_complex_strip(0x11, 2048);
        let enc0 = encode_konami_kceo_f0(&strip0).unwrap();

        // 256 KiB multicart: sub-ROM 0 at 0x10000 (no anchor), sub-ROM 1 at 0x20000 (has anchor)
        let mut rom = vec![0x00u8; 0x40000];
        write_synthetic_agb_header(&mut rom, 0x0, b"BFBP");
        write_synthetic_agb_header(&mut rom, 0x10000, b"A4DP");
        write_synthetic_agb_header(&mut rom, 0x20000, b"A6DP");

        // Plant a 0xF0 stream in sub-ROM 0 (no code anchor -> MUST NOT be matched)
        rom[0x12000..0x12000 + enc0.len()].copy_from_slice(&enc0);

        // Plant code anchor + 0xF0 stream in sub-ROM 1 (at 0x20000)
        rom[0x20400..0x20400 + KONAMI_KCEO_F0_ARM_SIG.len()]
            .copy_from_slice(&KONAMI_KCEO_F0_ARM_SIG);
        rom[0x20418..0x20418 + KONAMI_KCEO_F0_CMP_SIG.len()]
            .copy_from_slice(&KONAMI_KCEO_F0_CMP_SIG);
        rom[0x22000..0x22000 + enc0.len()].copy_from_slice(&enc0);

        assert!(has_kceo_f0_code_anchor(&rom));
        let hits = scan_konami_kceo_f0(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, 0x22000);
        assert_eq!(hits[0].size, enc0.len());
    }
}
