//! `NFP1.1` / `NFP2.0` self-describing virtual-filesystem (VFS) archive parser, symmetric writer,
//! and ROM scanner (`studio.nfp`).
//!
//! Layout (little-endian):
//! - `+0x00..+0x34`: 52-byte NUL-padded ASCII magic banner (`NFP1.1` or `NFP2.0`).
//! - `+0x34`: `file_count` (`u32 LE`).
//! - `+0x38`: `dir_offset` (`u32 LE`, always `0x40`).
//! - `+0x3C`: `data_offset` (`u32 LE`, always `0x40 + file_count * 16`).
//! - `+0x40..+data_offset`: `file_count` × 16-byte entries (`char name[12]` + `u32 rel_offset`),
//!   where `rel_offset` is relative to the start of the archive and monotonically non-decreasing.
//! - `+data_offset..+last_rel_offset`: concatenated member payloads for entries `0..file_count - 1`.

use formatkit_core::{u32_at, Error, Result};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_NFP};

const MAGIC_LEN: usize = 52;
const HEADER_LEN: usize = 0x40;
const ENTRY_LEN: usize = 16;
const NAME_LEN: usize = 12;
const MIN_FILES: usize = 2;
const MAX_FILES: usize = 20_000;

/// Canonical 52-byte magic banner prefix for `NFP1.1` archives.
pub const NFP11_MAGIC_PREFIX: &[u8] = b"NFP1.1 for GAME-BOY ADVANCE (c)NOBODY1997-2001";
/// Canonical 52-byte magic banner prefix for `NFP2.0` archives.
pub const NFP20_MAGIC_PREFIX: &[u8] = b"NFP2.0 (c)NOBORI 1997-2002";

/// Detected NFP archive format revision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NfpVersion {
    /// `NFP1.1` banner.
    V1_1,
    /// `NFP2.0` banner.
    V2_0,
}

impl NfpVersion {
    /// Construct the canonical 52-byte NUL-padded magic banner for this version.
    #[must_use]
    pub fn magic_bytes(self) -> [u8; MAGIC_LEN] {
        let mut out = [0u8; MAGIC_LEN];
        let src = match self {
            Self::V1_1 => NFP11_MAGIC_PREFIX,
            Self::V2_0 => NFP20_MAGIC_PREFIX,
        };
        out[..src.len()].copy_from_slice(src);
        out
    }
}

/// One 16-byte directory entry in an NFP archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NfpEntry {
    /// Raw 12-byte NUL-padded filename slot (ASCII or Shift-JIS), preserved verbatim for
    /// byte-identical repacking.
    pub raw_name: [u8; NAME_LEN],
    /// Decoded filename string (lossy UTF-8 for Shift-JIS entries).
    pub name: String,
    /// Byte offset of the member relative to the start of the NFP archive.
    pub offset: u32,
}

/// Parsed `NFP1.1` / `NFP2.0` VFS archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NfpArchive {
    /// Format revision (`NFP1.1` or `NFP2.0`).
    pub version: NfpVersion,
    /// Exact 52-byte magic banner preserved for byte-identical repacking.
    pub magic: [u8; MAGIC_LEN],
    /// Parsed directory entries.
    pub entries: Vec<NfpEntry>,
    /// Raw concatenated payload region from `data_offset` to `consumed_end`.
    pub data_region: Vec<u8>,
    /// Exact consumed byte length of the bounded archive (`entries.last().offset`).
    pub consumed_end: usize,
}

impl NfpArchive {
    /// Exact consumed byte length of this archive.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Byte offset where the payload region begins (`0x40 + entries.len() * 16`).
    #[must_use]
    pub const fn data_offset(&self) -> usize {
        HEADER_LEN + self.entries.len() * ENTRY_LEN
    }

    /// Return the bounded payload slice for entry `index` (`index + 1 < entries.len()`).
    #[must_use]
    pub fn entry_bytes(&self, index: usize) -> Option<&[u8]> {
        let cur = self.entries.get(index)?;
        let next = self.entries.get(index + 1)?;
        let data_off = self.data_offset();
        let start = (cur.offset as usize).checked_sub(data_off)?;
        let end = (next.offset as usize).checked_sub(data_off)?;
        self.data_region.get(start..end)
    }

    /// Serialize this archive back into its exact byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let count = self.entries.len();
        if count < MIN_FILES {
            return Err(Error::InvalidField { what: "NFP archive requires at least 2 entries", value: 0 });
        }
        let dir_offset = HEADER_LEN as u32;
        let data_offset = (HEADER_LEN + count * ENTRY_LEN) as u32;

        let mut out = Vec::with_capacity(self.consumed_end);
        out.extend_from_slice(&self.magic);
        out.extend_from_slice(&(count as u32).to_le_bytes());
        out.extend_from_slice(&dir_offset.to_le_bytes());
        out.extend_from_slice(&data_offset.to_le_bytes());

        for entry in &self.entries {
            out.extend_from_slice(&entry.raw_name);
            out.extend_from_slice(&entry.offset.to_le_bytes());
        }
        out.extend_from_slice(&self.data_region);
        Ok(out)
    }
}

fn detect_version(magic: &[u8; MAGIC_LEN]) -> Option<NfpVersion> {
    if magic.starts_with(NFP11_MAGIC_PREFIX)
        && magic[NFP11_MAGIC_PREFIX.len()..].iter().all(|&b| b == 0)
    {
        Some(NfpVersion::V1_1)
    } else if magic.starts_with(NFP20_MAGIC_PREFIX)
        && magic[NFP20_MAGIC_PREFIX.len()..].iter().all(|&b| b == 0)
    {
        Some(NfpVersion::V2_0)
    } else {
        None
    }
}

fn parse_entry_name(slot: &[u8]) -> Option<([u8; NAME_LEN], String)> {
    if slot.len() != NAME_LEN {
        return None;
    }
    let nul_pos = slot.iter().position(|&b| b == 0).unwrap_or(NAME_LEN);
    if nul_pos == 0 {
        return None;
    }
    // Disallow ASCII control bytes (< 0x20) or DEL (0x7F), while permitting Shift-JIS bytes (>= 0x80).
    if !slot[..nul_pos].iter().all(|&b| b >= 0x20 && b != 0x7F) {
        return None;
    }
    if !slot[nul_pos..].iter().all(|&b| b == 0) {
        return None;
    }
    let mut raw = [0u8; NAME_LEN];
    raw.copy_from_slice(slot);
    let name = String::from_utf8_lossy(&slot[..nul_pos]).into_owned();
    Some((raw, name))
}

/// Parse an `NFP1.1` / `NFP2.0` VFS archive starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<NfpArchive> {
    if slice.len() < HEADER_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: HEADER_LEN,
            available: slice.len(),
        });
    }

    let mut magic = [0u8; MAGIC_LEN];
    magic.copy_from_slice(&slice[..MAGIC_LEN]);
    let version = detect_version(&magic).ok_or(Error::InvalidField { what: "unrecognized NFP magic banner", value: 0 })?;

    let file_count = u32_at(slice, 52)? as usize;
    let dir_offset = u32_at(slice, 56)? as usize;
    let data_offset = u32_at(slice, 60)? as usize;

    if !(MIN_FILES..=MAX_FILES).contains(&file_count) {
        return Err(Error::InvalidField { what: "invalid header", value: 52 });
    }
    if dir_offset != HEADER_LEN {
        return Err(Error::InvalidField { what: "invalid header", value: 56 });
    }
    let expected_data_off = HEADER_LEN
        .checked_add(
            file_count
                .checked_mul(ENTRY_LEN)
                .ok_or(Error::InvalidField { what: "NFP directory size overflow", value: 52 })?,
        )
        .ok_or(Error::InvalidField { what: "NFP data_offset overflow", value: 52 })?;
    if data_offset != expected_data_off {
        return Err(Error::InvalidField {
            what: "NFP data_offset mismatch",
            value: data_offset as u64,
        });
    }
    if data_offset > slice.len() {
        return Err(Error::Truncated {
            offset: 0,
            needed: data_offset,
            available: slice.len(),
        });
    }

    let mut entries = Vec::with_capacity(file_count);
    let mut prev_offset = data_offset as u32;
    for i in 0..file_count {
        let pos = HEADER_LEN + i * ENTRY_LEN;
        let (raw_name, name) = parse_entry_name(&slice[pos..pos + NAME_LEN]).ok_or(
            Error::InvalidField { what: "invalid header", value: pos as u64 }
        )?;
        let offset = u32_at(slice, pos + NAME_LEN)?;
        if i == 0 && offset != data_offset as u32 {
            return Err(Error::InvalidField { what: "invalid header", value: (pos + NAME_LEN) as u64 });
        }
        if offset < prev_offset || (offset as usize) > slice.len() {
            return Err(Error::InvalidField { what: "invalid header", value: (pos + NAME_LEN) as u64 });
        }
        prev_offset = offset;
        entries.push(NfpEntry {
            raw_name,
            name,
            offset,
        });
    }

    let consumed_end = prev_offset as usize;
    if consumed_end <= data_offset {
        return Err(Error::InvalidField { what: "NFP archive contains zero bounded payload bytes", value: 0 });
    }

    let data_region = slice[data_offset..consumed_end].to_vec();
    Ok(NfpArchive {
        version,
        magic,
        entries,
        data_region,
        consumed_end,
    })
}

/// Scan a GBA ROM image for verified `NFP1.1` / `NFP2.0` VFS archives.
pub fn scan_nfp(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut out = Vec::new();
    let mut off = 0usize;
    while off + HEADER_LEN <= rom.len() {
        let is_candidate = rom[off..].starts_with(b"NFP1.1") || rom[off..].starts_with(b"NFP2.0");
        if is_candidate {
            if let Ok(arch) = parse(&rom[off..]) {
                let size = arch.consumed_end();
                let subkind = match arch.version {
                    NfpVersion::V1_1 => "nfp_v11",
                    NfpVersion::V2_0 => "nfp_v20",
                };
                out.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_NFP,
                    subkind,
                    offset: off,
                    size,
                });
                off = align_up_4(off.saturating_add(size));
                continue;
            }
        }
        off += 4;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_synthetic_nfp(version: NfpVersion) -> Vec<u8> {
        let data_off = (HEADER_LEN + 3 * ENTRY_LEN) as u32;
        let p0 = b"HELLO_NFP_PAYLOAD_00000000000000";
        let p1 = b"SECOND_MEMBER_DATA_1234567890123";
        let mut data_region = Vec::new();
        data_region.extend_from_slice(p0);
        data_region.extend_from_slice(p1);
        fn make_entry(name: &str, offset: u32) -> NfpEntry {
            let mut raw_name = [0u8; NAME_LEN];
            let nb = name.as_bytes();
            raw_name[..nb.len().min(NAME_LEN)].copy_from_slice(&nb[..nb.len().min(NAME_LEN)]);
            NfpEntry {
                raw_name,
                name: name.into(),
                offset,
            }
        }
        let arch = NfpArchive {
            version,
            magic: version.magic_bytes(),
            entries: vec![
                make_entry("FILE0.BIN", data_off),
                make_entry("TWELVECH.DAT", data_off + p0.len() as u32),
                make_entry("LAST.BIN", data_off + (p0.len() + p1.len()) as u32),
            ],
            consumed_end: data_off as usize + data_region.len(),
            data_region,
        };
        arch.to_bytes().expect("pack synthetic nfp")
    }

    #[test]
    fn roundtrips_nfp11_and_nfp20() {
        for ver in [NfpVersion::V1_1, NfpVersion::V2_0] {
            let raw = build_synthetic_nfp(ver);
            let parsed = parse(&raw).expect("parse synthetic nfp");
            assert_eq!(parsed.version, ver);
            assert_eq!(parsed.entries.len(), 3);
            assert_eq!(parsed.entries[1].name, "TWELVECH.DAT");
            assert_eq!(
                parsed.entry_bytes(0),
                Some(&b"HELLO_NFP_PAYLOAD_00000000000000"[..])
            );
            assert_eq!(
                parsed.entry_bytes(1),
                Some(&b"SECOND_MEMBER_DATA_1234567890123"[..])
            );
            assert_eq!(parsed.to_bytes().expect("repack"), raw);
        }
    }

    #[test]
    fn rejects_truncated_and_corrupted_inputs() {
        assert!(parse(&[]).is_err());
        assert!(parse(&[0u8; 63]).is_err());
        let mut raw = build_synthetic_nfp(NfpVersion::V2_0);
        // Truncate payload
        assert!(parse(&raw[..raw.len() - 1]).is_err());
        // Corrupt dir_offset
        raw[56] = 0x50;
        assert!(parse(&raw).is_err());
    }
}
