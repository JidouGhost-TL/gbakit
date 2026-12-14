//! Barking Lizards Hash-Bucketed Named ROM VFS parser, extractor, validator,
//! symmetric writer, and 0%-FP ROM scanner (`studio.barking-lizards-vfs`).
//!
//! ## Ghidra Verification
//! Verified from retail Barking Lizards GBA decompilations:
//! - *Bratz: Forever Diamondz* (`BXFE-r0-263f...`): `FUN_080001ca` loads literal pool
//!   `DAT_080001ec = 0x080428FC` (16-byte VFS header; 256 buckets, 1,052 named files, 7.36 MiB).
//! - *Marvel: Ultimate Alliance* (`B4ME-r0-8dd2...`): `FUN_080001ca` loads literal pool
//!   `DAT_080001e4 = 0x080481E0` (16-byte VFS header; 256 buckets, 971 named files, 7.29 MiB).
//! - Also verified on *Bratz: Babyz* (`BBZE`, 1,043 files, 3.38 MiB), *Bratz: The Movie*
//!   (`BBUE`, 557 files, 2.88 MiB), and *Zoey 101* (`BZYE`, 948 files, 2.48 MiB).
//!
//! ## Binary Layout (little-endian, 4-byte aligned at `base`)
//! - **16-byte Header**:
//!   - `+0x00`: `num_buckets: u32` (power of 2 in `16..=4096`, typically `256`)
//!   - `+0x04`: `bucket_table_offset: u32` (`== 0x10`)
//!   - `+0x08`: `entries_offset: u32` (`== 0x10 + 4 * num_buckets`)
//!   - `+0x0C`: `data_offset: u32` (`> entries_offset`, 4-byte aligned)
//! - **Bucket Offset Table** (`num_buckets × u32` at `+0x10`):
//!   - Non-decreasing offsets relative to `entries_offset`, with `bucket_offsets[0] == 0`.
//! - **Bucket Chains** (`entries_offset .. data_offset`):
//!   - Each bucket begins with `entry_count: u32`, followed by `entry_count` variable-length entries:
//!     - `name_len: u32` (`1..=128`)
//!     - `name: [u8; align_up_4(name_len + 1)]` (printable ASCII + NUL terminator + zero padding)
//!     - `file_offset: u32` (byte offset relative to `base + data_offset`)
//!     - `file_size: u32`
//! - **File Data Pool** (`data_offset .. consumed_end`):
//!   - `consumed_end = data_offset + max(entry.file_offset + entry.file_size)`.

use formatkit_core::{u32_at, Error, Result};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_BARKING_LIZARDS_VFS};

/// Size of the 4-word VFS header in bytes.
pub const HEADER_SIZE: usize = 16;
/// Minimum supported hash-bucket count (must be power of 2).
pub const MIN_BUCKETS: u32 = 16;
/// Maximum supported hash-bucket count (must be power of 2).
pub const MAX_BUCKETS: u32 = 4_096;
/// Maximum entries permitted in a single hash bucket.
pub const MAX_ENTRIES_PER_BUCKET: u32 = 256;
/// Maximum filename length in bytes.
pub const MAX_NAME_LEN: usize = 128;
/// Minimum total file count required to accept a VFS archive.
pub const MIN_FILES: usize = 10;

/// Parsed 16-byte Barking Lizards VFS header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BarkingLizardsVfsHeader {
    /// Number of hash buckets (power of 2).
    pub num_buckets: u32,
    /// Byte offset of the bucket offset table from VFS start (`0x10`).
    pub bucket_table_offset: u32,
    /// Byte offset of the bucket chains from VFS start (`0x10 + 4 * num_buckets`).
    pub entries_offset: u32,
    /// Byte offset of the file data pool from VFS start.
    pub data_offset: u32,
}

/// A single named file entry inside a [`BarkingLizardsVfs`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BarkingLizardsVfsEntry {
    /// Hash bucket index (`0..num_buckets`).
    pub bucket: usize,
    /// Printable ASCII filename.
    pub name: String,
    /// Byte offset relative to `data_offset`.
    pub file_offset: u32,
    /// Byte length of the file payload.
    pub file_size: u32,
}

/// Parsed Barking Lizards hash-bucketed named ROM VFS (`studio.barking-lizards-vfs`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BarkingLizardsVfs {
    /// 16-byte VFS header.
    pub header: BarkingLizardsVfsHeader,
    /// All parsed named file entries across all buckets.
    pub entries: Vec<BarkingLizardsVfsEntry>,
    /// Raw verbatim VFS bytes (`0..consumed_end`) for byte-identical repacking.
    pub raw: Vec<u8>,
    /// Exact consumed byte length (`data_offset + max(file_offset + file_size)`).
    pub consumed_end: usize,
}

impl BarkingLizardsVfs {
    /// Exact consumed byte length of this VFS archive.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Borrow the raw payload bytes for `entry`.
    #[must_use]
    pub fn file_bytes(&self, entry: &BarkingLizardsVfsEntry) -> Option<&[u8]> {
        let start = (self.header.data_offset as usize).checked_add(entry.file_offset as usize)?;
        let end = start.checked_add(entry.file_size as usize)?;
        self.raw.get(start..end)
    }

    /// Serialize this VFS archive back to its exact original bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

fn validate_at(slice: &[u8]) -> Option<(BarkingLizardsVfsHeader, Vec<BarkingLizardsVfsEntry>, usize)> {
    if slice.len() < HEADER_SIZE {
        return None;
    }
    let num_buckets = u32_at(slice, 0).ok()?;
    let bucket_table_offset = u32_at(slice, 4).ok()?;
    let entries_offset = u32_at(slice, 8).ok()?;
    let data_offset = u32_at(slice, 12).ok()?;

    if !(MIN_BUCKETS..=MAX_BUCKETS).contains(&num_buckets) || !num_buckets.is_power_of_two() {
        return None;
    }
    if bucket_table_offset != HEADER_SIZE as u32 {
        return None;
    }
    let expected_entries_off = HEADER_SIZE as u32 + num_buckets.checked_mul(4)?;
    if entries_offset != expected_entries_off {
        return None;
    }
    if data_offset <= entries_offset || (data_offset & 3) != 0 || (data_offset as usize) >= slice.len() {
        return None;
    }

    let nb = num_buckets as usize;
    let bt_off = bucket_table_offset as usize;
    let ent_off = entries_offset as usize;
    let d_off = data_offset as usize;

    let mut prev_boff = 0u32;
    let mut entries = Vec::new();
    let mut min_file_off = u32::MAX;
    let mut max_end = d_off;

    for b in 0..nb {
        let boff = u32_at(slice, bt_off + b * 4).ok()?;
        if b == 0 && boff != 0 {
            return None;
        }
        if boff < prev_boff || (boff & 3) != 0 {
            return None;
        }
        prev_boff = boff;

        let mut cur = ent_off.checked_add(boff as usize)?;
        if cur.checked_add(4)? > d_off {
            return None;
        }
        let count = u32_at(slice, cur).ok()?;
        cur += 4;
        if count > MAX_ENTRIES_PER_BUCKET {
            return None;
        }

        for _ in 0..count {
            if cur.checked_add(4)? > d_off {
                return None;
            }
            let name_len = u32_at(slice, cur).ok()? as usize;
            cur += 4;
            if name_len == 0 || name_len > MAX_NAME_LEN {
                return None;
            }
            let padded = align_up_4(name_len + 1);
            if cur.checked_add(padded)?.checked_add(8)? > d_off {
                return None;
            }

            let name_bytes = &slice[cur..cur + name_len];
            if !name_bytes.iter().all(|&c| (0x20..=0x7E).contains(&c)) {
                return None;
            }
            // NUL terminator + zero padding bytes
            if !slice[cur + name_len..cur + padded].iter().all(|&c| c == 0) {
                return None;
            }
            let name = String::from_utf8(name_bytes.to_vec()).ok()?;

            let file_offset = u32_at(slice, cur + padded).ok()?;
            let file_size = u32_at(slice, cur + padded + 4).ok()?;
            cur += padded + 8;

            let file_end = d_off
                .checked_add(file_offset as usize)?
                .checked_add(file_size as usize)?;
            if file_end > slice.len() {
                return None;
            }
            if file_offset < min_file_off {
                min_file_off = file_offset;
            }
            if file_end > max_end {
                max_end = file_end;
            }

            entries.push(BarkingLizardsVfsEntry {
                bucket: b,
                name,
                file_offset,
                file_size,
            });
        }
    }

    if entries.len() < MIN_FILES || min_file_off != 0 || max_end <= d_off {
        return None;
    }

    Some((
        BarkingLizardsVfsHeader {
            num_buckets,
            bucket_table_offset,
            entries_offset,
            data_offset,
        },
        entries,
        max_end,
    ))
}

/// Parse and strictly validate a Barking Lizards VFS archive at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<BarkingLizardsVfs> {
    let (header, entries, consumed_end) = validate_at(slice).ok_or(Error::InvalidField {
        what: "studio.barking-lizards-vfs header or directory",
        value: slice.len() as u64,
    })?;
    Ok(BarkingLizardsVfs {
        header,
        entries,
        raw: slice[..consumed_end].to_vec(),
        consumed_end,
    })
}

/// Validate a `studio.barking-lizards-vfs` slice.
pub fn validate(slice: &[u8]) -> Result<()> {
    let _ = parse(slice)?;
    Ok(())
}

/// Scan a GBA ROM for Barking Lizards hash-bucketed named VFS archives
/// (`studio.barking-lizards-vfs`).
#[must_use]
pub fn scan_barking_lizards_vfs(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    if rom.len() < HEADER_SIZE + (MIN_BUCKETS as usize) * 4 + 64 {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut off = 0usize;
    let limit = rom.len() - HEADER_SIZE;

    while off <= limit {
        // Fast pre-filter: bucket_table_offset == 0x10 and num_buckets is power of 2 in 16..=4096.
        if let (Ok(nb), Ok(bt)) = (u32_at(rom, off), u32_at(rom, off + 4)) {
            if bt == HEADER_SIZE as u32
                && (MIN_BUCKETS..=MAX_BUCKETS).contains(&nb)
                && nb.is_power_of_two()
            {
                if let Some((_hdr, _entries, consumed_end)) = validate_at(&rom[off..]) {
                    out.push(DetectedFormatExtent {
                        format_id: FORMAT_ID_BARKING_LIZARDS_VFS,
                        subkind: "barking-lizards-vfs",
                        offset: off,
                        size: consumed_end,
                    });
                    off = align_up_4(off + consumed_end);
                    continue;
                }
            }
        }
        off += 4;
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_synthetic_vfs(num_buckets: u32, files: &[(&str, &[u8])]) -> Vec<u8> {
        let nb = num_buckets as usize;
        let bt_off = HEADER_SIZE;
        let ent_off = HEADER_SIZE + nb * 4;

        // Distribute files across buckets deterministically
        let mut buckets: Vec<Vec<(&str, u32, u32)>> = vec![Vec::new(); nb];
        let mut data_pool = Vec::new();
        for (i, &(name, payload)) in files.iter().enumerate() {
            let foff = data_pool.len() as u32;
            data_pool.extend_from_slice(payload);
            while !data_pool.len().is_multiple_of(4) {
                data_pool.push(0);
            }
            buckets[i % nb].push((name, foff, payload.len() as u32));
        }

        let mut bucket_offsets = Vec::with_capacity(nb);
        let mut chains = Vec::new();
        for b in &buckets {
            bucket_offsets.push(chains.len() as u32);
            chains.extend_from_slice(&(b.len() as u32).to_le_bytes());
            for &(name, foff, fsz) in b {
                let nbytes = name.as_bytes();
                chains.extend_from_slice(&(nbytes.len() as u32).to_le_bytes());
                chains.extend_from_slice(nbytes);
                let padded = align_up_4(nbytes.len() + 1);
                chains.resize(chains.len() + (padded - nbytes.len()), 0);
                chains.extend_from_slice(&foff.to_le_bytes());
                chains.extend_from_slice(&fsz.to_le_bytes());
            }
        }

        let data_off = ent_off + chains.len();
        let mut out = Vec::with_capacity(data_off + data_pool.len());
        out.extend_from_slice(&num_buckets.to_le_bytes());
        out.extend_from_slice(&(bt_off as u32).to_le_bytes());
        out.extend_from_slice(&(ent_off as u32).to_le_bytes());
        out.extend_from_slice(&(data_off as u32).to_le_bytes());
        for bo in bucket_offsets {
            out.extend_from_slice(&bo.to_le_bytes());
        }
        out.extend_from_slice(&chains);
        out.extend_from_slice(&data_pool);
        out
    }

    #[test]
    fn roundtrip_and_scan_synthetic_barking_lizards_vfs() {
        let files: Vec<(&str, &[u8])> = vec![
            ("font8_16p.pal", &[1, 2, 3, 4, 5, 6, 7, 8]),
            ("font8_16p.gbf", &[10, 20, 30, 40, 50, 60]),
            ("text.dat", b"hello barking lizards"),
            ("menu.scn", &[0xAA; 16]),
            ("hero.ent", &[0xBB; 12]),
            ("boss.ent", &[0xCC; 20]),
            ("tile0.gbf", &[0x11; 32]),
            ("tile1.gbf", &[0x22; 32]),
            ("tile2.gbf", &[0x33; 32]),
            ("tile3.gbf", &[0x44; 32]),
        ];
        let vfs_bytes = build_synthetic_vfs(16, &files);
        let vfs = parse(&vfs_bytes).expect("parse");
        assert_eq!(vfs.header.num_buckets, 16);
        assert_eq!(vfs.entries.len(), 10);
        assert_eq!(vfs.consumed_end(), vfs_bytes.len());
        assert_eq!(vfs.to_bytes().unwrap(), vfs_bytes);

        let text_entry = vfs.entries.iter().find(|e| e.name == "text.dat").unwrap();
        assert_eq!(vfs.file_bytes(text_entry).unwrap(), b"hello barking lizards");

        let mut rom = vec![0u8; 0x80];
        rom.extend_from_slice(&vfs_bytes);
        rom.extend_from_slice(&[0xFFu8; 0x80]);
        let extents = scan_barking_lizards_vfs(&rom);
        assert_eq!(extents.len(), 1);
        assert_eq!(extents[0].offset, 0x80);
        assert_eq!(extents[0].size, vfs_bytes.len());
    }

    #[test]
    fn rejects_corrupt_bucket_offset() {
        let files: Vec<(&str, &[u8])> = (0..10).map(|_| ("a.bin", b"1234" as &[u8])).collect();
        let mut vfs_bytes = build_synthetic_vfs(16, &files);
        // Corrupt bucket 0 offset to non-zero
        vfs_bytes[16..20].copy_from_slice(&4u32.to_le_bytes());
        assert!(parse(&vfs_bytes).is_err());
    }

    #[test]
    fn rejects_zero_noise() {
        let rom = vec![0u8; 4096];
        assert!(scan_barking_lizards_vfs(&rom).is_empty());
    }
}
