//! Philip Gage BPE studio archive parsers, symmetric writers, and 0%-FP ROM scanners:
//! - Marvelous `"DATA"` BPE archive (`studio.marvelous-bpe-data`)
//! - Namco `"KW\0\0"` BPE archive (`studio.namco-kw-bpe`)
//! - Namco `"Pf"` BPE pack archive (`studio.namco-pf-bpe`)

use formatkit_core::{Error, Result};
use gba_compress::{decode_bpe_marvelous, decode_bpe_namco, BPE_MAX_OUTPUT};

use super::{
    DetectedFormatExtent, FORMAT_ID_MARVELOUS_BPE_DATA, FORMAT_ID_NAMCO_KW_BPE,
    FORMAT_ID_NAMCO_PF_BPE,
};
use crate::HEADER_SIZE;

/// 4-byte ASCII magic for Marvelous `"DATA"` BPE master archives.
pub const MAGIC_MARVELOUS_DATA: &[u8; 4] = b"DATA";

/// 4-byte magic for Namco `"KW\0\0"` BPE archives.
pub const MAGIC_NAMCO_KW: &[u8; 4] = b"KW\x00\x00";

/// 2-byte magic for Namco `"Pf"` BPE pack archives.
pub const MAGIC_NAMCO_PF: &[u8; 2] = b"Pf";

fn trunc(offset: usize, needed: usize, total: usize) -> Error {
    Error::Truncated {
        offset,
        needed,
        available: total.saturating_sub(offset),
    }
}

fn read_u16_le(slice: &[u8], off: usize) -> Result<u16> {
    let end = off.checked_add(2).ok_or_else(|| trunc(off, 2, slice.len()))?;
    let bytes = slice
        .get(off..end)
        .ok_or_else(|| trunc(off, 2, slice.len()))?;
    Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn read_u32_le(slice: &[u8], off: usize) -> Result<u32> {
    let end = off.checked_add(4).ok_or_else(|| trunc(off, 4, slice.len()))?;
    let bytes = slice
        .get(off..end)
        .ok_or_else(|| trunc(off, 4, slice.len()))?;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

// ---------------------------------------------------------------------------
// 1. Marvelous "DATA" BPE Archive (`studio.marvelous-bpe-data`)
// ---------------------------------------------------------------------------

/// A group descriptor inside a Marvelous `"DATA"` BPE archive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MarvelousBpeGroup {
    pub group_id: u8,
    pub group_type: u8,
    pub entry_count: u16,
    pub group_offset: u32,
}

/// Parsed Marvelous `"DATA"` BPE master archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarvelousBpeDataArchive {
    /// Raw archive bytes (`0..consumed_end`) for exact byte-identical repacking.
    pub raw: Vec<u8>,
    /// Parsed group directory entries.
    pub groups: Vec<MarvelousBpeGroup>,
    /// Number of verified BPE-compressed sub-table entries.
    pub verified_bpe_entries: usize,
    /// Total decompressed bytes across verified BPE entries.
    pub total_bpe_uncomp_bytes: usize,
    /// Exact archive span in bytes (`total_size`).
    pub consumed_end: usize,
}

impl MarvelousBpeDataArchive {
    /// Exact consumed byte length of this archive.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Serialize this archive back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Parse and strictly validate a Marvelous `"DATA"` BPE archive starting at `slice[0]`.
pub fn parse_marvelous_bpe_data(slice: &[u8]) -> Result<MarvelousBpeDataArchive> {
    if slice.len() < 24 {
        return Err(trunc(0, 24, slice.len()));
    }
    if &slice[..4] != MAGIC_MARVELOUS_DATA {
        return Err(Error::BadMagic {
            offset: 0,
            expected: u32::from_le_bytes(*MAGIC_MARVELOUS_DATA),
            found: read_u32_le(slice, 0)?,
        });
    }

    let total_size = read_u32_le(slice, 4)? as usize;
    if total_size < 64 || total_size > slice.len() {
        return Err(Error::InvalidField {
            what: "marvelous_data_total_size",
            value: total_size as u64,
        });
    }

    let gid0 = slice[8];
    let gtype0 = slice[9];
    let off0 = read_u32_le(slice, 12)? as usize;
    if gid0 != 0
        || !(gtype0 <= 4 || gtype0 == 0xFF)
        || !(16..=512).contains(&off0)
        || !off0.is_multiple_of(8)
        || off0 >= total_size
    {
        return Err(Error::Malformed(
            "invalid Marvelous DATA first group descriptor".into(),
        ));
    }

    let ngroups = (off0 - 8) / 8;
    let mut groups = Vec::with_capacity(ngroups);
    let mut active_groups = 0usize;

    for k in 0..ngroups {
        let gpos = 8 + k * 8;
        let gid = slice[gpos];
        let gtype = slice[gpos + 1];
        let cnt = read_u16_le(slice, gpos + 2)?;
        let goff = read_u32_le(slice, gpos + 4)?;
        if gid as usize != k {
            return Err(Error::Malformed(format!(
                "Marvelous DATA group_id mismatch at {k}: found {gid}"
            )));
        }
        if gtype == 0xFF {
            if cnt != 0 || goff != 0 {
                return Err(Error::Malformed(
                    "Marvelous DATA unused group has non-zero count/offset".into(),
                ));
            }
        } else if gtype <= 4 {
            let goff_usize = goff as usize;
            if goff_usize < off0 || goff_usize >= total_size {
                return Err(Error::Malformed(format!(
                    "Marvelous DATA group {k} offset 0x{goff:X} out of bounds"
                )));
            }
            active_groups += 1;
        } else {
            return Err(Error::InvalidField {
                what: "marvelous_data_group_type",
                value: gtype as u64,
            });
        }
        groups.push(MarvelousBpeGroup {
            group_id: gid,
            group_type: gtype,
            entry_count: cnt,
            group_offset: goff,
        });
    }

    if active_groups == 0 {
        return Err(Error::Malformed(
            "Marvelous DATA archive has no active groups".into(),
        ));
    }

    let mut bpe_ok = 0usize;
    let mut uncomp_tot = 0usize;
    for g in &groups {
        if g.group_type != 2 || g.entry_count == 0 {
            continue;
        }
        let sub_base = g.group_offset as usize;
        let table_bytes = (g.entry_count as usize)
            .checked_mul(4)
            .ok_or_else(|| Error::Malformed("Marvelous DATA sub-table size overflow".into()))?;
        let table_end = sub_base
            .checked_add(table_bytes)
            .ok_or_else(|| Error::Malformed("Marvelous DATA sub-table offset overflow".into()))?;
        if table_end > total_size {
            return Err(trunc(sub_base, table_bytes, total_size));
        }

        for idx in 0..(g.entry_count as usize) {
            let entry = read_u32_le(slice, sub_base + idx * 4)?;
            if entry == 0xFFFF_FFFF {
                continue;
            }
            if (entry & 1) == 1 {
                let rel = (entry & !3) as usize;
                let eoff = sub_base.checked_add(rel).ok_or_else(|| {
                    Error::Malformed("Marvelous DATA BPE entry offset overflow".into())
                })?;
                if eoff >= total_size {
                    return Err(Error::Malformed(
                        "Marvelous DATA BPE entry offset out of bounds".into(),
                    ));
                }
                let dec = decode_bpe_marvelous(&slice[eoff..total_size], BPE_MAX_OUTPUT)?;
                bpe_ok += 1;
                uncomp_tot = uncomp_tot.saturating_add(dec.bytes.len());
            }
        }
    }

    if bpe_ok == 0 {
        return Err(Error::Malformed(
            "Marvelous DATA archive contains zero verified BPE entries".into(),
        ));
    }

    Ok(MarvelousBpeDataArchive {
        raw: slice[..total_size].to_vec(),
        groups,
        verified_bpe_entries: bpe_ok,
        total_bpe_uncomp_bytes: uncomp_tot,
        consumed_end: total_size,
    })
}

/// Scan a GBA ROM image for verified Marvelous `"DATA"` BPE archives (`studio.marvelous-bpe-data`).
pub fn scan_marvelous_bpe_data(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    if rom.len() < HEADER_SIZE + 64 {
        return found;
    }

    let mut pos = HEADER_SIZE & !3;
    while pos + 24 <= rom.len() {
        if &rom[pos..pos + 4] == MAGIC_MARVELOUS_DATA {
            if let Ok(archive) = parse_marvelous_bpe_data(&rom[pos..]) {
                let size = archive.consumed_end;
                found.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_MARVELOUS_BPE_DATA,
                    subkind: "marvelous-bpe-data",
                    offset: pos,
                    size,
                });
                pos = pos.saturating_add(size.max(4));
                let rem = pos & 3;
                if rem != 0 {
                    pos = pos.saturating_add(4 - rem);
                }
                continue;
            }
        }
        pos += 4;
    }

    found
}

// ---------------------------------------------------------------------------
// 2. Namco "KW\0\0" BPE Archive (`studio.namco-kw-bpe`)
// ---------------------------------------------------------------------------

/// A 16-byte TOC record in a Namco `"KW\0\0"` BPE archive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NamcoKwEntry {
    pub id: [u8; 3],
    pub comp_flag: u8,
    pub offset: u32,
    pub rsv1: u32,
    pub rsv2: u32,
}

/// Parsed Namco `"KW\0\0"` BPE archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamcoKwBpeArchive {
    /// Raw archive bytes (`0..consumed_end`) for exact byte-identical repacking.
    pub raw: Vec<u8>,
    /// Parsed 16-byte TOC records.
    pub entries: Vec<NamcoKwEntry>,
    /// Number of verified BPE-compressed entries.
    pub verified_bpe_entries: usize,
    /// Total decompressed bytes across verified BPE entries.
    pub total_bpe_uncomp_bytes: usize,
    /// Exact archive span in bytes (`total_size`).
    pub consumed_end: usize,
}

impl NamcoKwBpeArchive {
    /// Exact consumed byte length of this archive.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Serialize this archive back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Parse and strictly validate a Namco `"KW\0\0"` BPE archive starting at `slice[0]`.
pub fn parse_namco_kw_bpe(slice: &[u8]) -> Result<NamcoKwBpeArchive> {
    if slice.len() < 0x40 {
        return Err(trunc(0, 0x40, slice.len()));
    }
    if &slice[..4] != MAGIC_NAMCO_KW {
        return Err(Error::BadMagic {
            offset: 0,
            expected: u32::from_le_bytes(*MAGIC_NAMCO_KW),
            found: read_u32_le(slice, 0)?,
        });
    }

    let count = read_u32_le(slice, 4)? as usize;
    let toc_offset = read_u32_le(slice, 8)? as usize;
    let data_offset = read_u32_le(slice, 12)? as usize;
    let total_size = read_u32_le(slice, 16)? as usize;

    let expected_data_off = toc_offset.saturating_add(count.saturating_mul(16));
    if !(1..=4096).contains(&count)
        || toc_offset != 0x40
        || data_offset != expected_data_off
        || data_offset >= total_size
        || total_size > slice.len()
    {
        return Err(Error::Malformed("invalid Namco KW header invariants".into()));
    }

    let mut entries = Vec::with_capacity(count);
    let mut bpe_ok = 0usize;
    let mut uncomp_tot = 0usize;

    for k in 0..count {
        let rec = toc_offset + k * 16;
        let id = [slice[rec], slice[rec + 1], slice[rec + 2]];
        let comp_flag = slice[rec + 3];
        let eoff = read_u32_le(slice, rec + 4)?;
        let rsv1 = read_u32_le(slice, rec + 8)?;
        let rsv2 = read_u32_le(slice, rec + 12)?;

        let eoff_usize = eoff as usize;
        if eoff_usize < data_offset || eoff_usize >= total_size {
            return Err(Error::Malformed(format!(
                "Namco KW entry {k} offset 0x{eoff:X} out of bounds"
            )));
        }
        if comp_flag != 0 {
            let dec = decode_bpe_namco(&slice[eoff_usize..total_size], BPE_MAX_OUTPUT)?;
            bpe_ok += 1;
            uncomp_tot = uncomp_tot.saturating_add(dec.bytes.len());
        }
        entries.push(NamcoKwEntry {
            id,
            comp_flag,
            offset: eoff,
            rsv1,
            rsv2,
        });
    }

    if bpe_ok == 0 {
        return Err(Error::Malformed(
            "Namco KW archive contains zero verified BPE entries".into(),
        ));
    }

    Ok(NamcoKwBpeArchive {
        raw: slice[..total_size].to_vec(),
        entries,
        verified_bpe_entries: bpe_ok,
        total_bpe_uncomp_bytes: uncomp_tot,
        consumed_end: total_size,
    })
}

/// Scan a GBA ROM image for verified Namco `"KW\0\0"` BPE archives (`studio.namco-kw-bpe`).
pub fn scan_namco_kw_bpe(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    if rom.len() < HEADER_SIZE + 0x40 {
        return found;
    }

    let mut pos = HEADER_SIZE & !3;
    while pos + 0x40 <= rom.len() {
        if &rom[pos..pos + 4] == MAGIC_NAMCO_KW {
            if let Ok(archive) = parse_namco_kw_bpe(&rom[pos..]) {
                let size = archive.consumed_end;
                found.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_NAMCO_KW_BPE,
                    subkind: "namco-kw-bpe",
                    offset: pos,
                    size,
                });
                pos = pos.saturating_add(size.max(4));
                let rem = pos & 3;
                if rem != 0 {
                    pos = pos.saturating_add(4 - rem);
                }
                continue;
            }
        }
        pos += 4;
    }

    found
}

// ---------------------------------------------------------------------------
// 3. Namco "Pf" BPE Pack Archive (`studio.namco-pf-bpe`)
// ---------------------------------------------------------------------------

/// A member entry inside a Namco `"Pf"` BPE pack archive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NamcoPfEntry {
    /// Relative byte offset from `data_base`.
    pub offset: u32,
    /// Declared byte length of the member.
    pub size: u32,
    /// Whether this member passed strict Namco BPE decompression.
    pub is_bpe: bool,
}

/// Parsed Namco `"Pf"` BPE pack archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamcoPfBpeArchive {
    /// Raw archive bytes (`0..consumed_end`) for exact byte-identical repacking.
    pub raw: Vec<u8>,
    /// Parsed member descriptors.
    pub entries: Vec<NamcoPfEntry>,
    /// Number of verified BPE-compressed members.
    pub verified_bpe_entries: usize,
    /// Total decompressed bytes across verified BPE members.
    pub total_bpe_uncomp_bytes: usize,
    /// Exact archive span in bytes.
    pub consumed_end: usize,
}

impl NamcoPfBpeArchive {
    /// Exact consumed byte length of this archive.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Serialize this archive back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Parse and strictly validate a Namco `"Pf"` BPE pack archive starting at `slice[0]`.
pub fn parse_namco_pf_bpe(slice: &[u8]) -> Result<NamcoPfBpeArchive> {
    if slice.len() < 12 {
        return Err(trunc(0, 12, slice.len()));
    }
    if &slice[..2] != MAGIC_NAMCO_PF {
        return Err(Error::BadMagic {
            offset: 0,
            expected: u16::from_le_bytes(*MAGIC_NAMCO_PF) as u32,
            found: read_u16_le(slice, 0)? as u32,
        });
    }

    let count = read_u16_le(slice, 2)? as usize;
    if !(2..=2048).contains(&count) {
        return Err(Error::InvalidField {
            what: "namco_pf_count",
            value: count as u64,
        });
    }

    let table_len = count
        .checked_mul(8)
        .ok_or_else(|| Error::Malformed("Namco Pf table size overflow".into()))?;
    let data_base = 4usize
        .checked_add(table_len)
        .ok_or_else(|| Error::Malformed("Namco Pf data_base overflow".into()))?;
    if data_base > slice.len() {
        return Err(trunc(4, table_len, slice.len()));
    }

    let mut sizes = Vec::with_capacity(count);
    let mut offs = Vec::with_capacity(count);
    for k in 0..count {
        sizes.push(read_u32_le(slice, 4 + k * 4)?);
        offs.push(read_u32_le(slice, 4 + count * 4 + k * 4)?);
    }

    if offs[0] != 0 {
        return Err(Error::Malformed("Namco Pf offsets[0] must be 0".into()));
    }

    for k in 0..count {
        let sz = sizes[k] as usize;
        let of = offs[k] as usize;
        if sz > BPE_MAX_OUTPUT {
            return Err(Error::InvalidField {
                what: "namco_pf_entry_size",
                value: sz as u64,
            });
        }
        let end = data_base
            .checked_add(of)
            .and_then(|v| v.checked_add(sz))
            .ok_or_else(|| Error::Malformed("Namco Pf entry bounds overflow".into()))?;
        if end > slice.len() {
            return Err(trunc(data_base.saturating_add(of), sz, slice.len()));
        }
        if k + 1 < count {
            let nxt = offs[k + 1] as usize;
            let exact = of
                .checked_add(sz)
                .ok_or_else(|| Error::Malformed("Namco Pf offset sum overflow".into()))?;
            let aligned = exact
                .checked_add(3)
                .map(|v| v & !3)
                .ok_or_else(|| Error::Malformed("Namco Pf aligned offset overflow".into()))?;
            if nxt != aligned && nxt != exact {
                return Err(Error::Malformed(format!(
                    "Namco Pf non-contiguous entry {k}: next=0x{nxt:X}, expected 0x{exact:X}/0x{aligned:X}"
                )));
            }
        }
    }

    let last_sz_aligned = (sizes[count - 1] as usize)
        .checked_add(3)
        .map(|v| v & !3)
        .ok_or_else(|| Error::Malformed("Namco Pf last entry alignment overflow".into()))?;
    let total_size = data_base
        .checked_add(offs[count - 1] as usize)
        .and_then(|v| v.checked_add(last_sz_aligned))
        .ok_or_else(|| Error::Malformed("Namco Pf total_size overflow".into()))?;
    if total_size <= 32 || total_size > slice.len() {
        return Err(Error::InvalidField {
            what: "namco_pf_total_size",
            value: total_size as u64,
        });
    }

    let mut entries = Vec::with_capacity(count);
    let mut bpe_ok = 0usize;
    let mut uncomp_tot = 0usize;
    for k in 0..count {
        let mut is_bpe = false;
        if sizes[k] >= 16 {
            let start = data_base + offs[k] as usize;
            if let Ok(dec) = decode_bpe_namco(&slice[start..total_size], BPE_MAX_OUTPUT) {
                is_bpe = true;
                bpe_ok += 1;
                uncomp_tot = uncomp_tot.saturating_add(dec.bytes.len());
            }
        }
        entries.push(NamcoPfEntry {
            offset: offs[k],
            size: sizes[k],
            is_bpe,
        });
    }

    if bpe_ok == 0 {
        return Err(Error::Malformed(
            "Namco Pf archive contains zero verified BPE entries".into(),
        ));
    }

    Ok(NamcoPfBpeArchive {
        raw: slice[..total_size].to_vec(),
        entries,
        verified_bpe_entries: bpe_ok,
        total_bpe_uncomp_bytes: uncomp_tot,
        consumed_end: total_size,
    })
}

/// Scan a GBA ROM image for verified Namco `"Pf"` BPE pack archives (`studio.namco-pf-bpe`).
pub fn scan_namco_pf_bpe(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    if rom.len() < HEADER_SIZE + 36 {
        return found;
    }

    let mut pos = HEADER_SIZE & !3;
    while pos + 12 <= rom.len() {
        if &rom[pos..pos + 2] == MAGIC_NAMCO_PF {
            if let Ok(archive) = parse_namco_pf_bpe(&rom[pos..]) {
                let size = archive.consumed_end;
                found.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_NAMCO_PF_BPE,
                    subkind: "namco-pf-bpe",
                    offset: pos,
                    size,
                });
                pos = pos.saturating_add(size.max(4));
                let rem = pos & 3;
                if rem != 0 {
                    pos = pos.saturating_add(4 - rem);
                }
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
    use gba_compress::{encode_bpe, BpeSizeMode};

    pub(crate) fn make_valid_marvelous_data() -> Vec<u8> {
        let bpe1 = encode_bpe(b"MARVELOUS_ENTRY_ONE_DATA_1234", BpeSizeMode::PayloadOnly).unwrap();
        let bpe2 = encode_bpe(b"MARVELOUS_ENTRY_TWO_DATA_5678", BpeSizeMode::PayloadOnly).unwrap();

        // 2 groups: group 0 (type 2, 3 entries: BPE, null, BPE) at offset 24 (0x18),
        //           group 1 (type 0xFF, unused)
        let group0_off = 24usize;
        let mut sub = Vec::new();
        // 3 u32 relative offsets (12 bytes) -> payloads start at +12 (0x0C)
        let e0_off = 12usize;
        let e2_off = (e0_off + bpe1.len() + 3) & !3;
        sub.extend_from_slice(&((e0_off as u32) | 1).to_le_bytes());
        sub.extend_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
        sub.extend_from_slice(&((e2_off as u32) | 1).to_le_bytes());
        sub.extend_from_slice(&bpe1);
        while sub.len() < e2_off {
            sub.push(0);
        }
        sub.extend_from_slice(&bpe2);
        while !sub.len().is_multiple_of(4) {
            sub.push(0);
        }

        let total_size = group0_off + sub.len();
        let mut out = Vec::with_capacity(total_size);
        out.extend_from_slice(MAGIC_MARVELOUS_DATA);
        out.extend_from_slice(&(total_size as u32).to_le_bytes());
        // Group 0
        out.push(0);
        out.push(2);
        out.extend_from_slice(&3u16.to_le_bytes());
        out.extend_from_slice(&(group0_off as u32).to_le_bytes());
        // Group 1 (unused)
        out.push(1);
        out.push(0xFF);
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&sub);
        out
    }

    pub(crate) fn make_valid_namco_kw() -> Vec<u8> {
        let bpe1 = encode_bpe(b"NAMCO_KW_ENTRY_ONE_PAYLOAD_1234", BpeSizeMode::IncludesHeader)
            .unwrap();
        let raw2 = b"UNCOMPRESSED_RAW_BLOB_0123456789";

        let count = 2usize;
        let toff = 0x40usize;
        let doff = toff + count * 16; // 0x60
        let e0_off = doff;
        let e1_off = (e0_off + bpe1.len() + 3) & !3;
        let total_size = (e1_off + raw2.len() + 3) & !3;

        let mut out = vec![0u8; total_size];
        out[0..4].copy_from_slice(MAGIC_NAMCO_KW);
        out[4..8].copy_from_slice(&(count as u32).to_le_bytes());
        out[8..12].copy_from_slice(&(toff as u32).to_le_bytes());
        out[12..16].copy_from_slice(&(doff as u32).to_le_bytes());
        out[16..20].copy_from_slice(&(total_size as u32).to_le_bytes());

        // Entry 0 (BPE)
        out[toff..toff + 4].copy_from_slice(&[1, 0, 0, 1]);
        out[toff + 4..toff + 8].copy_from_slice(&(e0_off as u32).to_le_bytes());
        // Entry 1 (raw)
        out[toff + 16..toff + 20].copy_from_slice(&[2, 0, 0, 0]);
        out[toff + 20..toff + 24].copy_from_slice(&(e1_off as u32).to_le_bytes());

        out[e0_off..e0_off + bpe1.len()].copy_from_slice(&bpe1);
        out[e1_off..e1_off + raw2.len()].copy_from_slice(raw2);
        out
    }

    pub(crate) fn make_valid_namco_pf() -> Vec<u8> {
        let bpe1 =
            encode_bpe(b"NAMCO_PF_PACK_MEMBER_PAYLOAD_00", BpeSizeMode::IncludesHeader).unwrap();
        let raw2 = b"PLAIN_PF_MEMBER_DATA";

        let count = 2u16;
        let off0 = 0u32;
        let off1 = ((bpe1.len() + 3) & !3) as u32;
        let mut out = Vec::new();
        out.extend_from_slice(MAGIC_NAMCO_PF);
        out.extend_from_slice(&count.to_le_bytes());
        // sizes[2]
        out.extend_from_slice(&(bpe1.len() as u32).to_le_bytes());
        out.extend_from_slice(&(raw2.len() as u32).to_le_bytes());
        // offsets[2]
        out.extend_from_slice(&off0.to_le_bytes());
        out.extend_from_slice(&off1.to_le_bytes());
        // payloads
        out.extend_from_slice(&bpe1);
        while (out.len() - 20) < off1 as usize {
            out.push(0);
        }
        out.extend_from_slice(raw2);
        while !out.len().is_multiple_of(4) {
            out.push(0);
        }
        out
    }

    #[test]
    fn roundtrip_and_scan_all_three_bpe_archives() {
        let mdata = make_valid_marvelous_data();
        let nkw = make_valid_namco_kw();
        let npf = make_valid_namco_pf();

        let mut rom = vec![0xFFu8; 0x800];
        rom[0x100..0x100 + mdata.len()].copy_from_slice(&mdata);
        rom[0x300..0x300 + nkw.len()].copy_from_slice(&nkw);
        rom[0x500..0x500 + npf.len()].copy_from_slice(&npf);

        let m_hits = scan_marvelous_bpe_data(&rom);
        assert_eq!(m_hits.len(), 1);
        assert_eq!(m_hits[0].format_id, FORMAT_ID_MARVELOUS_BPE_DATA);
        assert_eq!(m_hits[0].offset, 0x100);
        assert_eq!(m_hits[0].size, mdata.len());
        let parsed_m = parse_marvelous_bpe_data(&rom[0x100..0x100 + mdata.len()]).unwrap();
        assert_eq!(parsed_m.verified_bpe_entries, 2);
        assert_eq!(parsed_m.to_bytes().unwrap(), mdata);

        let kw_hits = scan_namco_kw_bpe(&rom);
        assert_eq!(kw_hits.len(), 1);
        assert_eq!(kw_hits[0].format_id, FORMAT_ID_NAMCO_KW_BPE);
        assert_eq!(kw_hits[0].offset, 0x300);
        assert_eq!(kw_hits[0].size, nkw.len());
        let parsed_kw = parse_namco_kw_bpe(&rom[0x300..0x300 + nkw.len()]).unwrap();
        assert_eq!(parsed_kw.verified_bpe_entries, 1);
        assert_eq!(parsed_kw.to_bytes().unwrap(), nkw);

        let pf_hits = scan_namco_pf_bpe(&rom);
        assert_eq!(pf_hits.len(), 1);
        assert_eq!(pf_hits[0].format_id, FORMAT_ID_NAMCO_PF_BPE);
        assert_eq!(pf_hits[0].offset, 0x500);
        assert_eq!(pf_hits[0].size, npf.len());
        let parsed_pf = parse_namco_pf_bpe(&rom[0x500..0x500 + npf.len()]).unwrap();
        assert_eq!(parsed_pf.verified_bpe_entries, 1);
        assert_eq!(parsed_pf.to_bytes().unwrap(), npf);
    }

    #[test]
    fn rejects_corrupt_bpe_archives() {
        let mut bad_m = make_valid_marvelous_data();
        let last = bad_m.len() - 4;
        bad_m[last] ^= 0xFF; // corrupt BPE payload byte -> length/dict mismatch
        // Corrupt the declared uncomp_size of the first BPE entry (at group0_off + 12 + 4)
        bad_m[24 + 12 + 4] ^= 0x01;
        assert!(parse_marvelous_bpe_data(&bad_m).is_err());

        let mut bad_kw = make_valid_namco_kw();
        bad_kw[0x60 + 4] ^= 0x01; // corrupt first BPE entry uncomp_size
        assert!(parse_namco_kw_bpe(&bad_kw).is_err());

        let mut bad_pf = make_valid_namco_pf();
        bad_pf[20 + 4] ^= 0x01; // corrupt first BPE entry uncomp_size -> 0 verified BPE entries
        assert!(parse_namco_pf_bpe(&bad_pf).is_err());
    }
}
