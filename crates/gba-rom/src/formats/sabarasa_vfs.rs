//! `SABAfs!!` virtual-filesystem (VFS) archive parser, symmetric writer, and ROM scanner
//! (`studio.sabarasa-vfs`).
//!
//! Layout (little-endian):
//! - `+0x00..+0x08`: 8-byte ASCII magic (`SABAfs!!`).
//! - `+0x08..+0x0A`: `version` (`u16 LE`).
//! - `+0x0A..+0x0C`: `file_count` (`u16 LE`).
//! - `+0x0C..+0x10`: `dir_offset` (`u32 LE`, relative to archive start, `>= 0x14`, 4-byte aligned).
//! - `+0x10..+0x14`: `total_size` (`u32 LE`, exact byte length of the archive).
//! - `+0x14..+dir_offset`: concatenated file payload region.
//! - `+dir_offset..+string_table_offset`: `file_count` × 12-byte entries
//!   (`u32 name_offset`, `u32 size`, `u32 data_offset`), all relative to archive start.
//! - `+string_table_offset..+total_size`: NUL-terminated printable ASCII filename string table.

use formatkit_core::{u16_at, u32_at, Error, Result};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_SABARASA_VFS};
use crate::HEADER_SIZE;

/// 8-byte magic banner at the start of a `SABAfs!!` VFS archive.
pub const SABARASA_VFS_MAGIC: &[u8; 8] = b"SABAfs!!";

const HEADER_LEN: usize = 0x14;
const ENTRY_LEN: usize = 12;
const MIN_SCAN_FILES: usize = 64;

/// One 12-byte directory entry in a `SABAfs!!` VFS archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SabarasaVfsEntry {
    /// Byte offset of the NUL-terminated filename relative to the start of the archive.
    pub name_offset: u32,
    /// Byte length of the file payload.
    pub size: u32,
    /// Byte offset of the file payload relative to the start of the archive.
    pub data_offset: u32,
    /// Decoded printable ASCII filename.
    pub name: String,
}

/// Parsed `SABAfs!!` VFS archive with exact binary round-trip state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SabarasaVfsArchive {
    /// Archive format version word (`+0x08`).
    pub version: u16,
    /// Parsed 12-byte directory entries.
    pub entries: Vec<SabarasaVfsEntry>,
    /// Raw concatenated payload region from `+0x14` to `+dir_offset`.
    pub data_region: Vec<u8>,
    /// Raw NUL-terminated filename string table from `+string_table_offset` to `+total_size`.
    pub string_table: Vec<u8>,
    /// Exact consumed byte length of the archive (`total_size`).
    pub consumed_end: usize,
}

impl SabarasaVfsArchive {
    /// Exact consumed byte length of this archive.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Byte offset where the 12-byte directory table begins (`0x14 + data_region.len()`).
    #[must_use]
    pub const fn dir_offset(&self) -> usize {
        HEADER_LEN + self.data_region.len()
    }

    /// Byte offset where the string table begins (`dir_offset + entries.len() * 12`).
    #[must_use]
    pub const fn string_table_offset(&self) -> usize {
        self.dir_offset() + self.entries.len() * ENTRY_LEN
    }

    /// Return the bounded payload slice for entry `index`.
    #[must_use]
    pub fn entry_bytes(&self, index: usize) -> Option<&[u8]> {
        let entry = self.entries.get(index)?;
        let start = (entry.data_offset as usize).checked_sub(HEADER_LEN)?;
        let end = start.checked_add(entry.size as usize)?;
        self.data_region.get(start..end)
    }

    /// Serialize this archive back into its exact binary representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let file_count = u16::try_from(self.entries.len()).map_err(|_| Error::InvalidField {
            what: "SABAfs!! file_count exceeds u16::MAX",
            value: self.entries.len() as u64,
        })?;
        if file_count == 0 {
            return Err(Error::InvalidField {
                what: "SABAfs!! archive requires at least 1 entry",
                value: 0,
            });
        }
        let dir_offset = self.dir_offset();
        let dir_offset_u32 = u32::try_from(dir_offset).map_err(|_| Error::InvalidField {
            what: "SABAfs!! dir_offset exceeds u32::MAX",
            value: dir_offset as u64,
        })?;
        let total_size = self.string_table_offset().checked_add(self.string_table.len()).ok_or(
            Error::InvalidField {
                what: "SABAfs!! total_size overflow",
                value: 0,
            },
        )?;
        let total_size_u32 = u32::try_from(total_size).map_err(|_| Error::InvalidField {
            what: "SABAfs!! total_size exceeds u32::MAX",
            value: total_size as u64,
        })?;

        let mut out = Vec::with_capacity(total_size);
        out.extend_from_slice(SABARASA_VFS_MAGIC);
        out.extend_from_slice(&self.version.to_le_bytes());
        out.extend_from_slice(&file_count.to_le_bytes());
        out.extend_from_slice(&dir_offset_u32.to_le_bytes());
        out.extend_from_slice(&total_size_u32.to_le_bytes());
        out.extend_from_slice(&self.data_region);

        for entry in &self.entries {
            out.extend_from_slice(&entry.name_offset.to_le_bytes());
            out.extend_from_slice(&entry.size.to_le_bytes());
            out.extend_from_slice(&entry.data_offset.to_le_bytes());
        }

        out.extend_from_slice(&self.string_table);
        Ok(out)
    }
}

/// Fast, panic-free structural detector for `studio.sabarasa-vfs` archives.
pub fn detect(data: &[u8]) -> bool {
    parse(data).is_ok()
}

/// Parse a `SABAfs!!` VFS archive from the start of `data`.
pub fn parse(data: &[u8]) -> Result<SabarasaVfsArchive> {
    if data.len() < HEADER_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: HEADER_LEN,
            available: data.len(),
        });
    }
    if &data[..8] != SABARASA_VFS_MAGIC {
        let found = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
        return Err(Error::BadMagic {
            offset: 0,
            expected: u32::from_be_bytes(*b"SABA"),
            found,
        });
    }

    let version = u16_at(data, 0x08)?;
    let file_count = u16_at(data, 0x0A)? as usize;
    let dir_offset = u32_at(data, 0x0C)? as usize;
    let total_size = u32_at(data, 0x10)? as usize;

    if file_count == 0 {
        return Err(Error::InvalidField {
            what: "SABAfs!! file_count must be >= 1",
            value: 0,
        });
    }
    if dir_offset < HEADER_LEN || !dir_offset.is_multiple_of(4) {
        return Err(Error::InvalidField {
            what: "SABAfs!! dir_offset invalid",
            value: dir_offset as u64,
        });
    }
    let dir_bytes = file_count.checked_mul(ENTRY_LEN).ok_or(Error::InvalidField {
        what: "SABAfs!! directory size overflow",
        value: file_count as u64,
    })?;
    let string_table_offset = dir_offset.checked_add(dir_bytes).ok_or(Error::InvalidField {
        what: "SABAfs!! string_table_offset overflow",
        value: dir_offset as u64,
    })?;
    if total_size <= string_table_offset || total_size > data.len() {
        return Err(Error::InvalidField {
            what: "SABAfs!! total_size out of bounds",
            value: total_size as u64,
        });
    }

    let mut entries = Vec::with_capacity(file_count);
    let mut prev_name_off: Option<usize> = None;

    for idx in 0..file_count {
        let rec_off = dir_offset + idx * ENTRY_LEN;
        let name_offset = u32_at(data, rec_off)?;
        let size = u32_at(data, rec_off + 4)?;
        let data_offset = u32_at(data, rec_off + 8)?;

        let name_off_usize = name_offset as usize;
        if name_off_usize < string_table_offset || name_off_usize >= total_size {
            return Err(Error::InvalidField {
                what: "SABAfs!! entry name_offset out of string table",
                value: u64::from(name_offset),
            });
        }
        if let Some(prev) = prev_name_off {
            if name_off_usize <= prev {
                return Err(Error::InvalidField {
                    what: "SABAfs!! entry name_offset not strictly monotonic",
                    value: u64::from(name_offset),
                });
            }
        }
        prev_name_off = Some(name_off_usize);

        let str_slice = &data[name_off_usize..total_size];
        let Some(nul_rel) = str_slice.iter().position(|&b| b == 0) else {
            return Err(Error::InvalidField {
                what: "SABAfs!! unterminated filename",
                value: u64::from(name_offset),
            });
        };
        if nul_rel == 0 {
            return Err(Error::InvalidField {
                what: "SABAfs!! empty filename",
                value: u64::from(name_offset),
            });
        }
        let raw_name = &str_slice[..nul_rel];
        if !raw_name.iter().all(|&b| (0x20..=0x7E).contains(&b)) {
            return Err(Error::InvalidField {
                what: "SABAfs!! non-printable ASCII filename",
                value: u64::from(name_offset),
            });
        }

        let data_off_usize = data_offset as usize;
        let data_end = data_off_usize
            .checked_add(size as usize)
            .ok_or(Error::InvalidField {
                what: "SABAfs!! entry data extent overflow",
                value: u64::from(data_offset),
            })?;
        if data_off_usize < HEADER_LEN || data_end > dir_offset {
            return Err(Error::InvalidField {
                what: "SABAfs!! entry data extent out of bounds",
                value: u64::from(data_offset),
            });
        }

        let name = String::from_utf8_lossy(raw_name).into_owned();
        entries.push(SabarasaVfsEntry {
            name_offset,
            size,
            data_offset,
            name,
        });
    }

    Ok(SabarasaVfsArchive {
        version,
        entries,
        data_region: data[HEADER_LEN..dir_offset].to_vec(),
        string_table: data[string_table_offset..total_size].to_vec(),
        consumed_end: total_size,
    })
}

/// Scan a GBA ROM image for verified `studio.sabarasa-vfs` archives.
pub fn scan_sabarasa_vfs(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    let mut offset = HEADER_SIZE;
    while offset + HEADER_LEN <= rom.len() {
        if rom[offset..offset + 8] == *SABARASA_VFS_MAGIC {
            if let Ok(archive) = parse(&rom[offset..]) {
                if archive.entries.len() >= MIN_SCAN_FILES {
                    let size = archive.consumed_end();
                    found.push(DetectedFormatExtent {
                        format_id: FORMAT_ID_SABARASA_VFS,
                        subkind: "sabafs",
                        offset,
                        size,
                    });
                    offset = offset.saturating_add(align_up_4(size).max(4));
                    continue;
                }
            }
        }
        offset += 4;
    }
    found
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn make_valid_sabarasa_vfs(file_count: usize) -> Vec<u8> {
        let mut data_region = Vec::new();
        let mut string_table = Vec::new();
        let mut raw_entries = Vec::with_capacity(file_count);

        for i in 0..file_count {
            let payload = format!("payload_{i:04}").into_bytes();
            let data_off = HEADER_LEN + data_region.len();
            data_region.extend_from_slice(&payload);
            while data_region.len() % 4 != 0 {
                data_region.push(0);
            }
            let name = format!("/dir/file_{i:04}.bin");
            let name_rel = string_table.len();
            string_table.extend_from_slice(name.as_bytes());
            string_table.push(0);
            while string_table.len() % 4 != 0 {
                string_table.push(0);
            }
            raw_entries.push((name_rel, payload.len() as u32, data_off as u32, name));
        }

        let dir_offset = HEADER_LEN + data_region.len();
        let str_table_off = dir_offset + file_count * ENTRY_LEN;
        let entries = raw_entries
            .into_iter()
            .map(|(name_rel, size, data_offset, name)| SabarasaVfsEntry {
                name_offset: (str_table_off + name_rel) as u32,
                size,
                data_offset,
                name,
            })
            .collect();
        let consumed_end = str_table_off + string_table.len();

        SabarasaVfsArchive {
            version: 3,
            entries,
            data_region,
            string_table,
            consumed_end,
        }
        .to_bytes()
        .unwrap()
    }

    #[test]
    fn roundtrip_and_extract() {
        let raw = make_valid_sabarasa_vfs(4);
        assert!(detect(&raw));
        let parsed = parse(&raw).unwrap();
        assert_eq!(parsed.version, 3);
        assert_eq!(parsed.entries.len(), 4);
        assert_eq!(parsed.consumed_end(), raw.len());
        assert_eq!(parsed.entries[0].name, "/dir/file_0000.bin");
        assert_eq!(parsed.entry_bytes(0), Some(b"payload_0000".as_slice()));
        assert_eq!(parsed.entry_bytes(3), Some(b"payload_0003".as_slice()));
        assert_eq!(parsed.to_bytes().unwrap(), raw);
    }

    #[test]
    fn scanner_enforces_min_files() {
        let mut rom = vec![0u8; 0x8000];
        let small = make_valid_sabarasa_vfs(8);
        rom[0x200..0x200 + small.len()].copy_from_slice(&small);
        assert!(scan_sabarasa_vfs(&rom).is_empty());

        let big = make_valid_sabarasa_vfs(64);
        rom[0x1000..0x1000 + big.len()].copy_from_slice(&big);
        let hits = scan_sabarasa_vfs(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, 0x1000);
        assert_eq!(hits[0].size, big.len());
        assert_eq!(hits[0].format_id, FORMAT_ID_SABARASA_VFS);
    }

    #[test]
    fn rejects_untrusted_malformed_inputs() {
        assert!(parse(&[]).is_err());
        assert!(parse(b"SABAfs!!").is_err());

        let mut bad = make_valid_sabarasa_vfs(2);
        // Zero file_count
        bad[0x0A..0x0C].copy_from_slice(&0u16.to_le_bytes());
        assert!(parse(&bad).is_err());

        // Out-of-bounds total_size
        let mut bad2 = make_valid_sabarasa_vfs(2);
        bad2[0x10..0x14].copy_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
        assert!(parse(&bad2).is_err());

        // Non-ASCII filename byte
        let mut bad3 = make_valid_sabarasa_vfs(2);
        let last = bad3.len() - 8;
        bad3[last] = 0xFF;
        assert!(parse(&bad3).is_err());
    }
}
