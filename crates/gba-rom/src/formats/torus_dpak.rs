//! Torus Games `DPAK` master archive parser, typed section classifier,
//! string-table decoder, symmetric writer, and ROM scanner (`studio.torus-dpak`).
//!
//! Binary layout at a 4-byte-aligned ROM offset `base`:
//! - Header (`16` bytes):
//!   - `+0x00`: `magic: [u8; 4]` = `b"DPAK"`
//!   - `+0x04`: `num_entries: u16` (LE, `2..=256`)
//!   - `+0x06`: `tag: [u8; 6]` (`b"Torus\0"` or early-2001 `b"e\0\0\0\0\0"`)
//!   - `+0x0C`: `pad: u32` (LE, `0`)
//! - Directory (`num_entries * 16` bytes starting at `+0x10`):
//!   - `section_type: u32`
//!   - `rel_offset: u32` (relative to `base`)
//!   - `size: u32` (`> 0`)
//!   - `flags: u32` (`0`)
//!
//! Exact contiguous packing invariant:
//! - `entries[0].rel_offset == 16 + num_entries * 16`
//! - `entries[i].rel_offset == prev_end || entries[i].rel_offset == align_up_4(prev_end)`

use formatkit_core::{u16_at, u32_at, Error, Result};
use formatkit_layout::{
    pack_fixed_record_table, FixedRecordInput, FixedRecordTableSpec, IntFieldSpec, OffsetBase,
    PackPolicy, SizeMode, TableTermination,
};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_TORUS_DPAK};

#[inline]
const fn torus_dpak_table_spec(count: usize) -> FixedRecordTableSpec {
    FixedRecordTableSpec::new(
        TORUS_DPAK_ENTRY_SIZE,
        TORUS_DPAK_HEADER_SIZE,
        TORUS_DPAK_MAX_ENTRIES,
        Some(IntFieldSpec::u32_le(4)),
        SizeMode::Stored(IntFieldSpec::u32_le(8)),
        TableTermination::Counted(count),
    )
    .with_key_field(IntFieldSpec::u32_le(0))
}

/// Four-byte `DPAK` archive magic.
pub const TORUS_DPAK_MAGIC: &[u8; 4] = b"DPAK";
/// Standard 6-byte Torus tag (`"Torus\0"`).
pub const TORUS_DPAK_TAG_TORUS: &[u8; 6] = b"Torus\0";
/// Early-2001 6-byte tag (`"e\0\0\0\0\0"`).
pub const TORUS_DPAK_TAG_EARLY: &[u8; 6] = b"e\0\0\0\0\0";

/// Byte size of the `DPAK` archive header.
pub const TORUS_DPAK_HEADER_SIZE: usize = 16;
/// Byte size of one `DPAK` directory entry.
pub const TORUS_DPAK_ENTRY_SIZE: usize = 16;
/// Minimum number of directory entries in a valid `DPAK` archive.
pub const TORUS_DPAK_MIN_ENTRIES: usize = 2;
/// Maximum number of directory entries in a valid `DPAK` archive.
pub const TORUS_DPAK_MAX_ENTRIES: usize = 256;
/// Minimum total byte size (`64 KiB`) required by the ROM scanner.
pub const TORUS_DPAK_MIN_SCAN_SIZE: usize = 65_536;

/// Typed classification of a `DPAK` section payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TorusSectionKind {
    /// `MUSC` audio bank.
    MuscAudio,
    /// `PATH` navmesh / pathfinding bank.
    PathNavmesh,
    /// Localized NUL-terminated Latin-1 string table (`u32 num_strings` + `u32` offset table).
    StringTable { num_strings: u32 },
    /// Other engine-typed section (config, level, graphics, font, etc.).
    Typed(u32),
}

/// One parsed section inside a Torus Games `DPAK` archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TorusDpakEntry {
    /// Zero-based index in the directory.
    pub index: usize,
    /// Raw engine section class ID.
    pub section_type: u32,
    /// Byte offset of `payload` relative to the `DPAK` header.
    pub rel_offset: u32,
    /// Raw flags word (always `0` in verified archives).
    pub flags: u32,
    /// Inter-section alignment padding bytes (`0..=3`) immediately preceding this section.
    pub pad_before: Vec<u8>,
    /// Classified section kind.
    pub kind: TorusSectionKind,
    /// Raw section payload bytes.
    pub payload: Vec<u8>,
}

impl TorusDpakEntry {
    /// Decode a `TorusSectionKind::StringTable` section into its Latin-1 strings.
    ///
    /// Returns `None` if this section is not a validated string table.
    #[must_use]
    pub fn decode_string_table(&self) -> Option<Vec<String>> {
        let TorusSectionKind::StringTable { num_strings } = self.kind else {
            return None;
        };
        let nstr = num_strings as usize;
        let data = &self.payload;
        let mut out = Vec::with_capacity(nstr);
        for i in 0..nstr {
            let so = u32_at(data, 4 + i * 4).ok()? as usize;
            if so > data.len() {
                return None;
            }
            let slice = &data[so..];
            let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
            let s: String = slice[..end].iter().map(|&b| char::from(b)).collect();
            out.push(s);
        }
        Some(out)
    }
}

/// Parsed Torus Games `DPAK` master archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TorusDpakArchive {
    /// 6-byte header tag (`b"Torus\0"` or `b"e\0\0\0\0\0"`).
    pub tag: [u8; 6],
    /// Ordered directory entries with payloads.
    pub entries: Vec<TorusDpakEntry>,
    /// Exact consumed byte length of the archive.
    pub consumed_end: usize,
}

impl TorusDpakArchive {
    /// Exact consumed byte length of this archive.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Serialize this archive back into its exact byte-identical wire representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        if self.entries.len() > u16::MAX as usize {
            return Err(Error::InvalidField {
                what: "DPAK entry count",
                value: self.entries.len() as u64,
            });
        }
        let mut header = [0u8; TORUS_DPAK_HEADER_SIZE];
        header[0..4].copy_from_slice(TORUS_DPAK_MAGIC);
        header[4..6].copy_from_slice(&(self.entries.len() as u16).to_le_bytes());
        header[6..12].copy_from_slice(&self.tag);

        let dir_spec = FixedRecordTableSpec::new(
            TORUS_DPAK_ENTRY_SIZE,
            TORUS_DPAK_HEADER_SIZE,
            u16::MAX as usize,
            None,
            SizeMode::FixedSlot(0),
            TableTermination::Counted(self.entries.len()),
        )
        .with_offset_base(OffsetBase::TableEnd);
        let mut templates: Vec<[u8; TORUS_DPAK_ENTRY_SIZE]> =
            Vec::with_capacity(self.entries.len());
        for entry in &self.entries {
            let mut row = [0u8; TORUS_DPAK_ENTRY_SIZE];
            row[0..4].copy_from_slice(&entry.section_type.to_le_bytes());
            row[4..8].copy_from_slice(&entry.rel_offset.to_le_bytes());
            row[8..12].copy_from_slice(&(entry.payload.len() as u32).to_le_bytes());
            row[12..16].copy_from_slice(&entry.flags.to_le_bytes());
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
                what: "DPAK pack_fixed_record_table",
                value: self.entries.len() as u64,
            })?;
        // Contiguous section payloads (preserving any inter-section alignment pad bytes)
        for entry in &self.entries {
            out.extend_from_slice(&entry.pad_before);
            out.extend_from_slice(&entry.payload);
        }
        Ok(out)
    }
}

/// Classify a `DPAK` section payload by its structural signature.
#[must_use]
pub fn classify_section(payload: &[u8], section_type: u32) -> TorusSectionKind {
    let size = payload.len();
    if size >= 16 && &payload[..4] == b"MUSC" {
        return TorusSectionKind::MuscAudio;
    }
    if size >= 16 && &payload[..4] == b"PATH" {
        return TorusSectionKind::PathNavmesh;
    }
    if size >= 16 {
        if let Ok(nstr) = u32_at(payload, 0) {
            let nstr_usize = nstr as usize;
            if (8..=8192).contains(&nstr_usize) {
                let table_end = 4usize.saturating_add(nstr_usize.saturating_mul(4));
                if table_end < size {
                    if let (Ok(o0), Ok(olast)) = (
                        u32_at(payload, 4),
                        u32_at(payload, 4 + (nstr_usize - 1) * 4),
                    ) {
                        if o0 as usize == table_end && o0 <= olast && (olast as usize) < size {
                            let check_limit = nstr_usize.min(32);
                            let mut prev = o0;
                            let mut ok = true;
                            for k in 1..check_limit {
                                match u32_at(payload, 4 + k * 4) {
                                    Ok(cur) if cur >= prev && (cur as usize) < size => {
                                        prev = cur;
                                    }
                                    _ => {
                                        ok = false;
                                        break;
                                    }
                                }
                            }
                            if ok {
                                return TorusSectionKind::StringTable { num_strings: nstr };
                            }
                        }
                    }
                }
            }
        }
    }
    TorusSectionKind::Typed(section_type)
}

/// Parse and structurally validate a Torus Games `DPAK` archive from the start of `slice`.
pub fn parse(slice: &[u8]) -> Result<TorusDpakArchive> {
    if slice.len() < TORUS_DPAK_HEADER_SIZE + TORUS_DPAK_ENTRY_SIZE {
        return Err(Error::Truncated {
            offset: 0,
            needed: TORUS_DPAK_HEADER_SIZE + TORUS_DPAK_ENTRY_SIZE,
            available: slice.len(),
        });
    }
    if &slice[..4] != TORUS_DPAK_MAGIC {
        return Err(Error::BadMagic {
            offset: 0,
            expected: u32::from_le_bytes(*TORUS_DPAK_MAGIC),
            found: u32_at(slice, 0)?,
        });
    }

    let num_entries = u16_at(slice, 4)? as usize;
    let mut tag = [0u8; 6];
    tag.copy_from_slice(&slice[6..12]);
    let pad = u32_at(slice, 12)?;

    if &tag != TORUS_DPAK_TAG_TORUS && &tag != TORUS_DPAK_TAG_EARLY {
        return Err(Error::InvalidField {
            what: "DPAK header tag",
            value: u64::from(tag[0]),
        });
    }
    if pad != 0 {
        return Err(Error::InvalidField {
            what: "DPAK header pad",
            value: u64::from(pad),
        });
    }
    if !(TORUS_DPAK_MIN_ENTRIES..=TORUS_DPAK_MAX_ENTRIES).contains(&num_entries) {
        return Err(Error::InvalidField {
            what: "DPAK entry count",
            value: num_entries as u64,
        });
    }

    let dir_end = TORUS_DPAK_HEADER_SIZE
        .checked_add(num_entries * TORUS_DPAK_ENTRY_SIZE)
        .ok_or(Error::InvalidField {
            what: "DPAK directory size overflow",
            value: num_entries as u64,
        })?;
    if dir_end > slice.len() {
        return Err(Error::Truncated {
            offset: TORUS_DPAK_HEADER_SIZE,
            needed: dir_end,
            available: slice.len(),
        });
    }

    let iter = torus_dpak_table_spec(num_entries)
        .iter(slice)
        .map_err(|_| Error::InvalidField {
            what: "DPAK directory table",
            value: num_entries as u64,
        })?;

    let mut exp_rel = dir_end;
    let mut entries = Vec::with_capacity(num_entries);
    for item in iter {
        let view = item.map_err(|_| Error::InvalidField {
            what: "DPAK entry bounds",
            value: exp_rel as u64,
        })?;
        let section_type = view.key.unwrap_or(0) as u32;
        let rel_usize = view.offset as usize;
        let size_usize = view.size as usize;
        let flags = u32_at(slice, view.record_offset + 12)?;

        if flags != 0 {
            return Err(Error::InvalidField {
                what: "DPAK entry flags",
                value: u64::from(flags),
            });
        }
        if size_usize == 0 {
            return Err(Error::InvalidField {
                what: "DPAK entry size",
                value: 0,
            });
        }
        if rel_usize != exp_rel && rel_usize != align_up_4(exp_rel) {
            return Err(Error::InvalidField {
                what: "DPAK entry contiguity offset",
                value: rel_usize as u64,
            });
        }
        let end = rel_usize + size_usize;
        let pad_before = slice[exp_rel..rel_usize].to_vec();
        let payload = slice[rel_usize..end].to_vec();
        let kind = classify_section(&payload, section_type);
        entries.push(TorusDpakEntry {
            index: view.index,
            section_type,
            rel_offset: rel_usize as u32,
            flags,
            pad_before,
            kind,
            payload,
        });
        exp_rel = end;
    }

    Ok(TorusDpakArchive {
        tag,
        entries,
        consumed_end: exp_rel,
    })
}

/// Fast structural validation returning `Some(total_size)` without allocating payloads.
fn probe_torus_dpak(rom: &[u8], base: usize) -> Option<usize> {
    if base.checked_add(32)? > rom.len() {
        return None;
    }
    let slice = &rom[base..];
    if &slice[..4] != TORUS_DPAK_MAGIC {
        return None;
    }
    let num_entries = u16::from_le_bytes([slice[4], slice[5]]) as usize;
    let tag = &slice[6..12];
    let pad = u32::from_le_bytes([slice[12], slice[13], slice[14], slice[15]]);
    if (tag != TORUS_DPAK_TAG_TORUS && tag != TORUS_DPAK_TAG_EARLY)
        || pad != 0
        || !(TORUS_DPAK_MIN_ENTRIES..=TORUS_DPAK_MAX_ENTRIES).contains(&num_entries)
    {
        return None;
    }

    let dir_end = TORUS_DPAK_HEADER_SIZE + num_entries * TORUS_DPAK_ENTRY_SIZE;
    if dir_end > slice.len() {
        return None;
    }

    let iter = torus_dpak_table_spec(num_entries).iter(slice).ok()?;
    let mut exp_rel = dir_end;
    for item in iter {
        let view = item.ok()?;
        let rel = view.offset as usize;
        let sz = view.size as usize;
        let flg = u32_at(slice, view.record_offset + 12).ok()?;
        if flg != 0 || sz == 0 {
            return None;
        }
        if rel != exp_rel && rel != align_up_4(exp_rel) {
            return None;
        }
        exp_rel = rel.checked_add(sz)?;
    }

    if exp_rel >= TORUS_DPAK_MIN_SCAN_SIZE {
        Some(exp_rel)
    } else {
        None
    }
}

/// Scan a GBA ROM image for Torus Games `DPAK` master archives (`studio.torus-dpak`).
#[must_use]
pub fn scan_torus_dpak(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    let n = rom.len();
    let mut pos = 0usize;
    while pos + 32 <= n {
        if &rom[pos..pos + 4] == TORUS_DPAK_MAGIC {
            if let Some(total_size) = probe_torus_dpak(rom, pos) {
                found.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_TORUS_DPAK,
                    subkind: "torus_dpak",
                    offset: pos,
                    size: total_size,
                });
                pos = align_up_4(pos + total_size);
                continue;
            }
        }
        pos += 4;
    }
    found
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn make_string_table(strings: &[&str]) -> Vec<u8> {
        let nstr = strings.len();
        let mut out = Vec::new();
        out.extend_from_slice(&(nstr as u32).to_le_bytes());
        let mut cur = 4 + nstr * 4;
        for s in strings {
            out.extend_from_slice(&(cur as u32).to_le_bytes());
            cur += s.len() + 1;
        }
        for s in strings {
            out.extend_from_slice(s.as_bytes());
            out.push(0);
        }
        out
    }

    fn build_dpak(tag: &[u8; 6], sections: &[(u32, Vec<u8>, Vec<u8>)]) -> Vec<u8> {
        let n = sections.len();
        let mut rel = TORUS_DPAK_HEADER_SIZE + n * TORUS_DPAK_ENTRY_SIZE;
        let mut dir = Vec::new();
        let mut body = Vec::new();
        for (sec_type, pad_before, payload) in sections {
            rel += pad_before.len();
            dir.extend_from_slice(&sec_type.to_le_bytes());
            dir.extend_from_slice(&(rel as u32).to_le_bytes());
            dir.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            dir.extend_from_slice(&0u32.to_le_bytes());
            body.extend_from_slice(pad_before);
            body.extend_from_slice(payload);
            rel += payload.len();
        }
        let mut out = Vec::new();
        out.extend_from_slice(TORUS_DPAK_MAGIC);
        out.extend_from_slice(&(n as u16).to_le_bytes());
        out.extend_from_slice(tag);
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&dir);
        out.extend_from_slice(&body);
        out
    }

    #[test]
    fn parse_classify_decode_and_roundtrip_torus_dpak() {
        let mut musc = b"MUSC".to_vec();
        musc.extend_from_slice(&[0x11u8; 28]);
        let mut path = b"PATH".to_vec();
        path.extend_from_slice(&[0x22u8; 25]); // unaligned length 29
        let str_table = make_string_table(&[
            "START GAME",
            "OPTIONS",
            "CONTINUE",
            "CREDITS",
            "LEVEL 1",
            "LEVEL 2",
            "GAME OVER",
            "VICTORY!",
        ]);

        let raw = build_dpak(
            TORUS_DPAK_TAG_TORUS,
            &[
                (5, vec![], musc),
                (6, vec![], path),
                (7, vec![0xAA, 0xBB, 0xCC], str_table), // 3-byte alignment pad preserved
            ],
        );

        let parsed = parse(&raw).expect("valid DPAK");
        assert_eq!(parsed.tag, *TORUS_DPAK_TAG_TORUS);
        assert_eq!(parsed.entries.len(), 3);
        assert_eq!(parsed.consumed_end(), raw.len());
        assert_eq!(parsed.entries[0].kind, TorusSectionKind::MuscAudio);
        assert_eq!(parsed.entries[1].kind, TorusSectionKind::PathNavmesh);
        assert_eq!(
            parsed.entries[2].kind,
            TorusSectionKind::StringTable { num_strings: 8 }
        );
        let decoded = parsed.entries[2]
            .decode_string_table()
            .expect("decode strings");
        assert_eq!(decoded[0], "START GAME");
        assert_eq!(decoded[7], "VICTORY!");

        let repacked = parsed.to_bytes().expect("to_bytes");
        assert_eq!(repacked, raw);
    }

    #[test]
    fn scan_torus_dpak_finds_large_archive_and_early_tag() {
        let mut rom = vec![0xFFu8; 0x30000];
        let big_gfx = vec![0x5Au8; 70_000];
        let mut musc = b"MUSC".to_vec();
        musc.extend_from_slice(&[0u8; 1024]);
        let dpak = build_dpak(TORUS_DPAK_TAG_EARLY, &[(4, vec![], big_gfx), (5, vec![], musc)]);
        let base = 0x1000;
        rom[base..base + dpak.len()].copy_from_slice(&dpak);

        let hits = scan_torus_dpak(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].format_id, FORMAT_ID_TORUS_DPAK);
        assert_eq!(hits[0].offset, base);
        assert_eq!(hits[0].size, dpak.len());
    }

    #[test]
    fn rejects_corrupt_or_small_dpak() {
        // Non-zero flags rejected
        let mut raw = build_dpak(
            TORUS_DPAK_TAG_TORUS,
            &[(1, vec![], vec![1u8; 32]), (2, vec![], vec![2u8; 32])],
        );
        raw[16 + 12] = 1;
        assert!(parse(&raw).is_err());

        // Bad tag rejected
        let mut raw2 = build_dpak(
            TORUS_DPAK_TAG_TORUS,
            &[(1, vec![], vec![1u8; 32]), (2, vec![], vec![2u8; 32])],
        );
        raw2[6] = b'X';
        assert!(parse(&raw2).is_err());

        // Under 64 KiB ignored by ROM scanner
        let small = build_dpak(
            TORUS_DPAK_TAG_TORUS,
            &[(1, vec![], vec![1u8; 32]), (2, vec![], vec![2u8; 32])],
        );
        let mut rom = vec![0u8; 0x1000];
        rom[0x100..0x100 + small.len()].copy_from_slice(&small);
        assert!(scan_torus_dpak(&rom).is_empty());
    }
}
