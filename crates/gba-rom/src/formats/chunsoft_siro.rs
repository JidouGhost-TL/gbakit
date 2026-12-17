//! Chunsoft `pksdir0` named ROM archive, `SIRO`/`SIR0` relocatable container, and `AT4P` stream
//! parser, symmetric writer, and ROM scanner (`studio.chunsoft-siro-at4p`).
//!
//! Covers three tightly coupled binary structures:
//! - **`pksdir0` named archive**: `b"pksdir0\0"` + `u32 count` + `u32 table_ptr` + `b"pksdir0\0"` +
//!   `count × (u32 name_ptr, u32 data_ptr)` + aligned ASCII name pool + member payload region.
//!   Because `table_ptr == rom_base + archive_offset + 0x18`, the container is completely
//!   self-contained and round-trips byte-identically from a standalone slice.
//! - **`SIRO`/`SIR0` + `AT4P` wrapper**: 16-byte `SIRO`/`SIR0` header immediately followed by an
//!   `AT4P` (`AT4PX`/`AT4PN`) compressed payload at `+0x10`.
//! - **Standalone `AT4P` stream**: standalone `AT4PX`/`AT4PN` payload validated by full decompression.

use formatkit_core::{u32_at, Error, Result};
use gba_compress::{
    decode_at4p, parse_at4p_header, AT4P_MAX_OUTPUT, AT4P_RAW_HEADER_LEN, MAGIC_AT4P,
};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_CHUNSOFT_SIRO};

/// Eight-byte `pksdir0\0` archive header magic.
pub const MAGIC_PKSDIR0: &[u8; 8] = b"pksdir0\0";

/// Four-byte `SIRO` relocatable container magic (ROM-pointer form).
pub const MAGIC_SIRO: &[u8; 4] = b"SIRO";

/// Four-byte `SIR0` relocatable container magic (relative-offset form).
pub const MAGIC_SIR0: &[u8; 4] = b"SIR0";

const GBA_ROM_BASE: u32 = 0x0800_0000;
const GBA_ROM_END: u32 = 0x0A00_0000;
const PKSDIR0_HDR_LEN: usize = 0x18;
const SIRO_HDR_LEN: usize = 0x10;
const MAX_PKSDIR0_ENTRIES: usize = 20_000;
const MAX_PKSDIR0_TRAILING_ENTRY: usize = 2 * 1024 * 1024;

/// One named member entry inside a `pksdir0` archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PksDirEntry {
    /// Original GBA ROM pointer to the NUL-terminated ASCII name.
    pub name_ptr: u32,
    /// Original GBA ROM pointer to the member payload.
    pub data_ptr: u32,
    /// Decoded ASCII member name.
    pub name: String,
    /// Slice-relative start offset of the member payload.
    pub data_offset: usize,
    /// Slice-relative byte length of the member payload (`0` for an unbounded trailing entry).
    pub data_len: usize,
}

/// Parsed `pksdir0` named archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PksDirArchive {
    /// Inferred GBA ROM address of byte `0` of this archive (`table_ptr - 0x18`).
    pub base_addr: u32,
    /// Parsed directory entries.
    pub entries: Vec<PksDirEntry>,
    /// Raw bytes from `0x18 + entries.len() * 8` to `consumed_end` (string pool + member payloads),
    /// preserved verbatim for exact byte-identical repacking.
    pub body: Vec<u8>,
    /// Exact consumed byte length of the archive.
    pub consumed_end: usize,
}

/// Parsed `SIRO`/`SIR0` wrapper around an `AT4P` stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SiroAt4pAsset {
    /// Four-byte magic (`b"SIRO"` or `b"SIR0"`).
    pub magic: [u8; 4],
    /// Header `data_ptr` field (`+0x04`).
    pub data_ptr: u32,
    /// Header `reloc_ptr` field (`+0x08`).
    pub reloc_ptr: u32,
    /// Header `reserved` field (`+0x0C`).
    pub reserved: u32,
    /// Raw `AT4P` stream bytes starting at `+0x10`.
    pub at4p_raw: Vec<u8>,
    /// Exact consumed byte length (`0x10 + at4p_raw.len()`).
    pub consumed_end: usize,
}

/// Parsed standalone `AT4P` stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StandaloneAt4pAsset {
    /// Raw `AT4P` stream bytes.
    pub raw: Vec<u8>,
    /// Exact consumed byte length.
    pub consumed_end: usize,
}

/// Unified parsed Chunsoft `SIRO` / `AT4P` / `pksdir0` asset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChunsoftSiroAsset {
    /// Named `pksdir0` archive.
    PksDir(PksDirArchive),
    /// 16-byte `SIRO`/`SIR0` container wrapping an `AT4P` stream at `+0x10`.
    SiroAt4p(SiroAt4pAsset),
    /// Standalone `AT4P` compressed/raw stream.
    At4p(StandaloneAt4pAsset),
}

impl ChunsoftSiroAsset {
    /// Exact consumed byte length of this asset.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        match self {
            Self::PksDir(a) => a.consumed_end,
            Self::SiroAt4p(a) => a.consumed_end,
            Self::At4p(a) => a.consumed_end,
        }
    }

    /// Serialize this asset back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        match self {
            Self::PksDir(a) => {
                let mut out = Vec::with_capacity(a.consumed_end);
                out.extend_from_slice(MAGIC_PKSDIR0);
                out.extend_from_slice(&(a.entries.len() as u32).to_le_bytes());
                out.extend_from_slice(&(a.base_addr + PKSDIR0_HDR_LEN as u32).to_le_bytes());
                out.extend_from_slice(MAGIC_PKSDIR0);
                for entry in &a.entries {
                    out.extend_from_slice(&entry.name_ptr.to_le_bytes());
                    out.extend_from_slice(&entry.data_ptr.to_le_bytes());
                }
                out.extend_from_slice(&a.body);
                Ok(out)
            }
            Self::SiroAt4p(a) => {
                let mut out = Vec::with_capacity(a.consumed_end);
                out.extend_from_slice(&a.magic);
                out.extend_from_slice(&a.data_ptr.to_le_bytes());
                out.extend_from_slice(&a.reloc_ptr.to_le_bytes());
                out.extend_from_slice(&a.reserved.to_le_bytes());
                out.extend_from_slice(&a.at4p_raw);
                Ok(out)
            }
            Self::At4p(a) => Ok(a.raw.clone()),
        }
    }
}

fn read_cstr_ascii(data: &[u8], off: usize, max_len: usize) -> Option<String> {
    if off >= data.len() {
        return None;
    }
    let end = (off + max_len).min(data.len());
    let mut len = 0usize;
    while off + len < end {
        let b = data[off + len];
        if b == 0 {
            if len == 0 {
                return None;
            }
            return String::from_utf8(data[off..off + len].to_vec()).ok();
        }
        if !(0x20..=0x7E).contains(&b) {
            return None;
        }
        len += 1;
    }
    None
}

fn infer_last_entry_len(slice: &[u8], base_addr: u32, last_off: usize) -> usize {
    if last_off >= slice.len() {
        return 0;
    }
    let tail = &slice[last_off..];
    if tail.len() >= SIRO_HDR_LEN && (&tail[..4] == MAGIC_SIRO || &tail[..4] == MAGIC_SIR0) {
        if let Ok(dp) = u32_at(tail, 4) {
            let entry_addr = base_addr.saturating_add(last_off as u32);
            if dp == entry_addr.saturating_add(SIRO_HDR_LEN as u32) || dp == SIRO_HDR_LEN as u32 {
                if let Ok(dec) = decode_at4p(&tail[SIRO_HDR_LEN..], AT4P_MAX_OUTPUT) {
                    let len = align_up_4(SIRO_HDR_LEN + dec.consumed);
                    if last_off + len <= slice.len() {
                        return len;
                    }
                    return SIRO_HDR_LEN + dec.consumed;
                }
            } else if dp > entry_addr {
                let rel = (dp - entry_addr) as usize;
                let end_len = rel.saturating_add(8);
                if end_len <= tail.len() && end_len <= 1024 * 1024 {
                    return end_len;
                }
            }
        }
    }
    if tail.len() >= AT4P_RAW_HEADER_LEN && &tail[..4] == MAGIC_AT4P {
        if let Ok(dec) = decode_at4p(tail, AT4P_MAX_OUTPUT) {
            let len = align_up_4(dec.consumed);
            if last_off + len <= slice.len() {
                return len;
            }
            return dec.consumed;
        }
    }
    0
}

/// Parse a `pksdir0` named archive starting at `slice[0]`.
pub fn parse_pksdir0(slice: &[u8]) -> Result<PksDirArchive> {
    if slice.len() < PKSDIR0_HDR_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: PKSDIR0_HDR_LEN,
            available: slice.len(),
        });
    }
    if &slice[..8] != MAGIC_PKSDIR0 || &slice[16..24] != MAGIC_PKSDIR0 {
        return Err(Error::InvalidField {
            what: "pksdir0 magic",
            value: 0,
        });
    }
    let count = u32_at(slice, 8)? as usize;
    let table_ptr = u32_at(slice, 12)?;
    if count == 0 || count > MAX_PKSDIR0_ENTRIES {
        return Err(Error::InvalidField {
            what: "pksdir0 entry_count",
            value: count as u64,
        });
    }
    if table_ptr < GBA_ROM_BASE + PKSDIR0_HDR_LEN as u32
        || table_ptr >= GBA_ROM_END
        || (table_ptr & 3) != 0
    {
        return Err(Error::InvalidField {
            what: "pksdir0 table_ptr",
            value: u64::from(table_ptr),
        });
    }
    let base_addr = table_ptr - PKSDIR0_HDR_LEN as u32;
    let table_bytes = count.checked_mul(8).ok_or(Error::InvalidField {
        what: "pksdir0 entry_count",
        value: count as u64,
    })?;
    let table_end = PKSDIR0_HDR_LEN
        .checked_add(table_bytes)
        .filter(|&e| e <= slice.len())
        .ok_or(Error::Truncated {
            offset: PKSDIR0_HDR_LEN,
            needed: table_bytes,
            available: slice.len().saturating_sub(PKSDIR0_HDR_LEN),
        })?;
    let table_end_u32 = u32::try_from(table_end).map_err(|_| Error::InvalidField {
        what: "pksdir0 table_end",
        value: table_end as u64,
    })?;
    let min_entry_ptr = base_addr
        .checked_add(table_end_u32)
        .ok_or(Error::InvalidField {
            what: "pksdir0 table_ptr",
            value: u64::from(table_ptr),
        })?;

    let mut entries = Vec::with_capacity(count);
    let mut prev_data_off = table_end;
    let mut max_name_end = table_end;

    for i in 0..count {
        let name_ptr = u32_at(slice, PKSDIR0_HDR_LEN + i * 8)?;
        let data_ptr = u32_at(slice, PKSDIR0_HDR_LEN + i * 8 + 4)?;
        if name_ptr < min_entry_ptr || data_ptr < min_entry_ptr {
            return Err(Error::InvalidField {
                what: "pksdir0 entry pointer",
                value: u64::from(data_ptr),
            });
        }
        let name_off = name_ptr.checked_sub(base_addr).ok_or(Error::InvalidField {
            what: "pksdir0 entry pointer",
            value: u64::from(name_ptr),
        })? as usize;
        let data_off = data_ptr.checked_sub(base_addr).ok_or(Error::InvalidField {
            what: "pksdir0 entry pointer",
            value: u64::from(data_ptr),
        })? as usize;
        if name_off >= slice.len() || data_off > slice.len() || data_off < prev_data_off {
            return Err(Error::InvalidField {
                what: "pksdir0 entry offset",
                value: data_off as u64,
            });
        }
        let name = read_cstr_ascii(slice, name_off, 64).ok_or(Error::InvalidField {
            what: "pksdir0 entry name",
            value: name_off as u64,
        })?;
        let name_end = align_up_4(name_off + name.len() + 1);
        if name_end > max_name_end {
            max_name_end = name_end;
        }
        prev_data_off = data_off;
        entries.push(PksDirEntry {
            name_ptr,
            data_ptr,
            name,
            data_offset: data_off,
            data_len: 0,
        });
    }

    for i in 0..entries.len().saturating_sub(1) {
        entries[i].data_len = entries[i + 1].data_offset - entries[i].data_offset;
    }

    let last_idx = entries.len() - 1;
    let last_off = entries[last_idx].data_offset;
    let mut last_len = infer_last_entry_len(slice, base_addr, last_off);
    if last_len == 0
        && slice.len() > last_off
        && slice.len() - last_off <= MAX_PKSDIR0_TRAILING_ENTRY
        && !slice[last_off..]
            .windows(MAGIC_PKSDIR0.len())
            .any(|w| w == MAGIC_PKSDIR0)
    {
        last_len = slice.len() - last_off;
    }
    entries[last_idx].data_len = last_len;

    let consumed_end = last_off.saturating_add(last_len).max(max_name_end);
    if consumed_end > slice.len() || consumed_end <= table_end {
        return Err(Error::Truncated {
            offset: table_end,
            needed: consumed_end.saturating_sub(table_end),
            available: slice.len().saturating_sub(table_end),
        });
    }

    Ok(PksDirArchive {
        base_addr,
        entries,
        body: slice[table_end..consumed_end].to_vec(),
        consumed_end,
    })
}

/// Parse a `SIRO`/`SIR0` container wrapping an `AT4P` payload at `+0x10`.
pub fn parse_siro_at4p(slice: &[u8]) -> Result<SiroAt4pAsset> {
    if slice.len() < SIRO_HDR_LEN + 7 {
        return Err(Error::Truncated {
            offset: 0,
            needed: SIRO_HDR_LEN + 7,
            available: slice.len(),
        });
    }
    let magic: [u8; 4] = [slice[0], slice[1], slice[2], slice[3]];
    if &magic != MAGIC_SIRO && &magic != MAGIC_SIR0 {
        return Err(Error::BadMagic {
            offset: 0,
            expected: u32::from_be_bytes(*MAGIC_SIRO),
            found: u32::from_be_bytes(magic),
        });
    }
    let data_ptr = u32_at(slice, 4)?;
    let reloc_ptr = u32_at(slice, 8)?;
    let reserved = u32_at(slice, 12)?;
    if reserved != 0 {
        return Err(Error::InvalidField {
            what: "SIRO reserved word",
            value: u64::from(reserved),
        });
    }
    let dec = decode_at4p(&slice[SIRO_HDR_LEN..], AT4P_MAX_OUTPUT)?;
    let consumed_end = SIRO_HDR_LEN + dec.consumed;
    Ok(SiroAt4pAsset {
        magic,
        data_ptr,
        reloc_ptr,
        reserved,
        at4p_raw: slice[SIRO_HDR_LEN..consumed_end].to_vec(),
        consumed_end,
    })
}

/// Parse a standalone `AT4P` stream starting at `slice[0]`.
pub fn parse_standalone_at4p(slice: &[u8]) -> Result<StandaloneAt4pAsset> {
    let _hdr = parse_at4p_header(slice)?;
    let dec = decode_at4p(slice, AT4P_MAX_OUTPUT)?;
    Ok(StandaloneAt4pAsset {
        raw: slice[..dec.consumed].to_vec(),
        consumed_end: dec.consumed,
    })
}

/// Parse any Chunsoft `pksdir0` archive, `SIRO`/`SIR0`+`AT4P` wrapper, or standalone `AT4P` stream.
pub fn parse(slice: &[u8]) -> Result<ChunsoftSiroAsset> {
    if slice.len() >= PKSDIR0_HDR_LEN && &slice[..8] == MAGIC_PKSDIR0 {
        return parse_pksdir0(slice).map(ChunsoftSiroAsset::PksDir);
    }
    if slice.len() >= SIRO_HDR_LEN && (&slice[..4] == MAGIC_SIRO || &slice[..4] == MAGIC_SIR0) {
        return parse_siro_at4p(slice).map(ChunsoftSiroAsset::SiroAt4p);
    }
    parse_standalone_at4p(slice).map(ChunsoftSiroAsset::At4p)
}

/// Scan a GBA ROM image for Chunsoft `pksdir0` archives, `SIRO`/`SIR0`+`AT4P` wrappers, and
/// standalone `AT4P` streams.
pub fn scan_chunsoft_siro(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    let mut claimed: Vec<(usize, usize)> = Vec::new();

    // Pass 1: locate all valid top-level pksdir0 archive start offsets so each archive's
    // unbounded trailing entry can be bounded cleanly by the next pksdir0\0 magic boundary.
    let mut pks_starts: Vec<usize> = Vec::new();
    let mut off = 0x100usize;
    while off + PKSDIR0_HDR_LEN <= rom.len() {
        if &rom[off..off + 8] == MAGIC_PKSDIR0 && &rom[off + 16..off + 24] == MAGIC_PKSDIR0 {
            if let Ok(table_ptr) = u32_at(rom, off + 12) {
                let expected_tptr = GBA_ROM_BASE.wrapping_add(off as u32 + PKSDIR0_HDR_LEN as u32);
                if table_ptr == expected_tptr {
                    pks_starts.push(off);
                    off += PKSDIR0_HDR_LEN;
                    continue;
                }
            }
        }
        off += 4;
    }

    let trim_trailing_pad = |data: &[u8], start: usize, end: usize| -> usize {
        if end <= start {
            return end;
        }
        let tail_byte = data[end - 1];
        if tail_byte != 0x00 && tail_byte != 0xFF {
            return end;
        }
        let mut cur = end;
        while cur > start && data[cur - 1] == tail_byte {
            cur -= 1;
        }
        if end - cur >= 256 {
            align_up_4(cur).min(end)
        } else {
            end
        }
    };

    for (idx, &start) in pks_starts.iter().enumerate() {
        if claimed.last().is_some_and(|&(_, e)| start < e) {
            continue;
        }
        let raw_end = pks_starts.get(idx + 1).copied().unwrap_or(rom.len());
        let slice_end = trim_trailing_pad(rom, start, raw_end);
        if let Ok(arch) = parse_pksdir0(&rom[start..slice_end]) {
            let expected_base = GBA_ROM_BASE.wrapping_add(start as u32);
            if arch.base_addr == expected_base && arch.consumed_end >= PKSDIR0_HDR_LEN + 8 {
                let end = start + arch.consumed_end;
                claimed.push((start, end));
                found.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_CHUNSOFT_SIRO,
                    subkind: "pksdir0_archive",
                    offset: start,
                    size: arch.consumed_end,
                });
            }
        }
    }

    // Pass 2: SIRO/SIR0 + AT4P wrappers and standalone AT4P streams outside pksdir0 archives.
    let mut pos = 0x100usize;
    let mut claimed_idx = 0usize;
    while pos + SIRO_HDR_LEN <= rom.len() {
        while claimed_idx < claimed.len() && claimed[claimed_idx].1 <= pos {
            claimed_idx += 1;
        }
        if let Some(&(s, e)) = claimed.get(claimed_idx) {
            if pos >= s && pos < e {
                pos = align_up_4(e);
                continue;
            }
        }
        let tag = &rom[pos..pos + 4];
        if tag == MAGIC_SIRO || tag == MAGIC_SIR0 {
            if let Ok(asset) = parse_siro_at4p(&rom[pos..]) {
                let end = pos + asset.consumed_end;
                found.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_CHUNSOFT_SIRO,
                    subkind: "siro_at4p",
                    offset: pos,
                    size: asset.consumed_end,
                });
                pos = align_up_4(end);
                continue;
            }
        } else if tag == MAGIC_AT4P {
            if let Ok(asset) = parse_standalone_at4p(&rom[pos..]) {
                let end = pos + asset.consumed_end;
                found.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_CHUNSOFT_SIRO,
                    subkind: "at4p_stream",
                    offset: pos,
                    size: asset.consumed_end,
                });
                pos = align_up_4(end);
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
    use gba_compress::encode_at4p;

    #[test]
    fn roundtrip_pksdir0_and_siro_at4p() {
        let base_addr = 0x0800_1000u32;
        let payload0 = encode_at4p(&[0x11, 0x22, 0x33, 0x44].repeat(16)).unwrap();
        let payload1 = encode_at4p(&[0xAA; 64]).unwrap();

        // Build a synthetic 2-entry pksdir0 archive:
        // Header (0x18) + Table (2*8=0x10) + Names ("beta\0\0\0\0" + "alpha\0\0\0" = 0x10) + payloads
        let names_off = 0x28usize;
        let name1_off = names_off;
        let name0_off = names_off + 8;
        let data0_off = names_off + 16;
        let data1_off = align_up_4(data0_off + payload0.len());
        let end_off = align_up_4(data1_off + payload1.len());

        let mut buf = vec![0u8; end_off];
        buf[0..8].copy_from_slice(MAGIC_PKSDIR0);
        buf[8..12].copy_from_slice(&2u32.to_le_bytes());
        buf[12..16].copy_from_slice(&(base_addr + 0x18).to_le_bytes());
        buf[16..24].copy_from_slice(MAGIC_PKSDIR0);
        // Entry 0
        buf[24..28].copy_from_slice(&(base_addr + name0_off as u32).to_le_bytes());
        buf[28..32].copy_from_slice(&(base_addr + data0_off as u32).to_le_bytes());
        // Entry 1
        buf[32..36].copy_from_slice(&(base_addr + name1_off as u32).to_le_bytes());
        buf[36..40].copy_from_slice(&(base_addr + data1_off as u32).to_le_bytes());
        // Names
        buf[name1_off..name1_off + 4].copy_from_slice(b"beta");
        buf[name0_off..name0_off + 5].copy_from_slice(b"alpha");
        // Payloads
        buf[data0_off..data0_off + payload0.len()].copy_from_slice(&payload0);
        buf[data1_off..data1_off + payload1.len()].copy_from_slice(&payload1);

        let parsed = parse(&buf).unwrap();
        assert_eq!(parsed.consumed_end(), buf.len());
        assert_eq!(parsed.to_bytes().unwrap(), buf);

        // Also test SIRO + AT4P wrapper
        let mut siro = Vec::new();
        siro.extend_from_slice(MAGIC_SIRO);
        siro.extend_from_slice(&0x0800_2010u32.to_le_bytes());
        siro.extend_from_slice(&0u32.to_le_bytes());
        siro.extend_from_slice(&0u32.to_le_bytes());
        siro.extend_from_slice(&payload0);
        let parsed_siro = parse(&siro).unwrap();
        assert_eq!(parsed_siro.consumed_end(), siro.len());
        assert_eq!(parsed_siro.to_bytes().unwrap(), siro);
    }

    #[test]
    fn rejects_overflowing_table_ptr_without_panic() {
        let mut buf = vec![0u8; 0x40];
        buf[0..8].copy_from_slice(MAGIC_PKSDIR0);
        buf[8..12].copy_from_slice(&1u32.to_le_bytes());
        buf[12..16].copy_from_slice(&0xFFFF_FFF0u32.to_le_bytes());
        buf[16..24].copy_from_slice(MAGIC_PKSDIR0);
        assert!(parse_pksdir0(&buf).is_err());
    }

    #[test]
    fn infers_short_trailing_at4pn_entry() {
        let base_addr = 0x0800_2000u32;
        // 4-byte raw AT4PN stream: 7-byte header + 4-byte payload = 11 bytes (< 18).
        let payload = gba_compress::encode_at4p_raw(&[0xDE, 0xAD, 0xBE, 0xEF]).unwrap();
        assert_eq!(payload.len(), 11);

        let name_off = 0x20usize; // 0x18 header + 1*8 table
        let data_off = 0x28usize; // "tiny\0\0\0\0"
        let end_off = align_up_4(data_off + payload.len());
        let mut buf = vec![0u8; end_off];
        buf[0..8].copy_from_slice(MAGIC_PKSDIR0);
        buf[8..12].copy_from_slice(&1u32.to_le_bytes());
        buf[12..16].copy_from_slice(&(base_addr + 0x18).to_le_bytes());
        buf[16..24].copy_from_slice(MAGIC_PKSDIR0);
        buf[24..28].copy_from_slice(&(base_addr + name_off as u32).to_le_bytes());
        buf[28..32].copy_from_slice(&(base_addr + data_off as u32).to_le_bytes());
        buf[name_off..name_off + 4].copy_from_slice(b"tiny");
        buf[data_off..data_off + payload.len()].copy_from_slice(&payload);

        let arch = parse_pksdir0(&buf).unwrap();
        assert_eq!(arch.entries.len(), 1);
        assert_eq!(arch.entries[0].data_len, 12);
        assert_eq!(arch.consumed_end, end_off);
    }
}
