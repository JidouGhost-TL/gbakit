//! Halfbrick Studios `HBPakFileV10` archive parser, extractor, symmetric writer,
//! and ROM scanner (`studio.halfbrick-hbpak`).
//!
//! Binary layout (little-endian):
//! - Header (`dir_offset` bytes, typically `0x80`):
//!   - `+0x00`: `[u8; 16]` magic `"HBPakFileV10\r\n\x1a\n"`
//!   - `+0x10`: `u32` `archive_size` (total byte size of archive)
//!   - `+0x14`: `u16` `dir_offset` (`0x18..=0x200`, 4-byte aligned)
//!   - `+0x16`: `u16` `entry_count` (`1..=16384`)
//!   - `+0x18..dir_offset`: NUL-terminated printable ASCII `build_path`
//! - Directory table (`dir_offset`, `entry_count * stride` bytes):
//!   - Unhashed variant (`stride = 0x80`):
//!     - `+0x00`: `[u8; 0x78]` NUL-terminated printable ASCII relative path
//!     - `+0x78`: `u32` `size`
//!     - `+0x7C`: `u32` `offset` (relative to archive base)
//!   - Hashed variant (`stride = 0x84`):
//!     - `+0x00`: `[u8; 0x78]` NUL-terminated printable ASCII relative path
//!     - `+0x78`: `u32` `hash`
//!     - `+0x7C`: `u32` `size`
//!     - `+0x80`: `u32` `offset` (relative to archive base)
//! - Payload region (`dir_end..archive_size`): concatenated file payloads.

use formatkit_core::{u16_at, u32_at, Error, Result};
use formatkit_layout::{
    pack_fixed_record_table, FixedRecordInput, FixedRecordTableSpec, IntFieldSpec, NameEncoding,
    NameFieldSpec, OffsetBase, PackPolicy, SizeMode, TableTermination,
};

use super::{DetectedFormatExtent, FORMAT_ID_HALFBRICK_HBPAK};

#[inline]
const fn hbpak_table_spec(
    dir_off: usize,
    count: usize,
    stride: HbpakStride,
) -> FixedRecordTableSpec {
    match stride {
        HbpakStride::Hashed => FixedRecordTableSpec::new(
            STRIDE_HASHED,
            dir_off,
            MAX_ENTRIES,
            Some(IntFieldSpec::u32_le(0x80)),
            SizeMode::Stored(IntFieldSpec::u32_le(0x7C)),
            TableTermination::Counted(count),
        )
        .with_key_field(IntFieldSpec::u32_le(0x78))
        .with_name_field(NameFieldSpec::new(0, NAME_FIELD_LEN, NameEncoding::NulTerminated)),
        HbpakStride::Unhashed => FixedRecordTableSpec::new(
            STRIDE_UNHASHED,
            dir_off,
            MAX_ENTRIES,
            Some(IntFieldSpec::u32_le(0x7C)),
            SizeMode::Stored(IntFieldSpec::u32_le(0x78)),
            TableTermination::Counted(count),
        )
        .with_name_field(NameFieldSpec::new(0, NAME_FIELD_LEN, NameEncoding::NulTerminated)),
    }
}

/// Exact 16-byte `HBPakFileV10` archive signature.
pub const MAGIC: &[u8; 16] = b"HBPakFileV10\r\n\x1a\n";
/// Minimum allowed directory offset.
pub const MIN_DIR_OFFSET: usize = 0x18;
/// Maximum allowed directory offset.
pub const MAX_DIR_OFFSET: usize = 0x200;
/// Default directory offset used in retail archives.
pub const DEFAULT_DIR_OFFSET: u16 = 0x80;
/// Maximum allowed entry count.
pub const MAX_ENTRIES: usize = 16_384;
/// Fixed byte width of each directory entry's path field.
pub const NAME_FIELD_LEN: usize = 0x78;
/// Unhashed directory entry stride (128 bytes).
pub const STRIDE_UNHASHED: usize = 0x80;
/// Hashed directory entry stride (132 bytes).
pub const STRIDE_HASHED: usize = 0x84;

/// Directory entry stride variant for a `HBPakFileV10` archive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HbpakStride {
    /// 128-byte entries (`[u8; 0x78] path`, `u32 size`, `u32 offset`).
    Unhashed,
    /// 132-byte entries (`[u8; 0x78] path`, `u32 hash`, `u32 size`, `u32 offset`).
    Hashed,
}

impl HbpakStride {
    /// Byte size of one directory entry.
    #[must_use]
    pub const fn bytes(self) -> usize {
        match self {
            Self::Unhashed => STRIDE_UNHASHED,
            Self::Hashed => STRIDE_HASHED,
        }
    }

    /// Subkind label for `DetectedFormatExtent`.
    #[must_use]
    pub const fn subkind(self) -> &'static str {
        match self {
            Self::Unhashed => "hbpak_unhashed",
            Self::Hashed => "hbpak_hashed",
        }
    }
}

/// A single directory entry in a `HBPakFileV10` archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HbpakEntry {
    /// Decoded relative ASCII path (e.g., `actors\b4_clarence\b4_clarence.set`).
    pub name: String,
    /// Exact raw 120-byte path field preserved for byte-identical repacking.
    pub raw_name: [u8; NAME_FIELD_LEN],
    /// Optional 16-bit filename hash (present only in `HbpakStride::Hashed`).
    pub hash: Option<u32>,
    /// Payload offset relative to the start of the archive.
    pub rel_offset: u32,
    /// Payload size in bytes.
    pub size: u32,
}

/// Parsed Halfbrick Studios `HBPakFileV10` archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HalfbrickHbpak {
    /// Total byte size of the archive.
    pub archive_size: u32,
    /// Byte offset of the directory table from archive start.
    pub dir_offset: u16,
    /// Directory entry stride variant (`0x80` or `0x84`).
    pub stride: HbpakStride,
    /// Decoded ASCII source build path from header `+0x18..dir_offset`.
    pub build_path: String,
    /// Exact raw header bytes `0x18..dir_offset` preserved for byte-identical repacking.
    pub raw_build_path: Vec<u8>,
    /// Parsed directory entries (sorted in non-decreasing ASCII byte order).
    pub entries: Vec<HbpakEntry>,
    /// Raw payload bytes covering `[dir_end..archive_size]`.
    pub payload: Vec<u8>,
    /// Exact consumed byte length (`archive_size as usize`).
    pub consumed_end: usize,
}

impl HalfbrickHbpak {
    /// Exact consumed byte length of this archive.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Number of file entries in the directory.
    #[must_use]
    pub fn entry_count(&self) -> usize {
        self.entries.len()
    }

    /// Byte offset where the directory ends and payloads begin.
    #[must_use]
    pub fn dir_end(&self) -> usize {
        self.dir_offset as usize + self.entries.len() * self.stride.bytes()
    }

    /// Extract the payload slice for entry `index`.
    #[must_use]
    pub fn extract_entry(&self, index: usize) -> Option<&[u8]> {
        let entry = self.entries.get(index)?;
        let dir_end = self.dir_end();
        let start = (entry.rel_offset as usize).checked_sub(dir_end)?;
        let end = start.checked_add(entry.size as usize)?;
        self.payload.get(start..end)
    }

    /// Look up a file entry by exact relative path using binary search.
    #[must_use]
    pub fn find_entry(&self, path: &str) -> Option<(usize, &[u8])> {
        let idx = self
            .entries
            .binary_search_by(|e| e.name.as_bytes().cmp(path.as_bytes()))
            .ok()?;
        let data = self.extract_entry(idx)?;
        Some((idx, data))
    }

    /// Build a new `HBPakFileV10` archive from a build path and sorted file entries.
    pub fn pack(
        build_path: &str,
        stride: HbpakStride,
        files: &[(&str, Option<u32>, &[u8])],
    ) -> Result<Self> {
        if files.is_empty() || files.len() > MAX_ENTRIES {
            return Err(Error::InvalidField {
                what: "hbpak entry count",
                value: files.len() as u64,
            });
        }
        let dir_offset = DEFAULT_DIR_OFFSET;
        let build_field_len = dir_offset as usize - MIN_DIR_OFFSET;
        if build_path.len() >= build_field_len
            || !build_path.bytes().all(|b| (0x20..=0x7E).contains(&b))
        {
            return Err(Error::InvalidField {
                what: "hbpak build_path",
                value: build_path.len() as u64,
            });
        }
        let mut raw_build_path = vec![0u8; build_field_len];
        raw_build_path[..build_path.len()].copy_from_slice(build_path.as_bytes());

        let dir_end = dir_offset as usize + files.len() * stride.bytes();
        let mut entries = Vec::with_capacity(files.len());
        let mut payload = Vec::new();
        let mut prev_name: Option<&[u8]> = None;

        for &(name, hash, data) in files {
            let nb = name.as_bytes();
            if nb.is_empty()
                || nb.len() >= NAME_FIELD_LEN
                || !nb.iter().all(|&b| (0x20..=0x7E).contains(&b))
            {
                return Err(Error::InvalidField {
                    what: "hbpak entry name",
                    value: nb.len() as u64,
                });
            }
            if let Some(prev) = prev_name {
                if nb < prev {
                    return Err(Error::InvalidField {
                        what: "hbpak unsorted entry name",
                        value: entries.len() as u64,
                    });
                }
            }
            prev_name = Some(nb);

            let mut raw_name = [0u8; NAME_FIELD_LEN];
            raw_name[..nb.len()].copy_from_slice(nb);
            let rel_offset = (dir_end + payload.len()) as u32;
            let size = data.len() as u32;
            payload.extend_from_slice(data);

            entries.push(HbpakEntry {
                name: name.to_string(),
                raw_name,
                hash: match stride {
                    HbpakStride::Hashed => Some(hash.unwrap_or(0)),
                    HbpakStride::Unhashed => None,
                },
                rel_offset,
                size,
            });
        }

        let archive_size = (dir_end + payload.len()) as u32;
        Ok(Self {
            archive_size,
            dir_offset,
            stride,
            build_path: build_path.to_string(),
            raw_build_path,
            entries,
            payload,
            consumed_end: archive_size as usize,
        })
    }

    /// Serialize back to its exact byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let count = self.entries.len();
        if count == 0 || count > MAX_ENTRIES {
            return Err(Error::InvalidField {
                what: "hbpak entry count",
                value: count as u64,
            });
        }
        let dir_off = self.dir_offset as usize;
        if !(MIN_DIR_OFFSET..=MAX_DIR_OFFSET).contains(&dir_off) || (dir_off & 3) != 0 {
            return Err(Error::InvalidField {
                what: "hbpak dir_offset",
                value: dir_off as u64,
            });
        }
        if self.raw_build_path.len() != dir_off - MIN_DIR_OFFSET {
            return Err(Error::InvalidField {
                what: "hbpak raw_build_path length",
                value: self.raw_build_path.len() as u64,
            });
        }
        let dir_end = self.dir_end();
        let expected_total = dir_end + self.payload.len();
        if expected_total != self.archive_size as usize {
            return Err(Error::InvalidField {
                what: "hbpak archive_size",
                value: self.archive_size as u64,
            });
        }

        let mut header = Vec::with_capacity(dir_off);
        header.extend_from_slice(MAGIC);
        header.extend_from_slice(&self.archive_size.to_le_bytes());
        header.extend_from_slice(&self.dir_offset.to_le_bytes());
        header.extend_from_slice(&(count as u16).to_le_bytes());
        header.extend_from_slice(&self.raw_build_path);

        let stride_bytes = self.stride.bytes();
        let dir_spec = FixedRecordTableSpec::new(
            stride_bytes,
            dir_off,
            MAX_ENTRIES,
            None,
            SizeMode::FixedSlot(0),
            TableTermination::Counted(count),
        )
        .with_offset_base(OffsetBase::TableEnd);
        let mut templates: Vec<Vec<u8>> = Vec::with_capacity(count);
        for entry in &self.entries {
            let mut row = Vec::with_capacity(stride_bytes);
            row.extend_from_slice(&entry.raw_name);
            if self.stride == HbpakStride::Hashed {
                row.extend_from_slice(&entry.hash.unwrap_or(0).to_le_bytes());
            }
            row.extend_from_slice(&entry.size.to_le_bytes());
            row.extend_from_slice(&entry.rel_offset.to_le_bytes());
            templates.push(row);
        }
        let inputs: Vec<FixedRecordInput<'_>> = templates
            .iter()
            .map(|row| FixedRecordInput {
                name: None,
                key: None,
                payload: &[],
                record_template: Some(row.as_slice()),
            })
            .collect();
        let mut out = pack_fixed_record_table(&dir_spec, &PackPolicy::TIGHT, &header, &inputs)
            .map_err(|_| Error::InvalidField {
                what: "hbpak pack_fixed_record_table",
                value: count as u64,
            })?;
        out.extend_from_slice(&self.payload);
        Ok(out)
    }
}

/// Parse and strictly validate a `HBPakFileV10` archive starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<HalfbrickHbpak> {
    if slice.len() < 0x80 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 0x80,
            available: slice.len(),
        });
    }
    if &slice[..16] != MAGIC {
        return Err(Error::BadMagic {
            offset: 0,
            expected: u32::from_be_bytes([MAGIC[0], MAGIC[1], MAGIC[2], MAGIC[3]]),
            found: u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]),
        });
    }

    let archive_size = u32_at(slice, 0x10)?;
    let dir_offset = u16_at(slice, 0x14)?;
    let entry_count = u16_at(slice, 0x16)?;

    let dir_off = dir_offset as usize;
    let count = entry_count as usize;
    let arc_sz = archive_size as usize;

    if !(MIN_DIR_OFFSET..=MAX_DIR_OFFSET).contains(&dir_off) || (dir_off & 3) != 0 {
        return Err(Error::InvalidField {
            what: "hbpak dir_offset",
            value: dir_off as u64,
        });
    }
    if count == 0 || count > MAX_ENTRIES {
        return Err(Error::InvalidField {
            what: "hbpak entry_count",
            value: count as u64,
        });
    }
    let min_arc_sz = dir_off.saturating_add(count.saturating_mul(STRIDE_UNHASHED));
    if arc_sz < min_arc_sz || arc_sz > slice.len() {
        return Err(Error::InvalidField {
            what: "hbpak archive_size",
            value: arc_sz as u64,
        });
    }

    // Build path at +0x18..dir_off must contain a NUL terminator and printable ASCII before NUL.
    let build_raw = &slice[MIN_DIR_OFFSET..dir_off];
    let Some(build_nul) = build_raw.iter().position(|&b| b == 0) else {
        return Err(Error::InvalidField {
            what: "hbpak build_path missing NUL",
            value: dir_off as u64,
        });
    };
    let build_bytes = &build_raw[..build_nul];
    if !build_bytes.iter().all(|&b| (0x20..=0x7E).contains(&b)) {
        return Err(Error::InvalidField {
            what: "hbpak build_path non-ASCII",
            value: build_nul as u64,
        });
    }
    let build_path = String::from_utf8(build_bytes.to_vec()).map_err(|_| Error::InvalidField {
        what: "hbpak build_path utf8",
        value: build_nul as u64,
    })?;

    // Detect directory entry stride: 0x84 (hashed) vs 0x80 (unhashed).
    let mut detected_stride = None;
    for cand in [HbpakStride::Hashed, HbpakStride::Unhashed] {
        let Some(dir_end) = dir_off.checked_add(count.saturating_mul(cand.bytes())) else {
            continue;
        };
        if dir_end > arc_sz {
            continue;
        }
        let off_field = match cand {
            HbpakStride::Hashed => 0x80,
            HbpakStride::Unhashed => 0x7C,
        };
        let first_off = u32_at(slice, dir_off + off_field)? as usize;
        if first_off == dir_end {
            detected_stride = Some(cand);
            break;
        }
    }
    let Some(stride) = detected_stride else {
        return Err(Error::InvalidField {
            what: "hbpak directory stride",
            value: dir_off as u64,
        });
    };

    let stride_bytes = stride.bytes();
    let dir_end = dir_off + count * stride_bytes;
    let views = hbpak_table_spec(dir_off, count, stride)
        .parse(&slice[..arc_sz])
        .map_err(|_| Error::InvalidField {
            what: "hbpak directory table",
            value: count as u64,
        })?;
    let mut entries = Vec::with_capacity(count);
    let mut prev_name: Option<&[u8]> = None;
    let mut min_off = arc_sz;
    let mut max_end = 0usize;

    for view in &views {
        let i = view.index;
        let name_slice = &slice[view.record_offset..view.record_offset + NAME_FIELD_LEN];
        let name_bytes = view.name.as_deref().unwrap_or(&[]);
        if name_bytes.len() == NAME_FIELD_LEN {
            return Err(Error::InvalidField {
                what: "hbpak entry path missing NUL",
                value: i as u64,
            });
        }
        if name_bytes.is_empty() {
            return Err(Error::InvalidField {
                what: "hbpak entry path empty",
                value: i as u64,
            });
        }
        if !name_bytes.iter().all(|&b| (0x20..=0x7E).contains(&b)) {
            return Err(Error::InvalidField {
                what: "hbpak entry path non-ASCII",
                value: i as u64,
            });
        }
        if let Some(prev) = prev_name {
            if name_bytes < prev {
                return Err(Error::InvalidField {
                    what: "hbpak entry path out of order",
                    value: i as u64,
                });
            }
        }
        prev_name = Some(name_bytes);

        let hash = view.key.map(|k| k as u32);
        let fsize = view.size as u32;
        let foff = view.offset as u32;
        let foff_u = view.offset as usize;
        let fend = foff_u + view.size as usize;
        if foff_u < dir_end || fend > arc_sz {
            return Err(Error::InvalidField {
                what: "hbpak entry out of bounds",
                value: i as u64,
            });
        }
        if foff_u < min_off {
            min_off = foff_u;
        }
        if fend > max_end {
            max_end = fend;
        }

        let mut raw_name = [0u8; NAME_FIELD_LEN];
        raw_name.copy_from_slice(name_slice);
        let name = String::from_utf8(name_bytes.to_vec()).map_err(|_| Error::InvalidField {
            what: "hbpak entry name utf8",
            value: i as u64,
        })?;

        entries.push(HbpakEntry {
            name,
            raw_name,
            hash,
            rel_offset: foff,
            size: fsize,
        });
    }

    if min_off != dir_end || max_end != arc_sz {
        return Err(Error::InvalidField {
            what: "hbpak payload boundary closure",
            value: max_end as u64,
        });
    }

    Ok(HalfbrickHbpak {
        archive_size,
        dir_offset,
        stride,
        build_path,
        raw_build_path: build_raw.to_vec(),
        entries,
        payload: slice[dir_end..arc_sz].to_vec(),
        consumed_end: arc_sz,
    })
}

/// Scan a GBA ROM image for verified Halfbrick `HBPakFileV10` archives at 4-byte-aligned offsets.
pub fn scan_halfbrick_hbpak(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    let n = rom.len();
    if n < 0x80 {
        return found;
    }
    let mut pos = 0usize;
    while pos + 0x80 <= n {
        // Fast scan for magic signature at 4-byte aligned offsets.
        if &rom[pos..pos + 16] == MAGIC {
            if let Ok(arc) = parse(&rom[pos..]) {
                let sz = arc.consumed_end();
                found.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_HALFBRICK_HBPAK,
                    subkind: arc.stride.subkind(),
                    offset: pos,
                    size: sz,
                });
                // Advance past archive, rounded up to 4-byte boundary.
                pos = (pos + sz + 3) & !3;
                continue;
            }
        }
        pos += 4;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pack_parse_roundtrip_hashed_and_unhashed() {
        let files_a: &[(&str, Option<u32>, &[u8])] = &[
            ("actors\\hero.set", Some(0x1234), b"HERO_SET_DATA_01"),
            ("levels\\stage1.la", Some(0x5678), b"STAGE1_LEVEL_PAYLOAD"),
            ("ui\\font.fnt", Some(0x9ABC), b"FONT_GLYPHS"),
        ];

        for stride in [HbpakStride::Hashed, HbpakStride::Unhashed] {
            let packed = HalfbrickHbpak::pack("D:\\Build\\Test\\data", stride, files_a).unwrap();
            let raw = packed.to_bytes().unwrap();

            let parsed = parse(&raw).unwrap();
            assert_eq!(parsed.stride, stride);
            assert_eq!(parsed.build_path, "D:\\Build\\Test\\data");
            assert_eq!(parsed.entry_count(), 3);
            assert_eq!(parsed.consumed_end(), raw.len());
            assert_eq!(parsed.to_bytes().unwrap(), raw);

            let (idx, data) = parsed.find_entry("levels\\stage1.la").unwrap();
            assert_eq!(idx, 1);
            assert_eq!(data, b"STAGE1_LEVEL_PAYLOAD");
            assert_eq!(parsed.extract_entry(0).unwrap(), b"HERO_SET_DATA_01");
            assert_eq!(parsed.extract_entry(2).unwrap(), b"FONT_GLYPHS");
        }
    }

    #[test]
    fn scans_hbpak_in_rom_and_rejects_corrupt_candidates() {
        let files: &[(&str, Option<u32>, &[u8])] = &[
            ("a\\first.sp", Some(0x0001), b"FIRST_SPRITE"),
            ("b\\second.pal", Some(0x0002), b"SECOND_PALETTE"),
        ];
        let packed =
            HalfbrickHbpak::pack("S:\\Game\\data", HbpakStride::Hashed, files).unwrap();
        let raw = packed.to_bytes().unwrap();

        let mut rom = vec![0xFFu8; 0x2000];
        // Valid archive at 0x400
        rom[0x400..0x400 + raw.len()].copy_from_slice(&raw);
        // Corrupt archive at 0x1000 (wrong archive_size)
        let mut bad = raw.clone();
        bad[0x10..0x14].copy_from_slice(&(raw.len() as u32 + 16).to_le_bytes());
        rom[0x1000..0x1000 + bad.len()].copy_from_slice(&bad);

        let found = scan_halfbrick_hbpak(&rom);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].format_id, FORMAT_ID_HALFBRICK_HBPAK);
        assert_eq!(found[0].subkind, "hbpak_hashed");
        assert_eq!(found[0].offset, 0x400);
        assert_eq!(found[0].size, raw.len());
    }

    #[test]
    fn rejects_unsorted_or_non_ascii_entries() {
        let packed = HalfbrickHbpak::pack(
            "D:\\Build\\Test",
            HbpakStride::Unhashed,
            &[("a.bin", None, b"1234"), ("b.bin", None, b"5678")],
        )
        .unwrap();
        let mut raw = packed.to_bytes().unwrap();
        // Swap first char of entry 0 to 'z' -> violates sorted order
        raw[0x80] = b'z';
        assert!(parse(&raw).is_err());

        // Non-printable byte in build_path -> rejected
        let mut raw2 = packed.to_bytes().unwrap();
        raw2[0x18] = 0x01;
        assert!(parse(&raw2).is_err());
    }
}
