//! A2M master ROM archive parser, symmetric writer, and ROM scanner (`studio.a2m-archive`).
//!
//! Layout:
//! - `+0x00..+h`: `h`-byte header of little-endian `u32` archive-relative section offsets
//!   (`h` in `0x28..=0x38`, multiple of 4), with one metadata/flags word at `pal_slot + 2`
//!   (`pal_slot = 4` for `h = 0x28`, `pal_slot = 5` for `h >= 0x30`).
//! - `+h..+h + pal_count * 0x20`: contiguous 16-color (32-byte) GBA RGB555 palettes.
//! - `+hdr[pal_slot]`: sequential palette offset table (`h, h + 0x20, h + 0x40, ...`,
//!   `>= 8` entries).
//! - `+hdr[1]..+hdr[2]`: tileset offset table; each tileset entry begins with a 12-byte header
//!   `(decomp_size: u32 LE, comp_flag: u32 LE, next_off: u32 LE)` followed by either raw bytes
//!   (`comp_flag == 0`) or an A2M-LZSS compressed stream (`comp_flag == 1`).
//! - For `h >= 0x34`, `hdr[12]` gives the exact byte extent of the archive; for earlier `h < 0x34`
//!   headers, the archive ends after the final monotonic offset table rooted at `hdr[0]`.

use formatkit_core::{u32_at, Error, Result};
use gba_compress::{decode_a2m_lzss, encode_a2m_lzss, A2M_LZSS_MAX_OUTPUT};

use super::{DetectedFormatExtent, FORMAT_ID_A2M_ARCHIVE};

const HEADER_SIZES: [usize; 5] = [0x38, 0x34, 0x30, 0x2C, 0x28];
const MIN_PALETTE_COUNT: usize = 8;
const PALETTE_STRIDE: usize = 0x20;

/// Parsed A2M master archive container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct A2mArchive {
    /// Header byte length (`0x28..=0x38`, multiple of 4).
    pub header_size: usize,
    /// Little-endian `u32` header words (`header_size / 4` entries).
    pub header_words: Vec<u32>,
    /// Index of the palette offset table slot in `header_words` (`4` or `5`).
    pub palette_table_slot: usize,
    /// Number of sequential 16-color palettes indexed by the palette offset table.
    pub palette_count: usize,
    /// Archive-relative byte offset of the palette offset table.
    pub palette_table_offset: usize,
    /// Exact consumed byte length of this archive.
    pub consumed_end: usize,
    /// Raw archive bytes (`0..consumed_end`) for exact byte-identical repacking.
    pub raw: Vec<u8>,
}

impl A2mArchive {
    /// Exact consumed byte length of this archive.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Serialize this archive back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }

    /// Borrow the `index`-th 16-color (32-byte) GBA RGB555 palette from the archive.
    #[must_use]
    pub fn palette_slice(&self, index: usize) -> Option<&[u8]> {
        if index >= self.palette_count {
            return None;
        }
        let off = self.header_size + index * PALETTE_STRIDE;
        self.raw.get(off..off + PALETTE_STRIDE)
    }

    /// Return the archive-relative offsets listed in the `hdr[1]..hdr[2]` tileset offset table.
    #[must_use]
    pub fn tileset_offsets(&self) -> Vec<u32> {
        if self.header_words.len() < 3 {
            return Vec::new();
        }
        let start = self.header_words[1] as usize;
        let end = self.header_words[2] as usize;
        if start >= end || end > self.raw.len() || ((end - start) & 3) != 0 {
            return Vec::new();
        }
        let count = (end - start) / 4;
        let mut offs = Vec::with_capacity(count);
        for i in 0..count {
            if let Ok(v) = u32_at(&self.raw, start + i * 4) {
                offs.push(v);
            }
        }
        offs
    }

    /// Decode the `index`-th tileset entry from `hdr[1]`, handling both uncompressed
    /// (`comp_flag == 0`) and A2M-LZSS compressed (`comp_flag == 1`) payloads.
    pub fn decode_tileset(&self, index: usize) -> Result<Vec<u8>> {
        let offs = self.tileset_offsets();
        let &rel_off = offs.get(index).ok_or(Error::InvalidField {
            what: "A2M tileset index",
            value: index as u64,
        })?;
        let off = rel_off as usize;
        if off.checked_add(12).is_none_or(|end| end > self.raw.len()) {
            return Err(Error::Truncated {
                offset: off,
                needed: 12,
                available: self.raw.len().saturating_sub(off),
            });
        }
        let decomp_size = u32_at(&self.raw, off)? as usize;
        let comp_flag = u32_at(&self.raw, off + 4)?;
        let payload = &self.raw[off + 12..];
        match comp_flag {
            0 => {
                if decomp_size > payload.len() {
                    return Err(Error::Truncated {
                        offset: off + 12,
                        needed: decomp_size,
                        available: payload.len(),
                    });
                }
                Ok(payload[..decomp_size].to_vec())
            }
            1 => {
                let outcome = decode_a2m_lzss(payload, decomp_size.min(A2M_LZSS_MAX_OUTPUT))?;
                if outcome.bytes.len() != decomp_size {
                    return Err(Error::InvalidField {
                        what: "A2M tileset decoded length mismatch",
                        value: outcome.bytes.len() as u64,
                    });
                }
                Ok(outcome.bytes)
            }
            other => Err(Error::InvalidField {
                what: "A2M tileset compression flag",
                value: u64::from(other),
            }),
        }
    }

    /// Construct a minimal valid `h = 0x38` A2M archive from 16-color palettes and tilesets
    /// (each tileset is `(raw_bytes, compress_with_a2m_lzss)`).
    pub fn build_minimal(palettes: &[[u8; 32]], tilesets: &[(&[u8], bool)]) -> Result<Self> {
        if palettes.len() < MIN_PALETTE_COUNT {
            return Err(Error::InvalidField {
                what: "A2M palette count",
                value: palettes.len() as u64,
            });
        }
        let h = 0x38usize;
        let mut buf = vec![0u8; h];

        // Palettes at +h
        for pal in palettes {
            buf.extend_from_slice(pal);
        }

        // Tileset entries
        let mut ts_offsets = Vec::with_capacity(tilesets.len());
        for &(raw_ts, compress) in tilesets {
            while (buf.len() & 3) != 0 {
                buf.push(0);
            }
            let entry_off = buf.len();
            ts_offsets.push(entry_off as u32);
            let payload = if compress {
                encode_a2m_lzss(raw_ts)?
            } else {
                raw_ts.to_vec()
            };
            let next_off = (entry_off + 12 + payload.len() + 3) & !3;
            buf.extend_from_slice(&(raw_ts.len() as u32).to_le_bytes());
            buf.extend_from_slice(&(u32::from(compress)).to_le_bytes());
            buf.extend_from_slice(&(next_off as u32).to_le_bytes());
            buf.extend_from_slice(&payload);
            while buf.len() < next_off {
                buf.push(0);
            }
        }

        let sec8 = buf.len() as u32;
        buf.extend_from_slice(&[0u8; 4]);
        let sec9 = buf.len() as u32;
        buf.extend_from_slice(&[0u8; 4]);

        let sec6 = buf.len() as u32;
        buf.extend_from_slice(&[0u8; 4]);
        let sec13 = buf.len() as u32;
        buf.extend_from_slice(&[0u8; 4]);

        // Palette offset table at hdr[5]
        let pal_tbl_off = buf.len() as u32;
        for i in 0..palettes.len() {
            buf.extend_from_slice(&((h + i * PALETTE_STRIDE) as u32).to_le_bytes());
        }
        // Terminator / separator before tileset offset table (mirrors 256-color palette table gap).
        buf.extend_from_slice(&0u32.to_le_bytes());

        // Tileset offset table at hdr[1]..hdr[2]
        let sec1 = buf.len() as u32;
        for &o in &ts_offsets {
            buf.extend_from_slice(&o.to_le_bytes());
        }
        let sec2 = buf.len() as u32;
        let sec3 = buf.len() as u32;
        let sec4 = buf.len() as u32;
        let sec0 = buf.len() as u32;
        let sec10 = buf.len() as u32;
        let sec11 = buf.len() as u32;
        let sec12 = buf.len() as u32;

        let hdr: [u32; 14] = [
            sec0, sec1, sec2, sec3, sec4, pal_tbl_off, sec6, 0, sec8, sec9, sec10, sec11, sec12,
            sec13,
        ];
        for (i, &w) in hdr.iter().enumerate() {
            buf[i * 4..i * 4 + 4].copy_from_slice(&w.to_le_bytes());
        }
        parse(&buf)
    }
}

fn try_parse_with_header(slice: &[u8], h: usize, pal_slot: usize) -> Option<A2mArchive> {
    if slice.len() < h + MIN_PALETTE_COUNT * PALETTE_STRIDE + MIN_PALETTE_COUNT * 4 {
        return None;
    }
    let word_count = h / 4;
    if pal_slot + 2 >= word_count {
        return None;
    }
    let mut hdr = Vec::with_capacity(word_count);
    for i in 0..word_count {
        hdr.push(u32_at(slice, i * 4).ok()?);
    }

    let pal_tbl_off = hdr[pal_slot] as usize;
    if (pal_tbl_off & 3) != 0
        || pal_tbl_off < h + MIN_PALETTE_COUNT * PALETTE_STRIDE
        || pal_tbl_off
            .checked_add(MIN_PALETTE_COUNT * 4)
            .is_none_or(|end| end > slice.len())
    {
        return None;
    }

    // Verify sequential palette offset table: h, h + 0x20, h + 0x40, ...
    let mut pal_count = 0usize;
    while pal_tbl_off + pal_count * 4 + 4 <= slice.len() {
        let v = u32_at(slice, pal_tbl_off + pal_count * 4).ok()? as usize;
        if v == h + pal_count * PALETTE_STRIDE {
            pal_count += 1;
        } else {
            break;
        }
    }
    if pal_count < MIN_PALETTE_COUNT {
        return None;
    }
    if pal_tbl_off < h + pal_count * PALETTE_STRIDE {
        return None;
    }

    // Validate all offset header slots (every slot except the metadata/flags word at pal_slot + 2).
    let meta_slot = pal_slot + 2;
    for (i, &w) in hdr.iter().enumerate() {
        if i == meta_slot {
            continue;
        }
        let off = w as usize;
        if (off & 3) != 0 || off < h || off > slice.len() {
            return None;
        }
    }

    // Structural directory ordering invariants observed across A2M header revisions.
    if hdr[pal_slot + 1] >= hdr[pal_slot] {
        return None;
    }
    if !(hdr[1] <= hdr[2] && hdr[2] <= hdr[3] && hdr[3] <= hdr[0]) {
        return None;
    }
    let pal_tbl_end = pal_tbl_off + pal_count * 4;
    if (hdr[1] as usize) < pal_tbl_end {
        return None;
    }

    let consumed_end = if h >= 0x34 {
        if !(hdr[3] <= hdr[4]
            && hdr[4] <= hdr[0]
            && hdr[0] <= hdr[10]
            && hdr[10] <= hdr[11]
            && hdr[11] <= hdr[12])
        {
            return None;
        }
        hdr[12] as usize
    } else {
        let max_off = hdr
            .iter()
            .enumerate()
            .filter(|&(i, _)| i != meta_slot)
            .map(|(_, &w)| w as usize)
            .max()?;
        if (hdr[0] as usize) == max_off {
            // Walk trailing monotonic 4-byte-aligned offset table rooted at hdr[0].
            let mut end = max_off;
            let mut prev = 0u32;
            while end + 4 <= slice.len() {
                let v = u32_at(slice, end).ok()?;
                if (v & 3) == 0 && (v as usize) >= h && (v as usize) < max_off && v >= prev {
                    prev = v;
                    end += 4;
                } else {
                    break;
                }
            }
            end
        } else {
            max_off
        }
    };

    if consumed_end < pal_tbl_end || consumed_end > slice.len() {
        return None;
    }

    Some(A2mArchive {
        header_size: h,
        header_words: hdr,
        palette_table_slot: pal_slot,
        palette_count: pal_count,
        palette_table_offset: pal_tbl_off,
        consumed_end,
        raw: slice[..consumed_end].to_vec(),
    })
}

/// Parse and validate an A2M master archive starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<A2mArchive> {
    for &h in &HEADER_SIZES {
        let slots: &[usize] = if h >= 0x30 { &[5, 4] } else { &[4] };
        for &pal_slot in slots {
            if let Some(archive) = try_parse_with_header(slice, h, pal_slot) {
                return Ok(archive);
            }
        }
    }
    Err(Error::InvalidField {
        what: "A2M master archive header",
        value: 0,
    })
}

/// Scan a GBA ROM image for A2M master archives (`studio.a2m-archive`).
pub fn scan_a2m_archive(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut candidates: Vec<DetectedFormatExtent> = Vec::new();
    let min_tbl_bytes = MIN_PALETTE_COUNT * 4;
    if rom.len() < 0x100 + min_tbl_bytes {
        return candidates;
    }

    // Fast single-pass scan for sequential palette offset tables: h, h+0x20, ..., h+0xE0.
    const MAX_FAILED_BACKWARD_PROBES: usize = 64;
    let mut failed_backward_probes = 0usize;
    let mut tbl = 0x100usize;
    while tbl + min_tbl_bytes <= rom.len() {
        let Ok(w0) = u32_at(rom, tbl) else {
            break;
        };
        if (0x28..=0x38).contains(&w0) && (w0 & 3) == 0 {
            let h = w0 as usize;
            let mut matched = true;
            for i in 1..MIN_PALETTE_COUNT {
                if u32_at(rom, tbl + i * 4).ok() != Some(w0 + (i * PALETTE_STRIDE) as u32) {
                    matched = false;
                    break;
                }
            }
            if matched && failed_backward_probes < MAX_FAILED_BACKWARD_PROBES {
                let slots: &[usize] = if h >= 0x30 { &[5, 4] } else { &[4] };
                let mut found_here = false;
                let mut header_probes = 0usize;

                // Search backwards for a 4-byte-aligned header `base` where
                // `hdr[pal_slot] == tbl - base`, i.e., `val + off == tbl + pal_slot * 4`.
                let mut off = 0x100usize;
                while off < tbl && header_probes < MAX_FAILED_BACKWARD_PROBES {
                    if let Ok(val) = u32_at(rom, off) {
                        let sum = (val as usize).saturating_add(off);
                        if sum >= tbl {
                            let diff = sum - tbl;
                            if diff < h && (diff & 3) == 0 {
                                let pal_slot = diff / 4;
                                if slots.contains(&pal_slot) && off >= diff {
                                    let base = off - diff;
                                    if base >= 0x100 {
                                        header_probes += 1;
                                        if let Some(arc) =
                                            try_parse_with_header(&rom[base..], h, pal_slot)
                                        {
                                            if base + arc.palette_table_offset == tbl {
                                                candidates.push(DetectedFormatExtent {
                                                    format_id: FORMAT_ID_A2M_ARCHIVE,
                                                    subkind: "a2m_archive",
                                                    offset: base,
                                                    size: arc.consumed_end,
                                                });
                                                found_here = true;
                                                break;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    off += 4;
                }

                if found_here {
                    // Advance past the sequential palette table entries.
                    let mut n = MIN_PALETTE_COUNT;
                    while tbl + n * 4 + 4 <= rom.len()
                        && u32_at(rom, tbl + n * 4).ok() == Some(w0 + (n * PALETTE_STRIDE) as u32)
                    {
                        n += 1;
                    }
                    tbl += n * 4;
                    continue;
                } else {
                    failed_backward_probes += 1;
                }
            }
        }
        tbl += 4;
    }

    // Sort by (offset, Reverse(size)) and drop any nested/overlapping duplicates.
    candidates.sort_by(|a, b| a.offset.cmp(&b.offset).then_with(|| b.size.cmp(&a.size)));
    let mut out: Vec<DetectedFormatExtent> = Vec::with_capacity(candidates.len());
    let mut last_end = 0usize;
    for ext in candidates {
        if ext.offset >= last_end {
            last_end = ext.offset + ext.size;
            out.push(ext);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthetic_archive_roundtrip_and_scan() {
        let pals = [[0x55u8; 32]; 10];
        let mut ts0 = Vec::new();
        for i in 0..32u8 {
            ts0.extend_from_slice(&[0x12, 0x34, 0x56, 0x78, i, i, 0xAA, 0xBB]);
        }
        let ts1 = vec![0x99u8; 128];

        let arc = A2mArchive::build_minimal(&pals, &[(&ts0, true), (&ts1, false)]).unwrap();
        assert_eq!(arc.header_size, 0x38);
        assert_eq!(arc.palette_count, 10);
        assert_eq!(arc.palette_slice(0), Some(&pals[0][..]));
        assert_eq!(arc.decode_tileset(0).unwrap(), ts0);
        assert_eq!(arc.decode_tileset(1).unwrap(), ts1);

        let bytes = arc.to_bytes().unwrap();
        let reparsed = parse(&bytes).unwrap();
        assert_eq!(reparsed.to_bytes().unwrap(), bytes);

        let mut rom = vec![0u8; 0x200];
        let base = rom.len();
        rom.extend_from_slice(&bytes);
        rom.extend_from_slice(&[0xFFu8; 0x100]);

        let hits = scan_a2m_archive(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].format_id, FORMAT_ID_A2M_ARCHIVE);
        assert_eq!(hits[0].offset, base);
        assert_eq!(hits[0].size, bytes.len());
    }

    #[test]
    fn rejects_truncated_and_invalid_archives() {
        assert!(parse(&[]).is_err());
        assert!(parse(&[0u8; 64]).is_err());
        assert!(scan_a2m_archive(&[0u8; 0x400]).is_empty());
    }
}
