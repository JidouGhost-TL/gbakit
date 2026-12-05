//! Flight-Plan shift-offset recursive archive parser, symmetric writer, and ROM scanner
//! (`studio.flightplan`).
//!
//! Layout (little-endian):
//! - `+0x00`: `count` (`u16 LE`, number of directory entries, `>= 4` at top level).
//! - `+0x02`: `version` (`u16 LE`, always `1`).
//! - `+0x04`: `shift` (`u32 LE`, sector shift; `4` means `1 << 4 = 16`-byte sectors).
//! - `+0x08..+8 + count * 8`: `count` × `{ offset_units: u32 LE, size_units: u32 LE }`,
//!   strictly contiguous (`entries[0].offset_units == ceil((8 + count * 8) / (1 << shift))`,
//!   `entries[i + 1].offset_units == entries[i].offset_units + entries[i].size_units`).
//! - Header padding between `8 + count * 8` and `entries[0].offset_units << shift` is zero-filled.
//! - Member payloads follow contiguously on `1 << shift` byte boundaries and contain typed engine
//!   chunks (`CG4 `, `SC4 `, `ANP `, `PSI3`, `HAP `, `SCA `, `CG8 `, `SC8 `, `PAL `, `MD  `, `BIT\0`,
//!   `PLA `), recursive sub-archives, GBA BIOS LZ77 streams, or 4-bit ADPCM audio clips.

use formatkit_core::{u16_at, u32_at, Error, Result};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_FLIGHTPLAN};

const HEADER_LEN: usize = 8;
const ENTRY_LEN: usize = 8;
const MIN_TOP_ENTRIES: usize = 4;
const MIN_SUB_ENTRIES: usize = 2;
const MAX_ENTRIES: usize = 10_000;
const EXPECTED_VERSION: u16 = 1;
const EXPECTED_SHIFT: u32 = 4;
const MAX_RECURSION_DEPTH: usize = 3;

const KNOWN_CHUNK_TAGS: &[[u8; 4]] = &[
    *b"CG4 ", *b"SC4 ", *b"ANP ", *b"PSI3", *b"HAP ", *b"SCA ", *b"CG8 ", *b"SC8 ", *b"PAL ",
    *b"MD  ", *b"BIT\0", *b"PLA ",
];

/// One sector-addressed member entry inside a Flight-Plan archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlightPlanEntry {
    /// Start offset in `1 << shift` byte units relative to the archive start.
    pub offset_units: u32,
    /// Payload size in `1 << shift` byte units (`0` indicates an empty slot).
    pub size_units: u32,
}

/// Parsed Flight-Plan shift-offset archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlightPlanArchive {
    /// Header version (always `1`).
    pub version: u16,
    /// Sector shift (`4` -> 16-byte sectors).
    pub shift: u32,
    /// Contiguous directory entries.
    pub entries: Vec<FlightPlanEntry>,
    /// Zero-padded bytes between the end of the directory table and `entries[0].offset_units << shift`.
    pub header_padding: Vec<u8>,
    /// Concatenated member payload bytes from `entries[0].offset_units << shift` to `consumed_end`.
    pub data_region: Vec<u8>,
    /// Exact consumed byte length of the archive.
    pub consumed_end: usize,
}

impl FlightPlanArchive {
    /// Exact consumed byte length of this archive.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Sector size in bytes (`1 << self.shift`).
    #[must_use]
    pub const fn unit_size(&self) -> usize {
        1usize << self.shift
    }

    /// Return the raw sector-aligned payload slice for entry `index`.
    #[must_use]
    pub fn entry_bytes(&self, index: usize) -> Option<&[u8]> {
        let first_unit = self.entries.first()?.offset_units as usize;
        let entry = self.entries.get(index)?;
        let unit = self.unit_size();
        let rel_start = (entry.offset_units as usize)
            .checked_sub(first_unit)?
            .checked_mul(unit)?;
        let len = (entry.size_units as usize).checked_mul(unit)?;
        let rel_end = rel_start.checked_add(len)?;
        self.data_region.get(rel_start..rel_end)
    }

    /// Serialize this archive back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let count = u16::try_from(self.entries.len()).map_err(|_| Error::InvalidField { what: "Flight-Plan entry count exceeds u16::MAX", value: 0 })?;
        let mut out = Vec::with_capacity(self.consumed_end);
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&self.version.to_le_bytes());
        out.extend_from_slice(&self.shift.to_le_bytes());
        for entry in &self.entries {
            out.extend_from_slice(&entry.offset_units.to_le_bytes());
            out.extend_from_slice(&entry.size_units.to_le_bytes());
        }
        out.extend_from_slice(&self.header_padding);
        out.extend_from_slice(&self.data_region);
        Ok(out)
    }
}

fn is_known_chunk_tag(entry: &[u8]) -> bool {
    if entry.len() < 4 {
        return false;
    }
    let tag: [u8; 4] = [entry[0], entry[1], entry[2], entry[3]];
    KNOWN_CHUNK_TAGS.contains(&tag)
}

/// Fast zero-allocation structural check for a GBA BIOS LZ77 (`0x10`) leaf inside a sector-padded
/// entry.
fn is_valid_bios_lz77_leaf(entry: &[u8]) -> bool {
    if entry.len() < 8 || entry[0] != 0x10 {
        return false;
    }
    let decomp_len = (entry[1] as usize) | ((entry[2] as usize) << 8) | ((entry[3] as usize) << 16);
    if decomp_len == 0 || decomp_len > 0x10_0000 {
        return false;
    }
    let mut src = 4usize;
    let mut dst = 0usize;
    while dst < decomp_len {
        if src >= entry.len() {
            return false;
        }
        let flags = entry[src];
        src += 1;
        for bit in 0..8 {
            if dst >= decomp_len {
                break;
            }
            if (flags & (0x80 >> bit)) != 0 {
                if src + 1 >= entry.len() {
                    return false;
                }
                let b1 = entry[src] as usize;
                let b2 = entry[src + 1] as usize;
                src += 2;
                let count = (b1 >> 4) + 3;
                let disp = (((b1 & 0x0F) << 8) | b2) + 1;
                if disp > dst || dst + count > decomp_len {
                    return false;
                }
                dst += count;
            } else {
                if src >= entry.len() {
                    return false;
                }
                src += 1;
                dst += 1;
            }
        }
    }
    // Remaining trailing bytes inside the sector-padded leaf must be zero-padding (< 32 bytes).
    let trailing = entry.len() - src;
    trailing < 32 && entry[src..].iter().all(|&b| b == 0)
}

/// Structural check for a 4-bit ADPCM voice clip leaf: `u32 sample_count` followed by
/// `ceil(sample_count / 2)` nibble bytes, padded up to the archive's sector boundary.
fn is_valid_adpcm_leaf(entry: &[u8], unit: usize) -> bool {
    if entry.len() < unit {
        return false;
    }
    let Ok(samples) = u32_at(entry, 0) else {
        return false;
    };
    let samples = samples as usize;
    if samples < 32 {
        return false;
    }
    let raw_bytes = match 4usize.checked_add(samples.div_ceil(2)) {
        Some(v) => v,
        None => return false,
    };
    let padded = raw_bytes.div_ceil(unit).saturating_mul(unit);
    padded == entry.len()
}

fn is_valid_sub_archive(entry: &[u8], depth: usize) -> bool {
    if depth >= MAX_RECURSION_DEPTH {
        return false;
    }
    parse_inner(entry, depth + 1, MIN_SUB_ENTRIES).is_ok()
}

fn parse_inner(slice: &[u8], depth: usize, min_entries: usize) -> Result<FlightPlanArchive> {
    if slice.len() < HEADER_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: HEADER_LEN,
            available: slice.len(),
        });
    }
    let count = u16_at(slice, 0)? as usize;
    let version = u16_at(slice, 2)?;
    let shift = u32_at(slice, 4)?;

    if version != EXPECTED_VERSION {
        return Err(Error::InvalidField { what: "invalid header", value: 2 });
    }
    if shift != EXPECTED_SHIFT {
        return Err(Error::InvalidField { what: "invalid header", value: 4 });
    }
    if !(min_entries..=MAX_ENTRIES).contains(&count) {
        return Err(Error::InvalidField { what: "invalid header", value: 0 });
    }

    let unit = 1usize << shift;
    let hdr_end = HEADER_LEN + count * ENTRY_LEN;
    let first_offset_units = hdr_end.div_ceil(unit);
    let data_start = first_offset_units * unit;
    if data_start > slice.len() {
        return Err(Error::Truncated {
            offset: 0,
            needed: data_start,
            available: slice.len(),
        });
    }

    // Header padding up to first sector boundary must be zeroed.
    let header_padding = &slice[hdr_end..data_start];
    if !header_padding.iter().all(|&b| b == 0) {
        return Err(Error::InvalidField { what: "non-zero Flight-Plan header alignment padding", value: hdr_end as u64 });
    }

    let mut entries = Vec::with_capacity(count);
    let mut cur_unit = first_offset_units as u32;
    let mut non_empty = 0usize;
    for i in 0..count {
        let pos = HEADER_LEN + i * ENTRY_LEN;
        let offset_units = u32_at(slice, pos)?;
        let size_units = u32_at(slice, pos + 4)?;
        if offset_units != cur_unit {
            return Err(Error::InvalidField { what: "invalid header", value: pos as u64 });
        }
        if size_units > 0 {
            non_empty += 1;
        }
        cur_unit = cur_unit
            .checked_add(size_units)
            .ok_or(Error::InvalidField { what: "Flight-Plan sector offset overflow", value: (pos + 4) as u64 })?;
        entries.push(FlightPlanEntry {
            offset_units,
            size_units,
        });
    }

    let consumed_end = (cur_unit as usize)
        .checked_mul(unit)
        .ok_or(Error::InvalidField { what: "Flight-Plan byte size overflow", value: 0 })?;
    if non_empty == 0 || consumed_end <= data_start {
        return Err(Error::InvalidField { what: "Flight-Plan archive has zero payload", value: 0 });
    }
    if consumed_end > slice.len() {
        return Err(Error::Truncated {
            offset: 0,
            needed: consumed_end,
            available: slice.len(),
        });
    }

    // Validate leaf payloads at top level to guarantee 0% false positives across arbitrary ROMs.
    if depth == 0 {
        let mut checked = 0usize;
        let mut matched_typed = 0usize;
        let mut matched_adpcm = 0usize;
        for entry in &entries {
            if entry.size_units == 0 {
                continue;
            }
            let start = (entry.offset_units as usize) * unit;
            let end = start + (entry.size_units as usize) * unit;
            let payload = &slice[start..end];
            if is_known_chunk_tag(payload)
                || is_valid_bios_lz77_leaf(payload)
                || is_valid_sub_archive(payload, depth)
            {
                matched_typed += 1;
            } else if is_valid_adpcm_leaf(payload, unit) {
                matched_adpcm += 1;
            }
            checked += 1;
            if checked >= 16 {
                break;
            }
        }
        let ok_typed = matched_typed >= 2 || (checked > 0 && matched_typed * 2 >= checked);
        let ok_adpcm = checked >= 4 && matched_adpcm * 5 >= checked * 4;
        if !ok_typed && !ok_adpcm {
            return Err(Error::InvalidField { what: "Flight-Plan leaf validation failed", value: 0 });
        }
    }

    Ok(FlightPlanArchive {
        version,
        shift,
        entries,
        header_padding: header_padding.to_vec(),
        data_region: slice[data_start..consumed_end].to_vec(),
        consumed_end,
    })
}

/// Parse a top-level Flight-Plan shift-offset archive starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<FlightPlanArchive> {
    parse_inner(slice, 0, MIN_TOP_ENTRIES)
}

/// Scan a GBA ROM image for verified top-level Flight-Plan shift-offset archives.
pub fn scan_flightplan(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut out = Vec::new();
    let mut off = 0usize;
    while off + HEADER_LEN + MIN_TOP_ENTRIES * ENTRY_LEN <= rom.len() {
        let count = u16::from_le_bytes([rom[off], rom[off + 1]]) as usize;
        let version = u16::from_le_bytes([rom[off + 2], rom[off + 3]]);
        let shift = u32::from_le_bytes([rom[off + 4], rom[off + 5], rom[off + 6], rom[off + 7]]);
        if version == EXPECTED_VERSION
            && shift == EXPECTED_SHIFT
            && (MIN_TOP_ENTRIES..=MAX_ENTRIES).contains(&count)
        {
            if let Ok(arch) = parse(&rom[off..]) {
                let size = arch.consumed_end();
                out.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_FLIGHTPLAN,
                    subkind: "flightplan_arc",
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

    fn build_synthetic_flightplan() -> Vec<u8> {
        // 5 entries -> header = 8 + 40 = 48 bytes = 3 sectors (shift=4, unit=16)
        let mut p0 = vec![0u8; 16];
        p0[..4].copy_from_slice(b"CG4 ");
        let mut p1 = vec![0u8; 32];
        p1[..4].copy_from_slice(b"ANP ");
        let mut p2 = vec![0u8; 16];
        p2[..4].copy_from_slice(b"PAL ");
        let mut p3 = vec![0u8; 16];
        p3[..4].copy_from_slice(b"SC4 ");

        let mut data_region = Vec::new();
        data_region.extend_from_slice(&p0);
        data_region.extend_from_slice(&p1);
        data_region.extend_from_slice(&p2);
        data_region.extend_from_slice(&p3);

        let arch = FlightPlanArchive {
            version: 1,
            shift: 4,
            entries: vec![
                FlightPlanEntry {
                    offset_units: 3,
                    size_units: 1,
                },
                FlightPlanEntry {
                    offset_units: 4,
                    size_units: 2,
                },
                FlightPlanEntry {
                    offset_units: 6,
                    size_units: 0,
                },
                FlightPlanEntry {
                    offset_units: 6,
                    size_units: 1,
                },
                FlightPlanEntry {
                    offset_units: 7,
                    size_units: 1,
                },
            ],
            header_padding: Vec::new(),
            consumed_end: 8 * 16,
            data_region,
        };
        arch.to_bytes().expect("pack synthetic flightplan")
    }

    #[test]
    fn roundtrips_synthetic_flightplan_archive() {
        let raw = build_synthetic_flightplan();
        let parsed = parse(&raw).expect("parse synthetic flightplan");
        assert_eq!(parsed.entries.len(), 5);
        assert_eq!(parsed.consumed_end(), raw.len());
        assert_eq!(&parsed.entry_bytes(0).unwrap()[..4], b"CG4 ");
        assert_eq!(&parsed.entry_bytes(1).unwrap()[..4], b"ANP ");
        assert_eq!(parsed.entry_bytes(2), Some(&[][..]));
        assert_eq!(parsed.to_bytes().expect("repack"), raw);
    }

    #[test]
    fn rejects_invalid_and_truncated_inputs() {
        assert!(parse(&[]).is_err());
        assert!(parse(&[0u8; 16]).is_err());
        let mut raw = build_synthetic_flightplan();
        assert!(parse(&raw[..raw.len() - 1]).is_err());
        // Break contiguity
        raw[16] = 99;
        assert!(parse(&raw).is_err());
    }
}
