//! Morgen Studios / Kiddinx Sectioned ROM VFS parser, validator, symmetric writer,
//! and 0%-FP ROM scanner (`studio.morgen-vfs`).
//!
//! ## Ghidra Verification
//! Verified from retail Morgen Studios / Kiddinx GBA decompilations:
//! - *Bibi & Tina* (`BUXD-r1-84de...`): `FUN_08117930(vfs_obj, DAT_080e582c)` mounts the VFS
//!   at `DAT_080e582c = 0x081438A4` (14 sections, 12 non-zero, 11.72 MiB).
//! - *Die Wilden Kerle* (`BWUD-r0-99ff...`): `FUN_08125688(vfs_obj, DAT_080005cc)` mounts the
//!   VFS at `DAT_080005cc = 0x0814F194` (14 sections, 14 non-zero, 10.59 MiB).
//! - *Bibi Blocksberg 2* (`BBXD-r0-266a...`): `FUN_080d0f8c(vfs_obj, DAT_080005dc)` mounts the
//!   VFS at `DAT_080005dc = 0x080EFC48` (13 sections, 13 non-zero, 8.34 MiB).
//!
//! ## Binary Layout (little-endian, 4-byte aligned at `base`)
//! - `N` contiguous 8-byte `(section_id: u32, section_offset: u32)` records (`5 <= N <= 64`):
//!   - For every `k in 0..N`: `section_id == k`.
//!   - `section_offset[0] == 8 * N` (section 0 immediately follows the header table).
//!   - For `k in 1..N`: `section_offset[k]` is either `0` (empty/unused section) or
//!     4-byte aligned, monotonically non-decreasing (`>= prev_non_zero`), and `<= slice.len()`.
//!   - At least `4` non-zero sections and at least `3` strictly increasing offset transitions.
//! - Section payloads span `8 * N .. consumed_end`, where `consumed_end = max(section_offset)`.

use formatkit_core::{u32_at, Error, Result};

use super::{DetectedFormatExtent, FORMAT_ID_MORGEN_VFS};

/// Size of one `(section_id, section_offset)` record in bytes.
pub const SECTION_RECORD_SIZE: usize = 8;
/// Minimum number of section records in a valid VFS table.
pub const MIN_SECTIONS: usize = 5;
/// Maximum number of section records in a valid VFS table.
pub const MAX_SECTIONS: usize = 64;
/// Minimum number of non-zero section offsets required.
pub const MIN_NON_ZERO_SECTIONS: usize = 4;
/// Minimum total VFS byte size emitted by the ROM scanner (`64 KiB`).
pub const MIN_SCAN_VFS_BYTES: usize = 65_536;

/// One parsed 8-byte section descriptor inside a [`MorgenVfs`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MorgenVfsSection {
    /// Sequential 0-based section identifier (`0..N`).
    pub id: u32,
    /// Byte offset from VFS start (`0` if the section is empty/unused).
    pub offset: u32,
}

/// Parsed Morgen Studios / Kiddinx sectioned ROM VFS (`studio.morgen-vfs`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MorgenVfs {
    /// Parsed `(id, offset)` section descriptors.
    pub sections: Vec<MorgenVfsSection>,
    /// Raw verbatim VFS bytes (`0..consumed_end`) for byte-identical repacking.
    pub raw: Vec<u8>,
    /// Exact consumed byte length (`max(section.offset)`).
    pub consumed_end: usize,
}

impl MorgenVfs {
    /// Exact consumed byte length of this VFS archive.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Borrow the raw payload bytes between non-zero section `index` and the next non-zero section.
    #[must_use]
    pub fn section_bytes(&self, index: usize) -> Option<&[u8]> {
        let sec = self.sections.get(index)?;
        if sec.offset == 0 {
            return Some(&[]);
        }
        let start = sec.offset as usize;
        let end = self.sections[index + 1..]
            .iter()
            .find(|s| s.offset != 0)
            .map_or(self.consumed_end, |s| s.offset as usize);
        if end < start {
            return None;
        }
        self.raw.get(start..end)
    }

    /// Serialize this VFS archive back to its exact original bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

fn validate_at(slice: &[u8], min_payload_bytes: usize) -> Option<(Vec<MorgenVfsSection>, usize)> {
    if slice.len() < MIN_SECTIONS * SECTION_RECORD_SIZE {
        return None;
    }

    let id0 = u32_at(slice, 0).ok()?;
    let off0 = u32_at(slice, 4).ok()? as usize;
    if id0 != 0
        || !(MIN_SECTIONS * SECTION_RECORD_SIZE..=MAX_SECTIONS * SECTION_RECORD_SIZE)
            .contains(&off0)
        || !off0.is_multiple_of(SECTION_RECORD_SIZE)
        || off0 > slice.len()
    {
        return None;
    }

    let count = off0 / SECTION_RECORD_SIZE;
    let mut sections = Vec::with_capacity(count);
    let mut prev_nz = off0;
    let mut non_zero = 0usize;
    let mut strict_inc = 0usize;

    for k in 0..count {
        let rec_off = k * SECTION_RECORD_SIZE;
        let id = u32_at(slice, rec_off).ok()?;
        let off = u32_at(slice, rec_off + 4).ok()?;
        if id as usize != k {
            return None;
        }
        if off != 0 {
            let off_u = off as usize;
            if !off_u.is_multiple_of(4) || off_u < prev_nz || off_u > slice.len() {
                return None;
            }
            if non_zero > 0 && off_u > prev_nz {
                strict_inc += 1;
            }
            prev_nz = off_u;
            non_zero += 1;
        }
        sections.push(MorgenVfsSection { id, offset: off });
    }

    if non_zero < MIN_NON_ZERO_SECTIONS || strict_inc < 3 {
        return None;
    }
    if prev_nz.saturating_sub(off0) < min_payload_bytes {
        return None;
    }

    Some((sections, prev_nz))
}

/// Parse and validate a Morgen Studios / Kiddinx sectioned ROM VFS at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<MorgenVfs> {
    let (sections, consumed_end) = validate_at(slice, 16).ok_or(Error::InvalidField {
        what: "studio.morgen-vfs section table",
        value: slice.len() as u64,
    })?;
    Ok(MorgenVfs {
        sections,
        raw: slice[..consumed_end].to_vec(),
        consumed_end,
    })
}

/// Validate a Morgen Studios / Kiddinx sectioned ROM VFS slice.
pub fn validate(slice: &[u8]) -> Result<()> {
    let _ = parse(slice)?;
    Ok(())
}

/// Scan a GBA ROM for Morgen Studios / Kiddinx sectioned ROM VFS archives (`0%` FP).
#[must_use]
pub fn scan_morgen_vfs(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    let min_len = MIN_SECTIONS * SECTION_RECORD_SIZE;
    if rom.len() < min_len {
        return found;
    }

    let mut off = 0usize;
    while off + min_len <= rom.len() {
        // Fast prefilter: id0 == 0, id1 == 1, id2 == 2, off0 in 40..=512 (multiple of 8).
        let id0 = u32::from_le_bytes([rom[off], rom[off + 1], rom[off + 2], rom[off + 3]]);
        if id0 == 0 {
            let off0 =
                u32::from_le_bytes([rom[off + 4], rom[off + 5], rom[off + 6], rom[off + 7]])
                    as usize;
            let id1 =
                u32::from_le_bytes([rom[off + 8], rom[off + 9], rom[off + 10], rom[off + 11]]);
            if id1 == 1
                && (MIN_SECTIONS * SECTION_RECORD_SIZE..=MAX_SECTIONS * SECTION_RECORD_SIZE)
                    .contains(&off0)
                && off0.is_multiple_of(SECTION_RECORD_SIZE)
            {
                if let Some((_sections, consumed_end)) =
                    validate_at(&rom[off..], MIN_SCAN_VFS_BYTES)
                {
                    found.push(DetectedFormatExtent {
                        format_id: FORMAT_ID_MORGEN_VFS,
                        subkind: "morgen-vfs",
                        offset: off,
                        size: consumed_end,
                    });
                    off = (off + consumed_end + 3) & !3;
                    continue;
                }
            }
        }
        off += 4;
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_synthetic_vfs(num_sections: usize, section_size: usize, empty_idx: Option<usize>) -> Vec<u8> {
        let table_bytes = num_sections * SECTION_RECORD_SIZE;
        let mut out = Vec::new();
        let mut cursor = table_bytes;
        for k in 0..num_sections {
            out.extend_from_slice(&(k as u32).to_le_bytes());
            if empty_idx == Some(k) {
                out.extend_from_slice(&0u32.to_le_bytes());
            } else {
                out.extend_from_slice(&(cursor as u32).to_le_bytes());
                if k + 1 < num_sections {
                    cursor += section_size;
                }
            }
        }
        while out.len() < cursor {
            let b = ((out.len() * 31) ^ 0x5A) as u8;
            out.push(b);
        }
        out
    }

    #[test]
    fn synthetic_roundtrip_and_empty_section() {
        let blob = build_synthetic_vfs(10, 64, Some(7));
        let vfs = parse(&blob).expect("parse synthetic Morgen VFS");
        assert_eq!(vfs.sections.len(), 10);
        assert_eq!(vfs.consumed_end(), blob.len());
        assert_eq!(vfs.section_bytes(7), Some(&[][..]));
        assert_eq!(vfs.section_bytes(0).map(<[u8]>::len), Some(64));
        assert_eq!(vfs.to_bytes().expect("to_bytes"), blob);
    }

    #[test]
    fn scanner_detects_full_size_vfs_and_rejects_corrupt() {
        let vfs_blob = build_synthetic_vfs(14, 8192, Some(10));
        let mut rom = vec![0xFFu8; 0x200];
        rom.extend_from_slice(&vfs_blob);
        rom.extend_from_slice(&[0xFFu8; 0x200]);

        let hits = scan_morgen_vfs(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, 0x200);
        assert_eq!(hits[0].size, vfs_blob.len());
        assert_eq!(hits[0].format_id, FORMAT_ID_MORGEN_VFS);

        // Corrupt id2 -> must reject
        let mut bad = rom;
        bad[0x200 + 16] = 99;
        assert!(scan_morgen_vfs(&bad).is_empty());
    }
}
