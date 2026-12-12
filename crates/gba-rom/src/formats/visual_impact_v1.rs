//! Visual Impact v1 flat VFS container (`studio.visual-impact-vfs-v1`) and
//! `0x01234567` Haruhiko Okumura LZSS streams.
//!
//! ## Binary Layout (little-endian)
//! Located at a 4-byte-aligned ROM offset `base`:
//! - `u32 count` (`2..=30_000`)
//! - `ViVfsV1Record[count]`: 16-byte `(u32 flags, u32 size, u32 rel_offset, u32 reserved)`
//!   - `flags == 0x0000_0000`: empty/sentinel slot (`size == 0 && rel_offset == 0`)
//!   - `flags == 0x0000_0001`: uncompressed raw payload
//!   - `flags == 0x1234_5678`: compressed with `0x01234567` Okumura LZSS
//!   - `reserved == 0x0000_0000`
//!   - First non-empty entry starts at `rel_offset == 4 + count * 16`
//!   - Subsequent non-empty entries are contiguous (exact or 4-byte aligned):
//!     - **Mode A**: `size` includes the 4-byte `0x01234567` magic for LZ01 entries.
//!     - **Mode B**: `size` excludes the 4-byte `0x01234567` magic for LZ01 entries
//!       (on-disk payload length is `size + 4`).

use std::collections::HashSet;

use formatkit_core::{u32_at, Error, Result};

use super::visual_impact::{decode_okumura_lzss, encode_okumura_lzss};
use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_VISUAL_IMPACT_VFS_V1};

/// Empty/sentinel directory slot flag.
pub const VI_V1_FLAG_EMPTY: u32 = 0x0000_0000;
/// Uncompressed raw entry flag.
pub const VI_V1_FLAG_RAW: u32 = 0x0000_0001;
/// `0x01234567` Okumura LZSS compressed entry flag.
pub const VI_V1_FLAG_LZ01: u32 = 0x1234_5678;
/// Byte representation of [`VI_V1_FLAG_LZ01`] (little-endian).
pub const VI_V1_FLAG_LZ01_BYTES: &[u8; 4] = b"\x78\x56\x34\x12";
/// 4-byte little-endian magic prefix on Visual Impact v1 Okumura LZSS streams (`0x01234567`).
pub const VI_LZ01_MAGIC: u32 = 0x0123_4567;

/// Minimum directory slot count.
pub const MIN_ENTRIES: usize = 2;
/// Maximum directory slot count.
pub const MAX_ENTRIES: usize = 30_000;
/// Minimum archive size (`4 + 2 * 16 + 5` = 41 bytes).
pub const MIN_ARCHIVE_SIZE: usize = 41;

/// Visual Impact v1 VFS packing mode for `0x12345678` LZ01 entry sizes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViVfsV1Mode {
    /// Mode A: `size` includes the 4-byte `0x01234567` magic prefix.
    ModeA,
    /// Mode B: `size` excludes the 4-byte `0x01234567` magic prefix (on-disk length is `size + 4`).
    ModeB,
}

/// Decompress a Visual Impact v1 `0x01234567` Haruhiko Okumura LZSS stream.
pub fn decode_vi_lz01(data: &[u8]) -> Result<Vec<u8>> {
    if data.len() < 5 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 5,
            available: data.len(),
        });
    }
    let magic = u32_at(data, 0)?;
    if magic != VI_LZ01_MAGIC {
        return Err(Error::InvalidField {
            what: "vi_lz01_magic",
            value: u64::from(magic),
        });
    }
    let out = decode_okumura_lzss(&data[4..], None)?;
    if out.is_empty() {
        return Err(Error::InvalidField {
            what: "vi_lz01_empty_output",
            value: 0,
        });
    }
    Ok(out)
}

/// Compress raw bytes into a Visual Impact v1 `0x01234567` Okumura LZSS stream.
#[must_use]
pub fn encode_vi_lz01(raw: &[u8]) -> Vec<u8> {
    let encoded = encode_okumura_lzss(raw);
    let mut out = Vec::with_capacity(4 + encoded.len());
    out.extend_from_slice(&VI_LZ01_MAGIC.to_le_bytes());
    out.extend_from_slice(&encoded);
    out
}

/// One directory slot in a [`ViVfsV1Archive`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViVfsV1Entry {
    /// Entry flags (`0` = empty, `1` = raw, `0x12345678` = LZ01).
    pub flags: u32,
    /// Recorded size field from the directory entry.
    pub size: u32,
    /// Byte offset relative to the start of the archive (`0` for empty slots).
    pub rel_offset: u32,
    /// On-disk payload bytes (empty for empty slots; `size + 4` for Mode B LZ01 entries).
    pub payload: Vec<u8>,
    /// Preserved alignment padding bytes (`0..=3`) between this entry and the next non-empty entry.
    pub trailing_pad: Vec<u8>,
}

/// Parsed Visual Impact v1 flat VFS archive (`studio.visual-impact-vfs-v1`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViVfsV1Archive {
    /// Packing mode (`ModeA` or `ModeB`).
    pub mode: ViVfsV1Mode,
    /// All directory slots in index order (including empty sentinel slots).
    pub entries: Vec<ViVfsV1Entry>,
    /// Number of non-empty entries (`raw_entries + lz01_entries`).
    pub real_entries: usize,
    /// Number of uncompressed raw entries (`flags == 1`).
    pub raw_entries: usize,
    /// Number of verified `0x01234567` LZSS entries (`flags == 0x12345678`).
    pub lz01_entries: usize,
    /// Exact consumed byte length of this archive.
    pub consumed_end: usize,
}

impl ViVfsV1Archive {
    /// Exact consumed byte length of this archive.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Decode the payload of directory slot `index`.
    ///
    /// Returns an empty `Vec` for empty slots, raw bytes for `VI_V1_FLAG_RAW`,
    /// and Okumura-LZSS-decompressed bytes for `VI_V1_FLAG_LZ01`.
    pub fn decode_entry(&self, index: usize) -> Result<Vec<u8>> {
        let ent = self.entries.get(index).ok_or(Error::InvalidField {
            what: "vi_vfs_v1_entry_index",
            value: index as u64,
        })?;
        match ent.flags {
            VI_V1_FLAG_EMPTY => Ok(Vec::new()),
            VI_V1_FLAG_RAW => Ok(ent.payload.clone()),
            VI_V1_FLAG_LZ01 => decode_vi_lz01(&ent.payload),
            other => Err(Error::InvalidField {
                what: "vi_vfs_v1_flags",
                value: u64::from(other),
            }),
        }
    }

    /// Serialize this archive back to its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let cnt = self.entries.len();
        if !(MIN_ENTRIES..=MAX_ENTRIES).contains(&cnt) {
            return Err(Error::InvalidField {
                what: "vi_vfs_v1_entry_count",
                value: cnt as u64,
            });
        }

        let mut out = Vec::with_capacity(self.consumed_end);
        out.extend_from_slice(&(cnt as u32).to_le_bytes());

        for ent in &self.entries {
            out.extend_from_slice(&ent.flags.to_le_bytes());
            out.extend_from_slice(&ent.size.to_le_bytes());
            out.extend_from_slice(&ent.rel_offset.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
        }

        for ent in &self.entries {
            if ent.flags != VI_V1_FLAG_EMPTY {
                out.extend_from_slice(&ent.payload);
                out.extend_from_slice(&ent.trailing_pad);
            }
        }

        Ok(out)
    }
}

/// Parse and strictly validate a `studio.visual-impact-vfs-v1` archive starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<ViVfsV1Archive> {
    if slice.len() < MIN_ARCHIVE_SIZE {
        return Err(Error::Truncated {
            offset: 0,
            needed: MIN_ARCHIVE_SIZE,
            available: slice.len(),
        });
    }

    let cnt = u32_at(slice, 0)? as usize;
    if !(MIN_ENTRIES..=MAX_ENTRIES).contains(&cnt) {
        return Err(Error::InvalidField {
            what: "vi_vfs_v1_count",
            value: cnt as u64,
        });
    }

    let dir_end = 4usize
        .checked_add(cnt.checked_mul(16).ok_or(Error::InvalidField {
            what: "vi_vfs_v1_dir_overflow",
            value: cnt as u64,
        })?)
        .ok_or(Error::InvalidField {
            what: "vi_vfs_v1_dir_overflow",
            value: cnt as u64,
        })?;
    if dir_end >= slice.len() {
        return Err(Error::Truncated {
            offset: 0,
            needed: dir_end + 1,
            available: slice.len(),
        });
    }

    // Pass 1: validate every directory record and lock packing mode (Mode A vs Mode B).
    let mut raw_records: Vec<(u32, u32, u32)> = Vec::with_capacity(cnt);
    let mut non_empty_indices: Vec<usize> = Vec::new();
    let mut mode: Option<ViVfsV1Mode> = None;
    let mut prev_non_empty: Option<(u32, usize, usize)> = None;

    for i in 0..cnt {
        let rec_off = 4 + i * 16;
        let ef = u32_at(slice, rec_off)?;
        let es = u32_at(slice, rec_off + 4)?;
        let eo = u32_at(slice, rec_off + 8)?;
        let ez = u32_at(slice, rec_off + 12)?;

        if ez != 0 || !matches!(ef, VI_V1_FLAG_EMPTY | VI_V1_FLAG_RAW | VI_V1_FLAG_LZ01) {
            return Err(Error::InvalidField {
                what: "vi_vfs_v1_record",
                value: i as u64,
            });
        }

        if ef == VI_V1_FLAG_EMPTY {
            if es != 0 || eo != 0 {
                return Err(Error::InvalidField {
                    what: "vi_vfs_v1_empty_slot",
                    value: i as u64,
                });
            }
            raw_records.push((ef, es, eo));
            continue;
        }

        if es == 0 {
            return Err(Error::InvalidField {
                what: "vi_vfs_v1_zero_size",
                value: i as u64,
            });
        }

        let eo_u = eo as usize;
        let es_u = es as usize;
        if let Some((prev_f, prev_s, prev_o)) = prev_non_empty {
            let base_next = prev_o.checked_add(prev_s).ok_or(Error::InvalidField {
                what: "vi_vfs_v1_offset_overflow",
                value: i as u64,
            })?;
            if prev_f == VI_V1_FLAG_RAW {
                if eo_u != base_next && eo_u != align_up_4(base_next) {
                    return Err(Error::InvalidField {
                        what: "vi_vfs_v1_raw_contiguity",
                        value: i as u64,
                    });
                }
            } else {
                let mode_b_next = align_up_4(base_next.saturating_add(4));
                match mode {
                    None => {
                        if eo_u == base_next || eo_u == align_up_4(base_next) {
                            mode = Some(ViVfsV1Mode::ModeA);
                        } else if eo_u == mode_b_next {
                            mode = Some(ViVfsV1Mode::ModeB);
                        } else {
                            return Err(Error::InvalidField {
                                what: "vi_vfs_v1_lz_contiguity",
                                value: i as u64,
                            });
                        }
                    }
                    Some(ViVfsV1Mode::ModeA) => {
                        if eo_u != base_next && eo_u != align_up_4(base_next) {
                            return Err(Error::InvalidField {
                                what: "vi_vfs_v1_mode_a_contiguity",
                                value: i as u64,
                            });
                        }
                    }
                    Some(ViVfsV1Mode::ModeB) => {
                        if eo_u != mode_b_next {
                            return Err(Error::InvalidField {
                                what: "vi_vfs_v1_mode_b_contiguity",
                                value: i as u64,
                            });
                        }
                    }
                }
            }
        } else if eo_u != dir_end {
            return Err(Error::InvalidField {
                what: "vi_vfs_v1_first_offset",
                value: u64::from(eo),
            });
        }

        raw_records.push((ef, es, eo));
        non_empty_indices.push(i);
        prev_non_empty = Some((ef, es_u, eo_u));
    }

    if non_empty_indices.len() < 2 {
        return Err(Error::InvalidField {
            what: "vi_vfs_v1_too_few_entries",
            value: non_empty_indices.len() as u64,
        });
    }

    let final_mode = mode.unwrap_or(ViVfsV1Mode::ModeA);

    // Build lookup from non-empty slot index -> next non-empty slot's rel_offset.
    let mut next_offset_by_slot = vec![0usize; cnt];
    for w in non_empty_indices.windows(2) {
        next_offset_by_slot[w[0]] = raw_records[w[1]].2 as usize;
    }

    // Pass 2: verify every payload bound, LZ01 magic + decompression, and slice payloads.
    let mut entries = Vec::with_capacity(cnt);
    let mut raw_entries = 0usize;
    let mut lz01_entries = 0usize;
    let mut max_end = dir_end;

    for (i, &(ef, es, eo)) in raw_records.iter().enumerate() {
        if ef == VI_V1_FLAG_EMPTY {
            entries.push(ViVfsV1Entry {
                flags: ef,
                size: es,
                rel_offset: eo,
                payload: Vec::new(),
                trailing_pad: Vec::new(),
            });
            continue;
        }

        let start = eo as usize;
        let disk_sz = (es as usize)
            .checked_add(if final_mode == ViVfsV1Mode::ModeB && ef == VI_V1_FLAG_LZ01 {
                4
            } else {
                0
            })
            .ok_or(Error::InvalidField {
                what: "vi_vfs_v1_disk_size_overflow",
                value: u64::from(es),
            })?;
        let end = start.checked_add(disk_sz).ok_or(Error::InvalidField {
            what: "vi_vfs_v1_entry_end_overflow",
            value: start as u64,
        })?;
        if end > slice.len() {
            return Err(Error::Truncated {
                offset: start,
                needed: disk_sz,
                available: slice.len().saturating_sub(start),
            });
        }

        let payload_slice = &slice[start..end];
        if ef == VI_V1_FLAG_LZ01 {
            if disk_sz < 5 || u32_at(payload_slice, 0)? != VI_LZ01_MAGIC {
                return Err(Error::InvalidField {
                    what: "vi_vfs_v1_lz01_magic",
                    value: start as u64,
                });
            }
            let _ = decode_vi_lz01(payload_slice)?;
            lz01_entries += 1;
        } else {
            raw_entries += 1;
        }

        let next_off = next_offset_by_slot[i];
        let trailing_pad = if next_off > end {
            if next_off > slice.len() || next_off - end > 3 {
                return Err(Error::InvalidField {
                    what: "vi_vfs_v1_pad_gap",
                    value: (next_off - end) as u64,
                });
            }
            slice[end..next_off].to_vec()
        } else {
            Vec::new()
        };

        if end > max_end {
            max_end = end;
        }

        entries.push(ViVfsV1Entry {
            flags: ef,
            size: es,
            rel_offset: eo,
            payload: payload_slice.to_vec(),
            trailing_pad,
        });
    }

    if lz01_entries == 0 {
        return Err(Error::InvalidField {
            what: "vi_vfs_v1_no_lz01_entries",
            value: 0,
        });
    }

    Ok(ViVfsV1Archive {
        mode: final_mode,
        entries,
        real_entries: raw_entries + lz01_entries,
        raw_entries,
        lz01_entries,
        consumed_end: max_end,
    })
}

/// Scan a GBA ROM image for verified 0%-FP `studio.visual-impact-vfs-v1` archives.
pub fn scan_visual_impact_vfs_v1(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let n = rom.len();
    if n < MIN_ARCHIVE_SIZE {
        return Vec::new();
    }

    let mut seen_bases: HashSet<usize> = HashSet::new();
    let mut results: Vec<DetectedFormatExtent> = Vec::new();

    let mut idx = 0usize;
    while idx + 32 <= n {
        if &rom[idx..idx + 4] == VI_V1_FLAG_LZ01_BYTES {
            let s0 = u32_at(rom, idx + 4).unwrap_or(0);
            let o0 = u32_at(rom, idx + 8).unwrap_or(0);
            let z0 = u32_at(rom, idx + 12).unwrap_or(1);
            if z0 == 0 && s0 > 0 && o0 >= 36 {
                let f1 = u32_at(rom, idx + 16).unwrap_or(u32::MAX);
                let o1 = u32_at(rom, idx + 24).unwrap_or(0);
                let z1 = u32_at(rom, idx + 28).unwrap_or(1);
                let next_ok = z1 == 0
                    && matches!(f1, VI_V1_FLAG_EMPTY | VI_V1_FLAG_RAW | VI_V1_FLAG_LZ01)
                    && (f1 == VI_V1_FLAG_EMPTY
                        || o0
                            .checked_add(s0)
                            .and_then(|end0| o1.checked_sub(end0))
                            .is_some_and(|gap| gap <= 7));

                if next_ok {
                    // Walk backwards by 16-byte stride to locate entry 0.
                    let mut cur = idx;
                    while cur >= 16 {
                        let pf = u32_at(rom, cur - 16).unwrap_or(u32::MAX);
                        let ps = u32_at(rom, cur - 12).unwrap_or(0);
                        let po = u32_at(rom, cur - 8).unwrap_or(0);
                        let pz = u32_at(rom, cur - 4).unwrap_or(1);
                        if pz != 0
                            || !matches!(pf, VI_V1_FLAG_EMPTY | VI_V1_FLAG_RAW | VI_V1_FLAG_LZ01)
                        {
                            break;
                        }
                        if pf == VI_V1_FLAG_EMPTY && (ps != 0 || po != 0) {
                            break;
                        }
                        if pf != VI_V1_FLAG_EMPTY && (po < 36 || ps == 0) {
                            break;
                        }
                        cur -= 16;
                    }

                    if cur >= 4 {
                        let base = cur - 4;
                        if seen_bases.insert(base) {
                            if let Ok(arc) = parse(&rom[base..]) {
                                let subkind = match arc.mode {
                                    ViVfsV1Mode::ModeA => "vi_vfs_v1",
                                    ViVfsV1Mode::ModeB => "vi_vfs_v1_b",
                                };
                                results.push(DetectedFormatExtent {
                                    format_id: FORMAT_ID_VISUAL_IMPACT_VFS_V1,
                                    subkind,
                                    offset: base,
                                    size: arc.consumed_end(),
                                });
                            }
                        }
                    }
                }
            }
        }
        idx += 4;
    }

    // Deduplicate overlapping hits (keep largest).
    results.sort_by(|a, b| a.offset.cmp(&b.offset).then_with(|| b.size.cmp(&a.size)));
    let mut dedup: Vec<DetectedFormatExtent> = Vec::with_capacity(results.len());
    for hit in results {
        if let Some(prev) = dedup.last() {
            if hit.offset < prev.offset + prev.size {
                continue;
            }
        }
        dedup.push(hit);
    }
    dedup
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_synthetic_vfs_v1(mode: ViVfsV1Mode) -> Vec<u8> {
        let raw0 = b"VISUAL_IMPACT_V1_RAW_ENTRY_DATA".to_vec(); // 31 bytes (tests align4 pad)
        let plain1 = b"HELLO VISUAL IMPACT OKUMURA LZSS REPEATED REPEATED REPEATED!".to_vec();
        let lz1 = encode_vi_lz01(&plain1);
        let plain2 = vec![0x42u8; 96];
        let lz2 = encode_vi_lz01(&plain2);

        // 4 directory slots: [RAW, EMPTY, LZ01, LZ01]
        let cnt = 4u32;
        let dir_end = 4 + (cnt as usize) * 16;

        let off0 = dir_end;
        let off2 = align_up_4(off0 + raw0.len());
        let off3 = align_up_4(off2 + lz1.len());

        let rec_sz = |lz_blob: &[u8]| -> u32 {
            match mode {
                ViVfsV1Mode::ModeA => lz_blob.len() as u32,
                ViVfsV1Mode::ModeB => (lz_blob.len() - 4) as u32,
            }
        };

        let mut out = Vec::new();
        out.extend_from_slice(&cnt.to_le_bytes());

        // Slot 0: RAW
        out.extend_from_slice(&VI_V1_FLAG_RAW.to_le_bytes());
        out.extend_from_slice(&(raw0.len() as u32).to_le_bytes());
        out.extend_from_slice(&(off0 as u32).to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());

        // Slot 1: EMPTY
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());

        // Slot 2: LZ01
        out.extend_from_slice(&VI_V1_FLAG_LZ01.to_le_bytes());
        out.extend_from_slice(&rec_sz(&lz1).to_le_bytes());
        out.extend_from_slice(&(off2 as u32).to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());

        // Slot 3: LZ01
        out.extend_from_slice(&VI_V1_FLAG_LZ01.to_le_bytes());
        out.extend_from_slice(&rec_sz(&lz2).to_le_bytes());
        out.extend_from_slice(&(off3 as u32).to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());

        assert_eq!(out.len(), off0);
        out.extend_from_slice(&raw0);
        while out.len() < off2 {
            out.push(0x00);
        }
        out.extend_from_slice(&lz1);
        while out.len() < off3 {
            out.push(0x00);
        }
        out.extend_from_slice(&lz2);
        out
    }

    #[test]
    fn lz01_codec_roundtrip_and_errors() {
        let src = b"ABCDABCDABCDABCD01234567890123456789";
        let enc = encode_vi_lz01(src);
        assert_eq!(&enc[0..4], &VI_LZ01_MAGIC.to_le_bytes());
        let dec = decode_vi_lz01(&enc).unwrap();
        assert_eq!(dec, src);

        assert!(decode_vi_lz01(&[0x67, 0x45, 0x23]).is_err());
        assert!(decode_vi_lz01(&[0x00, 0x00, 0x00, 0x00, 0xFF, 0x41]).is_err());
    }

    #[test]
    fn parse_decode_and_roundtrip_mode_a() {
        let raw = build_synthetic_vfs_v1(ViVfsV1Mode::ModeA);
        let arc = parse(&raw).unwrap();
        assert_eq!(arc.mode, ViVfsV1Mode::ModeA);
        assert_eq!(arc.entries.len(), 4);
        assert_eq!(arc.real_entries, 3);
        assert_eq!(arc.raw_entries, 1);
        assert_eq!(arc.lz01_entries, 2);
        assert_eq!(arc.consumed_end(), raw.len());
        assert_eq!(arc.decode_entry(0).unwrap(), b"VISUAL_IMPACT_V1_RAW_ENTRY_DATA");
        assert!(arc.decode_entry(1).unwrap().is_empty());
        assert_eq!(
            arc.decode_entry(2).unwrap(),
            b"HELLO VISUAL IMPACT OKUMURA LZSS REPEATED REPEATED REPEATED!"
        );
        assert_eq!(arc.decode_entry(3).unwrap(), vec![0x42u8; 96]);
        assert_eq!(arc.to_bytes().unwrap(), raw);
    }

    #[test]
    fn parse_decode_and_roundtrip_mode_b() {
        let raw = build_synthetic_vfs_v1(ViVfsV1Mode::ModeB);
        let arc = parse(&raw).unwrap();
        assert_eq!(arc.mode, ViVfsV1Mode::ModeB);
        assert_eq!(arc.real_entries, 3);
        assert_eq!(arc.lz01_entries, 2);
        assert_eq!(arc.consumed_end(), raw.len());
        assert_eq!(arc.decode_entry(3).unwrap(), vec![0x42u8; 96]);
        assert_eq!(arc.to_bytes().unwrap(), raw);
    }

    #[test]
    fn scanner_finds_both_modes_and_rejects_noise() {
        let a = build_synthetic_vfs_v1(ViVfsV1Mode::ModeA);
        let b = build_synthetic_vfs_v1(ViVfsV1Mode::ModeB);
        let mut rom = vec![0xEEu8; 0x2000];
        rom[0x200..0x200 + a.len()].copy_from_slice(&a);
        rom[0x1000..0x1000 + b.len()].copy_from_slice(&b);

        let hits = scan_visual_impact_vfs_v1(&rom);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].format_id, FORMAT_ID_VISUAL_IMPACT_VFS_V1);
        assert_eq!(hits[0].subkind, "vi_vfs_v1");
        assert_eq!(hits[0].offset, 0x200);
        assert_eq!(hits[0].size, a.len());
        assert_eq!(hits[1].subkind, "vi_vfs_v1_b");
        assert_eq!(hits[1].offset, 0x1000);
        assert_eq!(hits[1].size, b.len());

        // Noise / corrupted reserved field rejected
        let mut bad = a.clone();
        bad[16] = 1; // reserved != 0 on slot 0
        assert!(parse(&bad).is_err());
        assert!(scan_visual_impact_vfs_v1(&vec![0xAAu8; 0x1000]).is_empty());
    }
}
