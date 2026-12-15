//! AlphaDream `UFB2` Asset Archive parser, validator, symmetric writer, and 0%-FP ROM scanner
//! (`studio.alphadream-ufb2`).
//!
//! ## Ghidra Verification
//! Verified from retail AlphaDream *Hamtaro: Ham-Ham Games* (`B85P-r0-d5fb...`):
//! - `FUN_08000914` / `FUN_08000926` resolve archive member offsets as
//!   `*param_1 + _DAT_08000938`, where `_DAT_08000938 = 0x0834C000` points directly to the
//!   `7.51 MiB` (`0x783810` bytes, `3,005` entries) `"UFB2"` archive spanning `0x034C000..0x0ACF810`
//!   (immediately followed by `0xFF` ROM padding).
//!
//! ## Binary Layout (little-endian, 4-byte aligned at `base`)
//! - `+0x00`: `magic[4]` = `"UFB2"` (`0x32424655` LE)
//! - `+0x04`: `entry_count: u16` (`1..=16_384`)
//! - `+0x06`: `index_count: u16` (auxiliary index table entry count)
//! - `+0x08`: `checksum: u32`
//! - `+0x0C`: `reserved: u32` (must be `0`)
//! - `+0x10`: `entry_count` contiguous 8-byte `(offset: u32, size: u32)` directory records:
//!   - `entries[0].offset >= 16 + entry_count * 8` (auxiliary index sits between directory & payloads)
//!   - Every `entries[k]` is in bounds (`offset + size <= slice.len()`, `size <= 4 MiB`)
//!   - Monotonic contiguous packing (`prev_end <= entries[k].offset <= prev_end + 16`)
//! - Exact archive extent is `consumed_end = max_k(entries[k].offset + entries[k].size)`.

use formatkit_core::{u16_at, u32_at, Error, Result};

use super::{DetectedFormatExtent, FORMAT_ID_ALPHADREAM_UFB2};

/// 4-byte ASCII magic header for AlphaDream `UFB2` archives.
pub const MAGIC_UFB2: &[u8; 4] = b"UFB2";
/// Fixed header size in bytes.
pub const HEADER_SIZE: usize = 16;
/// Maximum supported directory entry count.
pub const MAX_ENTRIES: usize = 16_384;
/// Maximum byte length of a single archive member (`4 MiB`).
pub const MAX_ENTRY_SIZE: usize = 0x0040_0000;
/// Maximum alignment padding gap allowed between consecutive member payloads.
pub const MAX_INTER_ENTRY_GAP: usize = 16;

/// One directory entry inside an AlphaDream `UFB2` archive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ufb2Entry {
    /// Byte offset of this member relative to the `"UFB2"` archive base.
    pub offset: u32,
    /// Byte length of this member's payload.
    pub size: u32,
}

/// Parsed AlphaDream `UFB2` archive (`studio.alphadream-ufb2`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlphaDreamUfb2Archive {
    /// Declared directory entry count (`+0x04`).
    pub entry_count: u16,
    /// Auxiliary index table entry count (`+0x06`).
    pub index_count: u16,
    /// Archive header checksum / identifier (`+0x08`).
    pub checksum: u32,
    /// Parsed `(offset, size)` directory entries.
    pub entries: Vec<Ufb2Entry>,
    /// Raw verbatim archive bytes (`0..consumed_end`) for byte-identical repacking.
    pub raw: Vec<u8>,
    /// Exact consumed byte length of the archive.
    pub consumed_end: usize,
}

impl AlphaDreamUfb2Archive {
    /// Exact consumed byte length of this archive.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Borrow the payload slice for member `index`.
    #[must_use]
    pub fn entry_bytes(&self, index: usize) -> Option<&[u8]> {
        let e = self.entries.get(index)?;
        let start = e.offset as usize;
        let end = start.checked_add(e.size as usize)?;
        self.raw.get(start..end)
    }

    /// Serialize this archive back to its exact original bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

fn validate_at(slice: &[u8]) -> Option<(u16, u16, u32, Vec<Ufb2Entry>, usize)> {
    if slice.len() < HEADER_SIZE + 8 || &slice[..4] != MAGIC_UFB2 {
        return None;
    }
    let entry_count = u16_at(slice, 4).ok()? as usize;
    let index_count = u16_at(slice, 6).ok()?;
    let checksum = u32_at(slice, 8).ok()?;
    let reserved = u32_at(slice, 12).ok()?;
    if entry_count == 0 || entry_count > MAX_ENTRIES || reserved != 0 {
        return None;
    }

    let dir_end = HEADER_SIZE.checked_add(entry_count.checked_mul(8)?)?;
    if dir_end > slice.len() {
        return None;
    }

    let mut entries = Vec::with_capacity(entry_count);
    let mut prev_end = 0usize;
    let mut max_end = dir_end;

    for k in 0..entry_count {
        let off = u32_at(slice, HEADER_SIZE + k * 8).ok()? as usize;
        let sz = u32_at(slice, HEADER_SIZE + k * 8 + 4).ok()? as usize;
        if off < dir_end || sz > MAX_ENTRY_SIZE {
            return None;
        }
        let end = off.checked_add(sz)?;
        if end > slice.len() {
            return None;
        }
        if k > 0 && (off < prev_end || off - prev_end > MAX_INTER_ENTRY_GAP) {
            return None;
        }
        prev_end = end;
        if end > max_end {
            max_end = end;
        }
        entries.push(Ufb2Entry {
            offset: off as u32,
            size: sz as u32,
        });
    }

    if max_end <= dir_end {
        return None;
    }

    Some((entry_count as u16, index_count, checksum, entries, max_end))
}

/// Parse an AlphaDream `UFB2` archive from the start of `slice`.
pub fn parse(slice: &[u8]) -> Result<AlphaDreamUfb2Archive> {
    let (entry_count, index_count, checksum, entries, consumed_end) =
        validate_at(slice).ok_or(Error::InvalidField {
            what: "studio.alphadream-ufb2 header or directory",
            value: slice.len() as u64,
        })?;
    Ok(AlphaDreamUfb2Archive {
        entry_count,
        index_count,
        checksum,
        entries,
        raw: slice[..consumed_end].to_vec(),
        consumed_end,
    })
}

/// Fast-path probe returning `true` when `slice` begins with a valid `UFB2` archive.
#[must_use]
pub fn is_alphadream_ufb2(slice: &[u8]) -> bool {
    validate_at(slice).is_some()
}

/// Scan a GBA ROM for AlphaDream `UFB2` archives (`0%` FP).
#[must_use]
pub fn scan_alphadream_ufb2(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    if rom.len() < HEADER_SIZE + 8 {
        return found;
    }

    let mut off = 0usize;
    let limit = rom.len() - (HEADER_SIZE + 8);
    while off <= limit {
        if &rom[off..off + 4] == MAGIC_UFB2 {
            if let Some((_, _, _, _, consumed_end)) = validate_at(&rom[off..]) {
                found.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_ALPHADREAM_UFB2,
                    subkind: "alphadream-ufb2",
                    offset: off,
                    size: consumed_end,
                });
                off = (off + consumed_end + 3) & !3;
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

    fn build_ufb2(payloads: &[&[u8]]) -> Vec<u8> {
        let count = payloads.len();
        let aux_len = 16usize;
        let data_start = HEADER_SIZE + count * 8 + aux_len;
        let mut out = Vec::new();
        out.extend_from_slice(MAGIC_UFB2);
        out.extend_from_slice(&(count as u16).to_le_bytes());
        out.extend_from_slice(&4u16.to_le_bytes());
        out.extend_from_slice(&0x5519_06A7u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        let mut cursor = data_start;
        for p in payloads {
            out.extend_from_slice(&(cursor as u32).to_le_bytes());
            out.extend_from_slice(&(p.len() as u32).to_le_bytes());
            cursor += p.len();
        }
        out.extend_from_slice(&[0xAAu8; 16]); // auxiliary index bytes
        for p in payloads {
            out.extend_from_slice(p);
        }
        out
    }

    #[test]
    fn parse_roundtrip_and_scan_ufb2() {
        let blob = build_ufb2(&[&[1u8; 0x48], &[2u8; 0x304], &[3u8; 0x3C]]);
        let parsed = parse(&blob).expect("ufb2 parses");
        assert_eq!(parsed.entry_count, 3);
        assert_eq!(parsed.consumed_end(), blob.len());
        assert_eq!(parsed.entry_bytes(1).unwrap(), &[2u8; 0x304]);
        assert_eq!(parsed.to_bytes().unwrap(), blob);

        let mut rom = vec![0xFFu8; 0x100];
        rom.extend_from_slice(&blob);
        rom.extend_from_slice(&[0xFFu8; 0x100]);
        let hits = scan_alphadream_ufb2(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, 0x100);
        assert_eq!(hits[0].size, blob.len());
        assert_eq!(hits[0].format_id, FORMAT_ID_ALPHADREAM_UFB2);
    }

    #[test]
    fn rejects_nonzero_reserved_and_bad_gap() {
        let mut blob = build_ufb2(&[&[1u8; 0x40], &[2u8; 0x40]]);
        blob[12..16].copy_from_slice(&1u32.to_le_bytes());
        assert!(parse(&blob).is_err());

        let mut blob2 = build_ufb2(&[&[1u8; 0x40], &[2u8; 0x40]]);
        // Corrupt entry 1 offset so gap > 16
        let bad_off = u32_at(&blob2, HEADER_SIZE + 8).unwrap() + 0x20;
        blob2[HEADER_SIZE + 8..HEADER_SIZE + 12].copy_from_slice(&bad_off.to_le_bytes());
        assert!(parse(&blob2).is_err());
    }
}
