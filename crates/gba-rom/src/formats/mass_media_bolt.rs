//! Mass Media `"BOLT"` VFS archive parser and ROM scanner (`archive.mass-media-bolt`).
//!
//! Used across Mass Media GBA titles (Rock 'N Roll Racing, Pac-Man Collection,
//! Blackthorne, The Lost Vikings).
//!
//! ## Container Layout
//! - `0..4`: magic `b"BOLT"`
//! - `4..8`: build/timestamp identifier (`u32 LE`)
//! - `8`: `version_hi: u8`
//! - `9`: `version_lo: u8`
//! - `10`: `format_tag: u8` — `0x65` (`'e'`, v1: group `size` excludes its leaf table)
//!   or `0x66` (`'f'`, v2: group `size` includes its leaf table)
//! - `11`: `group_count: u8` (`1..=64`)
//! - `12..16`: `total_size: u32 LE` (exact archive byte length)
//! - `16 .. 16 + group_count * 16`: root group descriptors (`16 B` each):
//!   `(flags: u32 LE, size: u32 LE, rel_offset: u32 LE, reserved: u32 LE == 0)`
//!   where `entry_count = if (flags >> 24) == 0 { 256 } else { flags >> 24 }`.
//! - At `base + group.rel_offset`: `entry_count` 16-byte leaf descriptors
//!   `(flags: u32 LE, size: u32 LE, rel_offset: u32 LE, name_hash: u32 LE)`
//!   pointing to payloads relative to `base`.

use formatkit_core::{u32_at, Error, Result};

use super::{DetectedFormatExtent, FORMAT_ID_MASS_MEDIA_BOLT};

/// 4-byte magic for Mass Media BOLT archives.
pub const MAGIC_MASS_MEDIA_BOLT: [u8; 4] = *b"BOLT";

/// Header size in bytes.
pub const BOLT_HEADER_LEN: usize = 16;

/// Size of each root group or leaf descriptor in bytes.
pub const BOLT_ENTRY_LEN: usize = 16;

const MAX_GROUP_COUNT: usize = 64;
const MIN_ARCHIVE_SIZE: usize = 0x200;

/// BOLT container format version tag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoltFormatTag {
    /// `'e'` (`0x65`): group `size` excludes its `entry_count * 16` leaf directory table.
    V1,
    /// `'f'` (`0x66`): group `size` includes its `entry_count * 16` leaf directory table.
    V2,
}

/// One leaf asset entry inside a BOLT group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BoltLeafEntry {
    /// Raw 32-bit flags/type word.
    pub flags: u32,
    /// Payload size in bytes.
    pub size: usize,
    /// Payload offset relative to the start of the BOLT archive.
    pub rel_offset: usize,
    /// 32-bit asset name hash.
    pub name_hash: u32,
}

/// One root group inside a BOLT archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoltGroup {
    /// Raw 32-bit group flags word.
    pub flags: u32,
    /// Number of leaf descriptors in this group (`1..=256`).
    pub entry_count: usize,
    /// Group offset relative to the start of the BOLT archive.
    pub rel_offset: usize,
    /// Declared group size field from the root descriptor.
    pub declared_size: usize,
    /// Total byte span occupied by this group (directory + payloads).
    pub total_span: usize,
    /// Parsed leaf descriptors.
    pub leaves: Vec<BoltLeafEntry>,
}

/// Parsed Mass Media BOLT VFS archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MassMediaBoltArchive {
    /// Build/timestamp identifier from header bytes `4..8`.
    pub build_id: u32,
    /// Version high byte (`header[8]`).
    pub version_hi: u8,
    /// Version low byte (`header[9]`).
    pub version_lo: u8,
    /// Container format version (`V1` `'e'` or `V2` `'f'`).
    pub format_tag: BoltFormatTag,
    /// Total archive byte length (`header[12..16]`).
    pub total_size: usize,
    /// Root groups in order.
    pub groups: Vec<BoltGroup>,
}

/// Parse and structurally verify a Mass Media BOLT archive starting at `data[0]`.
pub fn parse_mass_media_bolt(data: &[u8]) -> Result<MassMediaBoltArchive> {
    if data.len() < BOLT_HEADER_LEN + BOLT_ENTRY_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: BOLT_HEADER_LEN + BOLT_ENTRY_LEN,
            available: data.len(),
        });
    }
    if data[..4] != MAGIC_MASS_MEDIA_BOLT {
        return Err(Error::InvalidField {
            what: "Mass Media BOLT magic",
            value: u64::from(u32_at(data, 0)?),
        });
    }

    let build_id = u32_at(data, 4)?;
    let version_hi = data[8];
    let version_lo = data[9];
    let format_tag = match data[10] {
        0x65 => BoltFormatTag::V1,
        0x66 => BoltFormatTag::V2,
        other => {
            return Err(Error::InvalidField {
                what: "Mass Media BOLT format tag",
                value: u64::from(other),
            });
        }
    };
    let group_count = usize::from(data[11]);
    if group_count == 0 || group_count > MAX_GROUP_COUNT {
        return Err(Error::InvalidField {
            what: "Mass Media BOLT group_count",
            value: group_count as u64,
        });
    }
    let total_size = u32_at(data, 12)? as usize;
    if total_size < MIN_ARCHIVE_SIZE || total_size > data.len() {
        return Err(Error::InvalidField {
            what: "Mass Media BOLT total_size",
            value: total_size as u64,
        });
    }

    let root_table_end = BOLT_HEADER_LEN + group_count * BOLT_ENTRY_LEN;
    if root_table_end > total_size {
        return Err(Error::Truncated {
            offset: BOLT_HEADER_LEN,
            needed: group_count * BOLT_ENTRY_LEN,
            available: total_size.saturating_sub(BOLT_HEADER_LEN),
        });
    }

    let mut groups = Vec::with_capacity(group_count);
    let mut expected_off = root_table_end;

    for g in 0..group_count {
        let pos = BOLT_HEADER_LEN + g * BOLT_ENTRY_LEN;
        let flags = u32_at(data, pos)?;
        let declared_size = u32_at(data, pos + 4)? as usize;
        let rel_offset = u32_at(data, pos + 8)? as usize;
        let reserved = u32_at(data, pos + 12)?;

        if reserved != 0 || (flags & 0x00FF_FFF7) != 0 || declared_size == 0 {
            return Err(Error::InvalidField {
                what: "Mass Media BOLT root group descriptor",
                value: u64::from(flags),
            });
        }
        if rel_offset != expected_off {
            return Err(Error::InvalidField {
                what: "Mass Media BOLT root group chaining offset",
                value: rel_offset as u64,
            });
        }

        let top = (flags >> 24) as usize;
        let entry_count = if top == 0 { 256 } else { top };
        let dir_bytes = entry_count * BOLT_ENTRY_LEN;

        let total_span = match format_tag {
            BoltFormatTag::V1 => dir_bytes
                .checked_add(declared_size)
                .ok_or(Error::InvalidField {
                    what: "Mass Media BOLT v1 group span overflow",
                    value: declared_size as u64,
                })?,
            BoltFormatTag::V2 => declared_size,
        };

        let group_end = rel_offset
            .checked_add(total_span)
            .filter(|&e| e <= total_size)
            .ok_or(Error::Truncated {
                offset: rel_offset,
                needed: total_span,
                available: total_size.saturating_sub(rel_offset),
            })?;

        // Parse leaf directory entries if the directory fits inside the group.
        let mut leaves = Vec::new();
        if rel_offset + dir_bytes <= group_end {
            let mut valid_leaves = true;
            for k in 0..entry_count {
                let lpos = rel_offset + k * BOLT_ENTRY_LEN;
                let lf = u32_at(data, lpos)?;
                let ls = u32_at(data, lpos + 4)? as usize;
                let lo = u32_at(data, lpos + 8)? as usize;
                let lh = u32_at(data, lpos + 12)?;
                if ls == 0 && lo == 0 {
                    continue;
                }
                if lo >= total_size || lo.saturating_add(ls) > total_size {
                    valid_leaves = false;
                    break;
                }
                leaves.push(BoltLeafEntry {
                    flags: lf,
                    size: ls,
                    rel_offset: lo,
                    name_hash: lh,
                });
            }
            if !valid_leaves {
                leaves.clear();
            }
        }

        groups.push(BoltGroup {
            flags,
            entry_count,
            rel_offset,
            declared_size,
            total_span,
            leaves,
        });
        expected_off = group_end;
    }

    // Final group must reach within 4 KiB of declared total_size (trailing alignment padding).
    if total_size.saturating_sub(expected_off) > 4096 {
        return Err(Error::InvalidField {
            what: "Mass Media BOLT trailing slack",
            value: (total_size - expected_off) as u64,
        });
    }

    Ok(MassMediaBoltArchive {
        build_id,
        version_hi,
        version_lo,
        format_tag,
        total_size,
        groups,
    })
}

/// Scan a GBA ROM for Mass Media `"BOLT"` VFS archives, emitting granular header,
/// directory, and leaf-entry extents (so higher-priority inner formats such as
/// `audio.mass-media-adpcm` retain their specialized typing without blocking the archive).
#[must_use]
pub fn scan_mass_media_bolt(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let n = rom.len();
    if n < 0x1000 + MIN_ARCHIVE_SIZE {
        return Vec::new();
    }

    let mut found = Vec::new();
    let mut off = 0x1000usize;

    while off + MIN_ARCHIVE_SIZE <= n {
        if rom[off..off + 4] == MAGIC_MASS_MEDIA_BOLT {
            if let Ok(arc) = parse_mass_media_bolt(&rom[off..]) {
                let root_len = BOLT_HEADER_LEN + arc.groups.len() * BOLT_ENTRY_LEN;
                found.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_MASS_MEDIA_BOLT,
                    subkind: "bolt_header",
                    offset: off,
                    size: root_len,
                });

                for grp in &arc.groups {
                    let dir_len = grp.entry_count * BOLT_ENTRY_LEN;
                    let grp_start = off + grp.rel_offset;
                    if !grp.leaves.is_empty() {
                        found.push(DetectedFormatExtent {
                            format_id: FORMAT_ID_MASS_MEDIA_BOLT,
                            subkind: "bolt_dir",
                            offset: grp_start,
                            size: dir_len,
                        });
                        for leaf in &grp.leaves {
                            if leaf.size == 0 {
                                continue;
                            }
                            let leaf_abs = off + leaf.rel_offset;
                            // Let higher-priority Mass Media ADPCM scanner claim 0x02 0x04 streams.
                            if leaf.size >= 12
                                && rom.get(leaf_abs) == Some(&0x02)
                                && rom.get(leaf_abs + 1) == Some(&0x04)
                            {
                                continue;
                            }
                            found.push(DetectedFormatExtent {
                                format_id: FORMAT_ID_MASS_MEDIA_BOLT,
                                subkind: "bolt_entry",
                                offset: leaf_abs,
                                size: leaf.size,
                            });
                        }
                    } else {
                        // Raw group without 16-byte leaf directory: emit group payload directly.
                        found.push(DetectedFormatExtent {
                            format_id: FORMAT_ID_MASS_MEDIA_BOLT,
                            subkind: "bolt_group",
                            offset: grp_start,
                            size: grp.total_span,
                        });
                    }
                }

                off += arc.total_size;
                continue;
            }
        }
        off += 4;
    }

    // Sort and remove any nested/duplicate extents cleanly.
    found.sort_by_key(|e| (e.offset, std::cmp::Reverse(e.size)));
    let mut out = Vec::with_capacity(found.len());
    let mut cursor = 0usize;
    for ext in found {
        if ext.offset < cursor || ext.size == 0 {
            continue;
        }
        cursor = ext.offset + ext.size;
        out.push(ext);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_scans_synthetic_bolt_v2_archive() {
        let mut rom = vec![0u8; 0x4000];
        let base = 0x1000usize;
        // 1 group with 2 leaf entries:
        // Header (16) + 1 root group (16) = 0x20
        // Group 0 dir (2 * 16 = 0x20) at 0x20..0x40
        // Leaf 0 (0x100 bytes) at 0x40..0x140
        // Leaf 1 (0x100 bytes) at 0x140..0x240
        let total_size = 0x240u32;
        rom[base..base + 4].copy_from_slice(b"BOLT");
        rom[base + 8] = 0x0C;
        rom[base + 9] = 0x03;
        rom[base + 10] = 0x66; // v2
        rom[base + 11] = 1; // 1 group
        rom[base + 12..base + 16].copy_from_slice(&total_size.to_le_bytes());

        // Root group 0 descriptor at base + 16
        let grp_flags = (2u32 << 24) | 0x08;
        let grp_size = 0x220u32;
        let grp_off = 0x20u32;
        rom[base + 16..base + 20].copy_from_slice(&grp_flags.to_le_bytes());
        rom[base + 20..base + 24].copy_from_slice(&grp_size.to_le_bytes());
        rom[base + 24..base + 28].copy_from_slice(&grp_off.to_le_bytes());
        rom[base + 28..base + 32].copy_from_slice(&0u32.to_le_bytes());

        // Leaf 0 at base + 0x20
        rom[base + 0x20..base + 0x24].copy_from_slice(&0x0A00_0008u32.to_le_bytes());
        rom[base + 0x24..base + 0x28].copy_from_slice(&0x100u32.to_le_bytes());
        rom[base + 0x28..base + 0x2C].copy_from_slice(&0x40u32.to_le_bytes());
        rom[base + 0x2C..base + 0x30].copy_from_slice(&0x1122_3344u32.to_le_bytes());

        // Leaf 1 at base + 0x30
        rom[base + 0x30..base + 0x34].copy_from_slice(&0x0A00_0008u32.to_le_bytes());
        rom[base + 0x34..base + 0x38].copy_from_slice(&0x100u32.to_le_bytes());
        rom[base + 0x38..base + 0x3C].copy_from_slice(&0x140u32.to_le_bytes());
        rom[base + 0x3C..base + 0x40].copy_from_slice(&0x5566_7788u32.to_le_bytes());

        let arc = parse_mass_media_bolt(&rom[base..]).expect("parse bolt");
        assert_eq!(arc.format_tag, BoltFormatTag::V2);
        assert_eq!(arc.total_size, 0x240);
        assert_eq!(arc.groups.len(), 1);
        assert_eq!(arc.groups[0].leaves.len(), 2);

        let extents = scan_mass_media_bolt(&rom);
        assert_eq!(extents.len(), 4);
        assert_eq!(extents[0].subkind, "bolt_header");
        assert_eq!(extents[1].subkind, "bolt_dir");
        assert_eq!(extents[2].subkind, "bolt_entry");
        assert_eq!(extents[3].subkind, "bolt_entry");
    }

    #[test]
    fn rejects_ascii_bolt_string() {
        let mut rom = vec![0u8; 0x4000];
        rom[0x1000..0x1018].copy_from_slice(b"BOLT: Application error\0");
        assert!(scan_mass_media_bolt(&rom).is_empty());
    }
}
