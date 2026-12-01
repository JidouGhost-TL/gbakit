//! Konami KCE named virtual-filesystem (VFS) archive parser, symmetric writer, and ROM scanner
//! (`studio.konami-kce-cardbank`).
//!
//! Layout (little-endian):
//! - `+0x00`: `entry_count` (`u32 LE`)
//! - `+0x04`: `names_offset` (`u32 LE`, always `0x14`)
//! - `+0x08`: `offsets_table_offset` (`u32 LE`, `0x14 + entry_count * name_stride`)
//! - `+0x0C`: `sizes_table_offset` (`u32 LE`, `offsets_table_offset + entry_count * 4`)
//! - `+0x10`: `data_offset` (`u32 LE`, `sizes_table_offset + entry_count * 4`)
//! - `+0x14`: `entry_count` fixed-stride (`16`/`20`/`24`/`32`/`48`/`64` B) NUL-padded ASCII names
//! - `+offsets_table_offset`: `entry_count × u32 LE` data offsets relative to `data_offset`
//! - `+sizes_table_offset`: `entry_count × u32 LE` entry byte lengths
//! - `+data_offset..`: concatenated member payloads.

use formatkit_core::{u32_at, Error, Result};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_KONAMI_KCE_CARDBANK};

const HEADER_LEN: usize = 0x14;
const MIN_ENTRIES: usize = 2;
const MAX_ENTRIES: usize = 20_000;
const VALID_NAME_STRIDES: [usize; 6] = [16, 20, 24, 32, 48, 64];

/// One member entry inside a Konami KCE named VFS archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KonamiVfsEntry {
    /// Decoded ASCII filename (e.g. `deck/foo.ydc`).
    pub name: String,
    /// Relative byte offset inside the data region (`data_offset + offset`).
    pub offset: u32,
    /// Byte length of this member's payload.
    pub size: u32,
}

/// Parsed Konami KCE named VFS archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KonamiVfsArchive {
    /// Fixed filename slot width in bytes (`16`, `20`, `24`, `32`, `48`, or `64`).
    pub name_stride: usize,
    /// Parsed directory entries.
    pub entries: Vec<KonamiVfsEntry>,
    /// Raw concatenated payload region from `data_offset` to `consumed_end`, preserved verbatim
    /// for exact byte-identical repacking.
    pub data_region: Vec<u8>,
    /// Exact consumed byte length of the archive.
    pub consumed_end: usize,
}

impl KonamiVfsArchive {
    /// Exact consumed byte length of this archive.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Return the payload slice for entry `index`.
    #[must_use]
    pub fn entry_bytes(&self, index: usize) -> Option<&[u8]> {
        let e = self.entries.get(index)?;
        let start = e.offset as usize;
        let end = start.checked_add(e.size as usize)?;
        self.data_region.get(start..end)
    }

    /// Serialize this archive back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let count = self.entries.len();
        let names_off = HEADER_LEN as u32;
        let offsets_off = (HEADER_LEN + count * self.name_stride) as u32;
        let sizes_off = offsets_off + (count * 4) as u32;
        let data_off = sizes_off + (count * 4) as u32;

        let mut out = Vec::with_capacity(self.consumed_end);
        out.extend_from_slice(&(count as u32).to_le_bytes());
        out.extend_from_slice(&names_off.to_le_bytes());
        out.extend_from_slice(&offsets_off.to_le_bytes());
        out.extend_from_slice(&sizes_off.to_le_bytes());
        out.extend_from_slice(&data_off.to_le_bytes());

        for entry in &self.entries {
            let mut slot = vec![0u8; self.name_stride];
            let nb = entry.name.as_bytes();
            let copy_len = nb.len().min(self.name_stride);
            slot[..copy_len].copy_from_slice(&nb[..copy_len]);
            out.extend_from_slice(&slot);
        }
        for entry in &self.entries {
            out.extend_from_slice(&entry.offset.to_le_bytes());
        }
        for entry in &self.entries {
            out.extend_from_slice(&entry.size.to_le_bytes());
        }
        out.extend_from_slice(&self.data_region);
        Ok(out)
    }
}

fn parse_padded_name(slot: &[u8]) -> Option<String> {
    let nul_pos = slot.iter().position(|&b| b == 0).unwrap_or(slot.len());
    if nul_pos < 2 {
        return None;
    }
    // Every byte before the first NUL must be printable ASCII; every byte after must be NUL.
    if !slot[..nul_pos].iter().all(|&b| (0x20..=0x7E).contains(&b)) {
        return None;
    }
    if !slot[nul_pos..].iter().all(|&b| b == 0) {
        return None;
    }
    String::from_utf8(slot[..nul_pos].to_vec()).ok()
}

/// Parse a Konami KCE named VFS archive starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<KonamiVfsArchive> {
    if slice.len() < HEADER_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: HEADER_LEN,
            available: slice.len(),
        });
    }
    let count = u32_at(slice, 0)? as usize;
    let names_off = u32_at(slice, 4)? as usize;
    let offsets_off = u32_at(slice, 8)? as usize;
    let sizes_off = u32_at(slice, 12)? as usize;
    let data_off = u32_at(slice, 16)? as usize;

    if !(MIN_ENTRIES..=MAX_ENTRIES).contains(&count) || names_off != HEADER_LEN {
        return Err(Error::InvalidField {
            what: "Konami VFS header",
            value: count as u64,
        });
    }
    let table_bytes = count.checked_mul(4);
    let expected_sizes_off = table_bytes.and_then(|tb| offsets_off.checked_add(tb));
    let expected_data_off = table_bytes.and_then(|tb| sizes_off.checked_add(tb));
    if offsets_off <= HEADER_LEN
        || !(offsets_off - HEADER_LEN).is_multiple_of(count)
        || expected_sizes_off != Some(sizes_off)
        || expected_data_off != Some(data_off)
    {
        return Err(Error::InvalidField {
            what: "Konami VFS section offsets",
            value: offsets_off as u64,
        });
    }
    let name_stride = (offsets_off - HEADER_LEN) / count;
    if !VALID_NAME_STRIDES.contains(&name_stride) {
        return Err(Error::InvalidField {
            what: "Konami VFS name_stride",
            value: name_stride as u64,
        });
    }
    if data_off > slice.len() {
        return Err(Error::Truncated {
            offset: 0,
            needed: data_off,
            available: slice.len(),
        });
    }

    let mut entries = Vec::with_capacity(count);
    let mut max_data_end = 0usize;
    for i in 0..count {
        let name_start = HEADER_LEN + i * name_stride;
        let name =
            parse_padded_name(&slice[name_start..name_start + name_stride]).ok_or(
                Error::InvalidField {
                    what: "Konami VFS filename",
                    value: i as u64,
                },
            )?;
        let offset = u32_at(slice, offsets_off + i * 4)?;
        let size = u32_at(slice, sizes_off + i * 4)?;
        let end = (offset as usize)
            .checked_add(size as usize)
            .ok_or(Error::InvalidField {
                what: "Konami VFS entry end overflow",
                value: u64::from(offset),
            })?;
        if data_off.checked_add(end).is_none_or(|e| e > slice.len()) {
            return Err(Error::Truncated {
                offset: data_off,
                needed: end,
                available: slice.len().saturating_sub(data_off),
            });
        }
        if end > max_data_end {
            max_data_end = end;
        }
        entries.push(KonamiVfsEntry { name, offset, size });
    }

    if max_data_end == 0 {
        return Err(Error::InvalidField {
            what: "Konami VFS empty data region",
            value: 0,
        });
    }

    let consumed_end = data_off + max_data_end;
    Ok(KonamiVfsArchive {
        name_stride,
        entries,
        data_region: slice[data_off..consumed_end].to_vec(),
        consumed_end,
    })
}

/// Scan a GBA ROM image for Konami KCE named VFS archives.
pub fn scan_konami_kce_cardbank(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    let mut off = 0x100usize;
    while off + HEADER_LEN <= rom.len() {
        // Fast check on names_offset == 0x14 at +0x04.
        if rom[off + 4] == 0x14 && rom[off + 5] == 0 && rom[off + 6] == 0 && rom[off + 7] == 0 {
            if let Ok(arch) = parse(&rom[off..]) {
                let size = arch.consumed_end;
                found.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_KONAMI_KCE_CARDBANK,
                    subkind: "konami_kce_vfs",
                    offset: off,
                    size,
                });
                off = align_up_4(off + size);
                continue;
            }
        }
        off += 4;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_konami_vfs() {
        let arch = KonamiVfsArchive {
            name_stride: 32,
            entries: vec![
                KonamiVfsEntry {
                    name: "deck/sample_a.dat".to_string(),
                    offset: 0,
                    size: 16,
                },
                KonamiVfsEntry {
                    name: "deck/sample_b.dat".to_string(),
                    offset: 16,
                    size: 24,
                },
            ],
            data_region: (0..40u8).collect(),
            consumed_end: HEADER_LEN + 2 * 32 + 2 * 4 + 2 * 4 + 40,
        };
        let bytes = arch.to_bytes().unwrap();
        let parsed = parse(&bytes).unwrap();
        assert_eq!(parsed, arch);
        assert_eq!(parsed.to_bytes().unwrap(), bytes);
        assert_eq!(parsed.entry_bytes(0).unwrap(), &(0..16u8).collect::<Vec<_>>());
    }
}
