//! `JonFS1.1` / `JonFS1.2` binary-search-tree (BST) Virtual Filesystem archive parser
//! and ROM scanner (`archive.jonfs`).
//!
//! Layout (observed in Powerhead Games / Acclaim / Digital Eclipse GBA titles such as
//! `A2LE`, `AAYE`, `AKSE`, `BT6E`, and `BWVE`):
//! - `+0x00..+0x08`: 8-byte ASCII magic (`b"JonFS1.1"` or `b"JonFS1.2"`)
//! - `+0x08..+0x0C`: `u32` LE header checksum / build tag
//! - `+0x0C..+0x10`: `u32` LE `total_size` (full archive byte length)
//! - `+0x10..+0x14`: `u32` LE `file_count` (exact number of BST nodes)
//! - `+0x14..+0x1C`: two `u32` LE build timestamps
//! - `+0x1C..+0x20`: `u32` LE `root_offset` (relative to archive start, typically `0x30`)
//! - `+0x20..+0x30`: 16-byte NUL-terminated ASCII volume label
//!
//! Each BST node at `archive_start + node_offset`:
//! - `+0x00`: `left_child` (`u32` LE, `0` = null)
//! - `+0x04`: `right_child` (`u32` LE, `0` = null)
//! - `+0x08`: `file_size` (`u32` LE)
//! - `+0x0C`: `file_id` (`u32` LE)
//! - `+0x10`: NUL-terminated ASCII filename, padded to a 16-byte boundary via
//!   `((name_len / 16) + 1) * 16`
//! - `+0x10 + padded_name_len`: `file_size` bytes of payload data.

#![forbid(unsafe_code)]

use std::collections::HashSet;

use formatkit_core::{Error, Result};

use super::{DetectedFormatExtent, FORMAT_ID_JONFS};

/// 8-byte magic for JonFS v1.1 archives.
pub const JONFS_MAGIC_V11: &[u8; 8] = b"JonFS1.1";
/// 8-byte magic for JonFS v1.2 archives.
pub const JONFS_MAGIC_V12: &[u8; 8] = b"JonFS1.2";
/// Fixed archive header size (48 bytes).
pub const JONFS_HEADER_SIZE: usize = 0x30;
/// Maximum plausible file count in a single GBA JonFS archive.
const JONFS_MAX_FILES: usize = 65_536;
/// Maximum filename length in a JonFS node.
const JONFS_MAX_NAME_LEN: usize = 240;

/// Single file entry inside a parsed `JonFS` BST archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JonFsEntry {
    /// Node offset relative to archive start.
    pub node_offset: usize,
    /// Payload data offset relative to archive start.
    pub data_offset: usize,
    /// Payload byte length.
    pub data_size: usize,
    /// File identifier / hash word from node `+0x0C`.
    pub file_id: u32,
    /// ASCII filename from node `+0x10`.
    pub name: String,
}

/// Parsed `JonFS1.1` / `JonFS1.2` BST VFS archive (`archive.jonfs`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JonFsArchive {
    /// Version tag (`"JonFS1.1"` or `"JonFS1.2"`).
    pub version: String,
    /// Volume name from `+0x20..+0x30`.
    pub volume_name: String,
    /// Total archive byte length (`+0x0C`).
    pub total_size: usize,
    /// Root BST node offset (`+0x1C`).
    pub root_offset: usize,
    /// All validated file entries visited in BST traversal.
    pub entries: Vec<JonFsEntry>,
}

fn read_u32_le(buf: &[u8], off: usize) -> Option<u32> {
    let b = buf.get(off..off + 4)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// Parse and structurally validate a `JonFS1.1` / `JonFS1.2` archive at the start of `slice`.
///
/// Walks the entire binary search tree from `root_offset`, verifying acyclicity, exact
/// `file_count` node reachability, valid NUL-terminated ASCII filenames, and strict
/// payload bounds within `total_size`.
pub fn parse_jonfs(slice: &[u8]) -> Result<JonFsArchive> {
    if slice.len() < JONFS_HEADER_SIZE {
        return Err(Error::Truncated {
            offset: 0,
            needed: JONFS_HEADER_SIZE,
            available: slice.len(),
        });
    }
    let magic = &slice[..8];
    if magic != JONFS_MAGIC_V11 && magic != JONFS_MAGIC_V12 {
        return Err(Error::Malformed("invalid JonFS magic".into()));
    }
    let total_size = read_u32_le(slice, 0x0C).unwrap_or(0) as usize;
    let file_count = read_u32_le(slice, 0x10).unwrap_or(0) as usize;
    let root_offset = read_u32_le(slice, 0x1C).unwrap_or(0) as usize;

    if total_size < JONFS_HEADER_SIZE + 0x20 || total_size > slice.len() {
        return Err(Error::Malformed("JonFS total_size out of bounds".into()));
    }
    if file_count == 0 || file_count > JONFS_MAX_FILES {
        return Err(Error::Malformed("JonFS file_count out of range".into()));
    }
    if root_offset < JONFS_HEADER_SIZE
        || !root_offset.is_multiple_of(4)
        || root_offset + 0x20 > total_size
    {
        return Err(Error::Malformed("JonFS root_offset invalid".into()));
    }

    let vol_raw = &slice[0x20..0x30];
    let vol_len = vol_raw.iter().position(|&b| b == 0).unwrap_or(vol_raw.len());
    if !vol_raw[..vol_len].iter().all(|&b| (0x20..=0x7E).contains(&b)) {
        return Err(Error::Malformed("JonFS volume name not ASCII".into()));
    }
    let volume_name = String::from_utf8_lossy(&vol_raw[..vol_len]).into_owned();

    let archive = &slice[..total_size];
    let mut visited: HashSet<usize> = HashSet::with_capacity(file_count);
    let mut stack: Vec<usize> = Vec::with_capacity(64);
    let mut entries: Vec<JonFsEntry> = Vec::with_capacity(file_count);
    stack.push(root_offset);

    while let Some(cur) = stack.pop() {
        if !visited.insert(cur) {
            return Err(Error::Malformed("JonFS BST contains cycle".into()));
        }
        if visited.len() > file_count {
            return Err(Error::Malformed("JonFS BST exceeds file_count".into()));
        }
        if cur < JONFS_HEADER_SIZE || !cur.is_multiple_of(4) || cur + 0x20 > total_size {
            return Err(Error::Malformed("JonFS node offset out of bounds".into()));
        }

        let left = read_u32_le(archive, cur).unwrap_or(0) as usize;
        let right = read_u32_le(archive, cur + 4).unwrap_or(0) as usize;
        let data_size = read_u32_le(archive, cur + 8).unwrap_or(0) as usize;
        let file_id = read_u32_le(archive, cur + 12).unwrap_or(0);

        let name_start = cur + 0x10;
        let name_search_end = (name_start + JONFS_MAX_NAME_LEN).min(total_size);
        let Some(rel_nul) = archive[name_start..name_search_end]
            .iter()
            .position(|&b| b == 0)
        else {
            return Err(Error::Malformed("JonFS node missing NUL terminator".into()));
        };
        if rel_nul == 0 {
            return Err(Error::Malformed("JonFS node has empty filename".into()));
        }
        let name_bytes = &archive[name_start..name_start + rel_nul];
        if !name_bytes.iter().all(|&b| (0x20..=0x7E).contains(&b)) {
            return Err(Error::Malformed("JonFS filename contains non-ASCII".into()));
        }
        let padded_name_len = ((rel_nul / 16) + 1) * 16;
        let Some(data_offset) = name_start.checked_add(padded_name_len) else {
            return Err(Error::Malformed("JonFS data_offset overflow".into()));
        };
        let Some(data_end) = data_offset.checked_add(data_size) else {
            return Err(Error::Malformed("JonFS data_end overflow".into()));
        };
        if data_end > total_size {
            return Err(Error::Malformed("JonFS file payload exceeds total_size".into()));
        }

        entries.push(JonFsEntry {
            node_offset: cur,
            data_offset,
            data_size,
            file_id,
            name: String::from_utf8_lossy(name_bytes).into_owned(),
        });

        if right != 0 {
            stack.push(right);
        }
        if left != 0 {
            stack.push(left);
        }
    }

    if visited.len() != file_count {
        return Err(Error::Malformed(
            "JonFS reachable node count does not match file_count".into(),
        ));
    }

    Ok(JonFsArchive {
        version: String::from_utf8_lossy(magic).into_owned(),
        volume_name,
        total_size,
        root_offset,
        entries,
    })
}

/// Scan `rom` for validated `JonFS1.1` / `JonFS1.2` BST VFS archives (`archive.jonfs`).
pub fn scan_jonfs(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut out = Vec::new();
    if rom.len() < JONFS_HEADER_SIZE + 0x20 {
        return out;
    }

    let mut pos = 0usize;
    while pos + JONFS_HEADER_SIZE <= rom.len() {
        let Some(rel) = rom[pos..].windows(5).position(|w| w == b"JonFS") else {
            break;
        };
        let off = pos + rel;
        if let Ok(arc) = parse_jonfs(&rom[off..]) {
            let size = arc.total_size;
            out.push(DetectedFormatExtent {
                offset: off,
                size,
                format_id: FORMAT_ID_JONFS,
                subkind: "jonfs_bst",
            });
            pos = off.saturating_add(size);
        } else {
            pos = off + 5;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_synthetic_jonfs(magic: &[u8; 8]) -> Vec<u8> {
        let mut buf = vec![0u8; 0x30];
        buf[0..8].copy_from_slice(magic);
        buf[0x20..0x29].copy_from_slice(b"test_pack");

        // Node 0 at 0x30 ("b.bin", left=Node1, right=Node2)
        let n0_off = buf.len();
        let n0_name = b"b.bin\0";
        let n0_pad = 16usize;
        let n0_data = b"HELLO_WORLD!";
        buf.extend_from_slice(&0u32.to_le_bytes()); // left placeholder
        buf.extend_from_slice(&0u32.to_le_bytes()); // right placeholder
        buf.extend_from_slice(&(n0_data.len() as u32).to_le_bytes());
        buf.extend_from_slice(&0x1111_2222u32.to_le_bytes());
        buf.extend_from_slice(n0_name);
        buf.resize(n0_off + 0x10 + n0_pad, 0);
        buf.extend_from_slice(n0_data);
        while !buf.len().is_multiple_of(16) {
            buf.push(0);
        }

        // Node 1 ("a.bin")
        let n1_off = buf.len();
        let n1_data = b"ALPHA";
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&(n1_data.len() as u32).to_le_bytes());
        buf.extend_from_slice(&0x3333_4444u32.to_le_bytes());
        buf.extend_from_slice(b"a.bin\0");
        buf.resize(n1_off + 0x10 + 16, 0);
        buf.extend_from_slice(n1_data);
        while !buf.len().is_multiple_of(16) {
            buf.push(0);
        }

        // Node 2 ("c.bin")
        let n2_off = buf.len();
        let n2_data = b"CHARLIE";
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&(n2_data.len() as u32).to_le_bytes());
        buf.extend_from_slice(&0x5555_6666u32.to_le_bytes());
        buf.extend_from_slice(b"c.bin\0");
        buf.resize(n2_off + 0x10 + 16, 0);
        buf.extend_from_slice(n2_data);
        while !buf.len().is_multiple_of(16) {
            buf.push(0);
        }

        // Patch Node 0 left/right and header fields
        buf[n0_off..n0_off + 4].copy_from_slice(&(n1_off as u32).to_le_bytes());
        buf[n0_off + 4..n0_off + 8].copy_from_slice(&(n2_off as u32).to_le_bytes());
        let total = buf.len() as u32;
        buf[0x0C..0x10].copy_from_slice(&total.to_le_bytes());
        buf[0x10..0x14].copy_from_slice(&3u32.to_le_bytes());
        buf[0x1C..0x20].copy_from_slice(&(n0_off as u32).to_le_bytes());
        buf
    }

    #[test]
    fn parses_and_scans_valid_jonfs_v12_and_v11() {
        for magic in [JONFS_MAGIC_V11, JONFS_MAGIC_V12] {
            let arc_bytes = build_synthetic_jonfs(magic);
            let parsed = parse_jonfs(&arc_bytes).expect("valid JonFS must parse");
            assert_eq!(parsed.entries.len(), 3);
            assert_eq!(parsed.volume_name, "test_pack");
            assert_eq!(parsed.total_size, arc_bytes.len());

            // Embed after a decoy "JonFS1.2" string in code
            let mut rom = vec![0u8; 0x100];
            rom[0x20..0x28].copy_from_slice(magic);
            let base = rom.len();
            rom.extend_from_slice(&arc_bytes);
            let hits = scan_jonfs(&rom);
            assert_eq!(hits.len(), 1);
            assert_eq!(hits[0].offset, base);
            assert_eq!(hits[0].size, arc_bytes.len());
            assert_eq!(hits[0].format_id, FORMAT_ID_JONFS);
        }
    }

    #[test]
    fn rejects_cyclic_bst_and_truncated_archive() {
        let mut bad = build_synthetic_jonfs(JONFS_MAGIC_V12);
        // Point node 0 left child back to node 0 (cycle)
        bad[0x30..0x34].copy_from_slice(&0x30u32.to_le_bytes());
        assert!(parse_jonfs(&bad).is_err());

        let trunc = build_synthetic_jonfs(JONFS_MAGIC_V12);
        assert!(parse_jonfs(&trunc[..trunc.len() - 4]).is_err());
    }
}
