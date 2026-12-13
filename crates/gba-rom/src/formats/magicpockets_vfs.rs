//! Magic Pockets flat virtual-filesystem (VFS) archive parser, entry extractor,
//! symmetric writer, and ROM scanner (`studio.magicpockets-vfs`).
//!
//! ## Binary Layout (little-endian)
//! Located at a 4-byte-aligned ROM offset `base`:
//! - Directory table (`num_entries` × 8-byte `(u32 rel_offset, u32 byte_size)` records):
//!   - `entries[0]` describes the directory table itself:
//!     `rel_offset == 0`, `byte_size == num_entries * 8` (`64..=0x10_0000`, multiple of 8).
//!   - `entries[1..num_entries]` describe contiguous, 4-byte-aligned entry payloads:
//!     `entries[i].rel_offset == ALIGN4(entries[i - 1].rel_offset + entries[i - 1].byte_size)`.
//! - Each entry payload is one of:
//!   - `EZ00` / `EZ01` compressed stream (`unpacked_size` at `+4`, `compressed_size` at `+8`).
//!   - Nested `PACK` container.
//!   - Uncompressed raw asset (tiles, palettes, tilemaps, scripts, strings).
//!
//! ## 0%-FP Scanner Gate
//! - Every entry `1..num_entries` satisfies the exact contiguous 4-byte-aligned packing invariant.
//! - At least 4 non-zero entries (`nonzero_cnt >= 4`).
//! - Total payload span exceeds 1024 bytes (`prev_end > table_size + 1024`).
//! - At least 1 entry has a structurally valid `EZ00` or `EZ01` header (`ez0_cnt >= 1`).

use formatkit_core::{u32_at, Error, Result};
use formatkit_layout::{
    pack_fixed_record_table, FixedRecordInput, FixedRecordTableSpec, IntFieldSpec, PackPolicy,
    SizeMode, TableTermination,
};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_MAGICPOCKETS_VFS};

#[inline]
const fn magicpockets_table_spec(file_count: usize) -> FixedRecordTableSpec {
    FixedRecordTableSpec::new(
        8,
        8,
        MAX_TABLE_SIZE / 8,
        Some(IntFieldSpec::u32_le(0)),
        SizeMode::Stored(IntFieldSpec::u32_le(4)),
        TableTermination::Counted(file_count),
    )
}

/// Minimum directory table byte length (`8` entries × `8` bytes).
pub const MIN_TABLE_SIZE: usize = 64;
/// Maximum directory table byte length (`1 MiB`).
pub const MAX_TABLE_SIZE: usize = 0x0010_0000;
/// Maximum plausible `EZ00`/`EZ01` uncompressed payload size (`4 MiB`).
pub const MAX_EZ0_UNPACKED_SIZE: u32 = 0x0040_0000;
/// Minimum number of non-empty entries required by the 0%-FP gate.
pub const MIN_NONZERO_ENTRIES: usize = 4;
/// Minimum payload bytes past the directory table required by the 0%-FP gate.
pub const MIN_PAYLOAD_SPAN: usize = 1024;

/// Payload classification for an entry inside a Magic Pockets VFS archive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MagicPocketsEntryKind {
    /// Uncompressed raw asset payload.
    Raw,
    /// `EZ00` compressed stream.
    Ez00,
    /// `EZ01` compressed stream.
    Ez01,
    /// Nested `PACK` container.
    Pack,
}

/// One parsed file entry (1-based `file_id`) in a Magic Pockets VFS archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MagicPocketsVfsEntry {
    /// 1-based file identifier (`0` is reserved for the directory table).
    pub file_id: usize,
    /// Byte offset relative to the VFS base (4-byte aligned).
    pub rel_offset: u32,
    /// Exact unpadded payload byte length.
    pub size: u32,
    /// Detected payload kind (`Raw`, `Ez00`, `Ez01`, `Pack`).
    pub kind: MagicPocketsEntryKind,
    /// Exact raw payload bytes (`len() == size`).
    pub payload: Vec<u8>,
    /// Trailing `0..=3` alignment bytes preserved for byte-identical round-tripping.
    pub pad: Vec<u8>,
}

/// Parsed Magic Pockets VFS archive (`studio.magicpockets-vfs`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MagicPocketsVfsArchive {
    /// Total directory record count including reserved entry `0` (`entries.len() + 1`).
    pub num_entries: usize,
    /// Byte length of the directory table (`num_entries * 8`).
    pub table_size: usize,
    /// Count of verified `EZ00`/`EZ01` compressed entries.
    pub ez0_count: usize,
    /// Count of nested `PACK` container entries.
    pub pack_count: usize,
    /// File entries `1..num_entries`.
    pub entries: Vec<MagicPocketsVfsEntry>,
    /// Exact consumed byte length of this archive.
    pub consumed_end: usize,
}

impl MagicPocketsVfsArchive {
    /// Exact consumed byte length of this archive.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Look up a file entry by its 1-based `file_id`.
    #[must_use]
    pub fn entry(&self, file_id: usize) -> Option<&MagicPocketsVfsEntry> {
        if file_id == 0 {
            return None;
        }
        self.entries.get(file_id - 1)
    }

    /// Serialize this archive back to its exact byte representation.
    ///
    /// When `entry.pad` is non-empty, its exact padding bytes are written; otherwise,
    /// zero-padding up to 4-byte alignment is emitted (unless the archive was truncated
    /// at ROM EOF on the final entry, indicated by `consumed_end`).
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let num_entries = self.entries.len() + 1;
        let table_size = num_entries.checked_mul(8).ok_or(Error::InvalidField {
            what: "magicpockets_vfs_table_size_overflow",
            value: num_entries as u64,
        })?;
        if !(MIN_TABLE_SIZE..=MAX_TABLE_SIZE).contains(&table_size) {
            return Err(Error::InvalidField {
                what: "magicpockets_vfs_table_size",
                value: table_size as u64,
            });
        }

        let mut cursor = table_size;
        let mut computed_offsets = Vec::with_capacity(self.entries.len());
        let mut pad_final = true;
        for (idx, ent) in self.entries.iter().enumerate() {
            let rel_off = cursor;
            computed_offsets.push(rel_off);
            let payload_len = ent.payload.len();
            let aligned_len = align_up_4(payload_len);
            let default_pad = aligned_len - payload_len;
            let is_last = idx + 1 == self.entries.len();
            if ent.pad.len() > default_pad {
                return Err(Error::InvalidField {
                    what: "magicpockets_vfs_pad_len",
                    value: ent.pad.len() as u64,
                });
            }
            if is_last
                && ((!ent.pad.is_empty() && ent.pad.len() < default_pad)
                    || (ent.pad.is_empty() && self.consumed_end == rel_off + payload_len))
            {
                pad_final = false;
            }
            cursor = rel_off
                .checked_add(aligned_len)
                .ok_or(Error::InvalidField {
                    what: "magicpockets_vfs_total_size_overflow",
                    value: rel_off as u64,
                })?;
        }

        let mut header = [0u8; 8];
        header[4..8].copy_from_slice(&(table_size as u32).to_le_bytes());
        let inputs: Vec<FixedRecordInput<'_>> = self
            .entries
            .iter()
            .map(|ent| FixedRecordInput {
                name: None,
                key: None,
                payload: ent.payload.as_slice(),
                record_template: None,
            })
            .collect();
        let spec = magicpockets_table_spec(self.entries.len());
        let policy = PackPolicy::TIGHT
            .with_data_alignment(4)
            .with_pad_final_entry(pad_final);
        let mut out = pack_fixed_record_table(&spec, &policy, &header, &inputs).map_err(|_| {
            Error::InvalidField {
                what: "magicpockets_vfs_pack_fixed_record_table",
                value: self.entries.len() as u64,
            }
        })?;

        for (idx, (ent, &rel_off)) in self.entries.iter().zip(computed_offsets.iter()).enumerate() {
            if ent.pad.is_empty() {
                continue;
            }
            let is_last = idx + 1 == self.entries.len();
            if is_last && !pad_final {
                out.extend_from_slice(&ent.pad);
            } else {
                let pad_start = rel_off + ent.payload.len();
                out[pad_start..pad_start + ent.pad.len()].copy_from_slice(&ent.pad);
            }
        }
        Ok(out)
    }
}

/// Returns `true` if `buf[off..off + size]` starts with a structurally valid `EZ00` or `EZ01` header.
#[must_use]
pub fn is_valid_ez0_header(buf: &[u8], off: usize, size: usize) -> bool {
    if size < 16 || off.checked_add(16).is_none_or(|end| end > buf.len()) {
        return false;
    }
    let magic = &buf[off..off + 4];
    if magic != b"EZ00" && magic != b"EZ01" {
        return false;
    }
    let (Ok(unpacked_sz), Ok(comp_sz)) = (u32_at(buf, off + 4), u32_at(buf, off + 8)) else {
        return false;
    };
    if unpacked_sz == 0 || unpacked_sz > MAX_EZ0_UNPACKED_SIZE {
        return false;
    }
    if comp_sz == 0 || (comp_sz as usize) > size {
        return false;
    }
    true
}

/// Fast structural probe at offset `base` inside `buf`.
///
/// Returns `Some((num_entries, table_size, total_size, ez0_count, pack_count))` on success.
fn probe_vfs_at(buf: &[u8], base: usize) -> Option<(usize, usize, usize, usize, usize)> {
    let n = buf.len();
    if base.checked_add(24).is_none_or(|e| e > n) {
        return None;
    }
    if u32_at(buf, base).ok()? != 0 {
        return None;
    }
    let sz0 = u32_at(buf, base + 4).ok()? as usize;
    if !(MIN_TABLE_SIZE..=MAX_TABLE_SIZE).contains(&sz0) || (sz0 & 7) != 0 {
        return None;
    }
    if base.checked_add(sz0).is_none_or(|e| e > n) {
        return None;
    }
    let o1 = u32_at(buf, base + 8).ok()? as usize;
    let sz1 = u32_at(buf, base + 12).ok()? as usize;
    if o1 != sz0
        || sz1 == 0
        || base
            .checked_add(o1)
            .and_then(|v| v.checked_add(sz1))
            .is_none_or(|e| e > n)
    {
        return None;
    }

    let cnt = sz0 / 8;
    let slice = &buf[base..];
    let iter = magicpockets_table_spec(cnt - 1).iter(slice).ok()?;
    let mut prev_end = sz0;
    let mut ez0_cnt = 0usize;
    let mut pack_cnt = 0usize;
    let mut nonzero_cnt = 0usize;

    for item in iter {
        let view = item.ok()?;
        let oi = view.offset as usize;
        let szi = view.size as usize;
        if oi != prev_end {
            return None;
        }
        if szi > 0 {
            nonzero_cnt += 1;
        }
        if is_valid_ez0_header(slice, oi, szi) {
            ez0_cnt += 1;
        } else if szi >= 16 && &slice[oi..oi + 4] == b"PACK" {
            pack_cnt += 1;
        }
        prev_end = oi.checked_add(align_up_4(szi))?;
    }

    if nonzero_cnt < MIN_NONZERO_ENTRIES
        || ez0_cnt < 1
        || prev_end <= sz0.saturating_add(MIN_PAYLOAD_SPAN)
    {
        return None;
    }

    let total_size = slice.len().min(prev_end);
    Some((cnt, sz0, total_size, ez0_cnt, pack_cnt))
}

/// Parse a Magic Pockets VFS archive starting at offset `0` of `slice`.
pub fn parse(slice: &[u8]) -> Result<MagicPocketsVfsArchive> {
    let Some((cnt, sz0, total_size, ez0_cnt, pack_cnt)) = probe_vfs_at(slice, 0) else {
        return Err(Error::InvalidField {
            what: "magicpockets_vfs_header",
            value: 0,
        });
    };

    let views = magicpockets_table_spec(cnt - 1)
        .parse(&slice[..total_size])
        .map_err(|_| Error::InvalidField {
            what: "magicpockets_vfs_table",
            value: cnt as u64,
        })?;
    let mut entries = Vec::with_capacity(views.len());
    for view in views {
        let oi = view.offset as usize;
        let szi = view.size as usize;
        let payload_end = oi + szi;
        let aligned_end = oi + align_up_4(szi);
        let pad_end = aligned_end.min(total_size);
        let kind = if is_valid_ez0_header(slice, oi, szi) {
            if &slice[oi..oi + 4] == b"EZ00" {
                MagicPocketsEntryKind::Ez00
            } else {
                MagicPocketsEntryKind::Ez01
            }
        } else if szi >= 16 && &slice[oi..oi + 4] == b"PACK" {
            MagicPocketsEntryKind::Pack
        } else {
            MagicPocketsEntryKind::Raw
        };
        entries.push(MagicPocketsVfsEntry {
            file_id: view.index + 1,
            rel_offset: oi as u32,
            size: szi as u32,
            kind,
            payload: slice[oi..payload_end].to_vec(),
            pad: slice[payload_end..pad_end].to_vec(),
        });
    }

    Ok(MagicPocketsVfsArchive {
        num_entries: cnt,
        table_size: sz0,
        ez0_count: ez0_cnt,
        pack_count: pack_cnt,
        entries,
        consumed_end: total_size,
    })
}

/// Scan a GBA ROM image for `studio.magicpockets-vfs` archives.
pub fn scan_magicpockets_vfs(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let n = rom.len();
    let mut found = Vec::new();
    let mut p = 0usize;

    while p + 24 <= n {
        if rom[p] == 0
            && rom[p + 1] == 0
            && rom[p + 2] == 0
            && rom[p + 3] == 0
        {
            if let Some((_, _, total_size, _, _)) = probe_vfs_at(rom, p) {
                found.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_MAGICPOCKETS_VFS,
                    subkind: "magicpockets_vfs",
                    offset: p,
                    size: total_size,
                });
                p = align_up_4(p.saturating_add(total_size));
                continue;
            }
        }
        p += 4;
    }

    found
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Build a synthetic valid Magic Pockets VFS archive with 8 entries (including EZ00, PACK, and raw).
    pub(crate) fn make_valid_magicpockets_vfs() -> Vec<u8> {
        let mut ez00_payload = Vec::new();
        ez00_payload.extend_from_slice(b"EZ00");
        ez00_payload.extend_from_slice(&512u32.to_le_bytes()); // unpacked_size
        ez00_payload.extend_from_slice(&64u32.to_le_bytes()); // compressed_size
        ez00_payload.resize(64, 0xA5);

        let mut pack_payload = Vec::new();
        pack_payload.extend_from_slice(b"PACK");
        pack_payload.resize(512, 0x5A);

        let raw1 = vec![0x11u8; 257]; // unaligned length (tests 3-byte pad)
        let raw2 = vec![0x22u8; 300];
        let raw3 = vec![0x33u8; 128];
        let raw4 = vec![0x44u8; 64];
        let empty = Vec::new();

        let payloads = [ez00_payload, pack_payload, raw1, raw2, raw3, raw4, empty];
        let num_entries = payloads.len() + 1;
        let table_size = num_entries * 8;
        assert!(table_size >= MIN_TABLE_SIZE);

        let mut entries = Vec::new();
        let mut cur_off = table_size;
        for (i, data) in payloads.into_iter().enumerate() {
            let sz = data.len();
            let pad_len = align_up_4(sz) - sz;
            entries.push(MagicPocketsVfsEntry {
                file_id: i + 1,
                rel_offset: cur_off as u32,
                size: sz as u32,
                kind: MagicPocketsEntryKind::Raw,
                payload: data,
                pad: vec![0u8; pad_len],
            });
            cur_off += align_up_4(sz);
        }

        let archive = MagicPocketsVfsArchive {
            num_entries,
            table_size,
            ez0_count: 1,
            pack_count: 1,
            entries,
            consumed_end: cur_off,
        };
        archive.to_bytes().unwrap()
    }

    #[test]
    fn roundtrip_and_scan_synthetic_vfs() {
        let blob = make_valid_magicpockets_vfs();
        let mut rom = vec![0xFFu8; 0x2000];
        let base = 0x400;
        rom[base..base + blob.len()].copy_from_slice(&blob);

        let hits = scan_magicpockets_vfs(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].format_id, FORMAT_ID_MAGICPOCKETS_VFS);
        assert_eq!(hits[0].offset, base);
        assert_eq!(hits[0].size, blob.len());

        let parsed = parse(&rom[base..base + hits[0].size]).unwrap();
        assert_eq!(parsed.num_entries, 8);
        assert_eq!(parsed.ez0_count, 1);
        assert_eq!(parsed.pack_count, 1);
        assert_eq!(parsed.entry(1).unwrap().kind, MagicPocketsEntryKind::Ez00);
        assert_eq!(parsed.entry(2).unwrap().kind, MagicPocketsEntryKind::Pack);
        assert_eq!(parsed.entry(3).unwrap().kind, MagicPocketsEntryKind::Raw);
        assert_eq!(parsed.entry(3).unwrap().payload.len(), 257);
        assert_eq!(parsed.entry(3).unwrap().pad.len(), 3);
        assert!(parsed.entry(0).is_none());

        let repacked = parsed.to_bytes().unwrap();
        assert_eq!(repacked, blob);
    }

    #[test]
    fn rejects_archive_without_ez0_entry() {
        let mut blob = make_valid_magicpockets_vfs();
        // Corrupt the EZ00 magic at entry 1 (offset 64)
        blob[64..68].copy_from_slice(b"XXXX");
        assert!(parse(&blob).is_err());
        assert!(scan_magicpockets_vfs(&blob).is_empty());
    }

    #[test]
    fn rejects_broken_contiguous_packing() {
        let mut blob = make_valid_magicpockets_vfs();
        // Shift entry 2's rel_offset by +4 so it breaks ALIGN4(o1 + sz1)
        let o2 = u32_at(&blob, 16).unwrap();
        blob[16..20].copy_from_slice(&(o2 + 4).to_le_bytes());
        assert!(parse(&blob).is_err());
        assert!(scan_magicpockets_vfs(&blob).is_empty());
    }

    #[test]
    fn handles_eof_truncated_last_entry_padding() {
        let mut blob = make_valid_magicpockets_vfs();
        // Replace last entry (entry 7, currently 0 bytes) with a 5-byte payload whose
        // trailing 3 padding bytes are truncated at EOF.
        let mut parsed = parse(&blob).unwrap();
        let last = parsed.entries.last_mut().unwrap();
        last.payload = vec![0x77, 0x88, 0x99, 0xAA, 0xBB];
        last.size = 5;
        last.pad = Vec::new();
        let new_end = last.rel_offset as usize + 5;
        parsed.consumed_end = new_end;
        blob = parsed.to_bytes().unwrap();
        assert_eq!(blob.len(), new_end);

        let reparsed = parse(&blob).unwrap();
        assert_eq!(reparsed.consumed_end(), new_end);
        assert_eq!(reparsed.to_bytes().unwrap(), blob);
    }
}
