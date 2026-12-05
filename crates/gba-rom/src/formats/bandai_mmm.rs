//! `MMM\0` multi-table media container with embedded `MCM\0` block parser, symmetric writer,
//! and ROM scanner (`studio.bandai-mmm`).
//!
//! Layout (little-endian):
//! - `+0x00..+0x28` (40-byte `MMM\0` header):
//!   - `+0x00..+0x04`: magic `MMM\0`
//!   - `+0x04..+0x06`: `count_a` (`u16 LE`)
//!   - `+0x06..+0x08`: `header_flags` (`u16 LE`)
//!   - `+0x08..+0x0A`: `count_p` (`u16 LE`)
//!   - `+0x0A..+0x0C`: `count_b` (`u16 LE`)
//!   - `+0x0C..+0x10`: `count_c` (`u32 LE`)
//!   - `+0x10..+0x14`: `meta_word` (`u32 LE`)
//!   - `+0x14..+0x18`: `mcm_ptr` (`u32 LE`, GBA ROM pointer to `+0x28`)
//!   - `+0x18..+0x1C`: `table_a_ptr` (`u32 LE`, GBA ROM pointer immediately after `MCM\0` payload)
//!   - `+0x1C..+0x20`: `table_p_ptr` (`u32 LE`, `table_a_ptr + align_up_8((count_a + 1) * 4)`)
//!   - `+0x20..+0x24`: `table_b_ptr` (`u32 LE`, `table_p_ptr + (count_p + 1) * 4`)
//!   - `+0x24..+0x28`: `table_c_ptr` (`u32 LE`, `table_b_ptr + count_b * 4`)
//! - `+0x28..+table_a_off`: embedded `MCM\0` block (`20 + block_count * 4` header + `payload_size` bytes)
//! - `+table_a_off..+table_p_off`: `table_a` (`align_up_8((count_a + 1) * 4)` bytes)
//! - `+table_p_off..+table_b_off`: `table_p` (`(count_p + 1) * 4` bytes)
//! - `+table_b_off..+table_c_off`: `table_b` (`count_b * 4` bytes)
//! - `+table_c_off..+consumed_end`: `table_c` (`count_c * 4` bytes)

use formatkit_core::{u16_at, u32_at, Error, Result};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_BANDAI_MMM};
use crate::{HEADER_SIZE, MAX_ROM_SIZE, ROM_BUS_BASE};

const MAGIC_MMM: &[u8; 4] = b"MMM\0";
const MAGIC_MCM: &[u8; 4] = b"MCM\0";
const MMM_HEADER_LEN: usize = 0x28;
const MCM_FIXED_HEADER_LEN: usize = 20;
const MCM_PAGE_CLASS: u32 = 0x1000;
const MCM_FLAGS_RAW: u32 = 0;
const MCM_FLAGS_ENCODED: u32 = 0x203;
const ROM_PTR_MAX: u32 = 0x0C00_0000;
const MAX_TABLE_COUNT: usize = 4096;
const MAX_BLOCK_COUNT: usize = 256;

#[inline]
const fn align_up_8(v: usize) -> usize {
    (v + 7) & !7
}

/// Parsed 40-byte `MMM\0` container header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BandaiMmmHeader {
    pub count_a: u16,
    pub header_flags: u16,
    pub count_p: u16,
    pub count_b: u16,
    pub count_c: u32,
    pub meta_word: u32,
    pub mcm_ptr: u32,
    pub table_a_ptr: u32,
    pub table_p_ptr: u32,
    pub table_b_ptr: u32,
    pub table_c_ptr: u32,
}

/// Embedded `MCM\0` multi-block payload inside an `MMM\0` container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BandaiMcmBlock {
    pub payload_size: u32,
    pub page_class: u32,
    pub flags: u32,
    pub block_ptrs: Vec<u32>,
    pub payload: Vec<u8>,
}

/// Parsed `studio.bandai-mmm` container with exact binary round-trip state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BandaiMmmAsset {
    pub header: BandaiMmmHeader,
    pub mcm: BandaiMcmBlock,
    pub table_a: Vec<u8>,
    pub table_p: Vec<u8>,
    pub table_b: Vec<u8>,
    pub table_c: Vec<u8>,
    pub consumed_end: usize,
}

impl BandaiMmmAsset {
    /// Exact consumed byte length of this container.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Borrow the embedded `MCM\0` payload bytes.
    #[must_use]
    pub fn mcm_payload(&self) -> &[u8] {
        &self.mcm.payload
    }

    /// Serialize this container back into its exact binary representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        if self.mcm.page_class != MCM_PAGE_CLASS
            || (self.mcm.flags != MCM_FLAGS_RAW && self.mcm.flags != MCM_FLAGS_ENCODED)
            || self.mcm.block_ptrs.is_empty()
            || self.mcm.block_ptrs.len() > MAX_BLOCK_COUNT
            || self.mcm.payload.len() != self.mcm.payload_size as usize
        {
            return Err(Error::InvalidField {
                what: "MMM\\0 embedded MCM\\0 block fields invalid",
                value: self.mcm.block_ptrs.len() as u64,
            });
        }

        let mut out = Vec::with_capacity(self.consumed_end);
        // 40-byte MMM\0 header
        out.extend_from_slice(MAGIC_MMM);
        out.extend_from_slice(&self.header.count_a.to_le_bytes());
        out.extend_from_slice(&self.header.header_flags.to_le_bytes());
        out.extend_from_slice(&self.header.count_p.to_le_bytes());
        out.extend_from_slice(&self.header.count_b.to_le_bytes());
        out.extend_from_slice(&self.header.count_c.to_le_bytes());
        out.extend_from_slice(&self.header.meta_word.to_le_bytes());
        out.extend_from_slice(&self.header.mcm_ptr.to_le_bytes());
        out.extend_from_slice(&self.header.table_a_ptr.to_le_bytes());
        out.extend_from_slice(&self.header.table_p_ptr.to_le_bytes());
        out.extend_from_slice(&self.header.table_b_ptr.to_le_bytes());
        out.extend_from_slice(&self.header.table_c_ptr.to_le_bytes());

        // Embedded MCM\0 block
        out.extend_from_slice(MAGIC_MCM);
        out.extend_from_slice(&self.mcm.payload_size.to_le_bytes());
        out.extend_from_slice(&self.mcm.page_class.to_le_bytes());
        out.extend_from_slice(&(self.mcm.block_ptrs.len() as u32).to_le_bytes());
        out.extend_from_slice(&self.mcm.flags.to_le_bytes());
        for &ptr in &self.mcm.block_ptrs {
            out.extend_from_slice(&ptr.to_le_bytes());
        }
        out.extend_from_slice(&self.mcm.payload);

        // Trailing 4 tables
        out.extend_from_slice(&self.table_a);
        out.extend_from_slice(&self.table_p);
        out.extend_from_slice(&self.table_b);
        out.extend_from_slice(&self.table_c);

        Ok(out)
    }
}

/// Fast, panic-free structural detector for `studio.bandai-mmm` containers.
pub fn detect(data: &[u8]) -> bool {
    parse(data).is_ok()
}

/// Parse an `MMM\0` multi-table container from the start of `data`.
pub fn parse(data: &[u8]) -> Result<BandaiMmmAsset> {
    if data.len() < MMM_HEADER_LEN + MCM_FIXED_HEADER_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: MMM_HEADER_LEN + MCM_FIXED_HEADER_LEN,
            available: data.len(),
        });
    }
    if &data[..4] != MAGIC_MMM {
        let found = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
        return Err(Error::BadMagic {
            offset: 0,
            expected: u32::from_be_bytes(*MAGIC_MMM),
            found,
        });
    }

    let count_a = u16_at(data, 0x04)?;
    let header_flags = u16_at(data, 0x06)?;
    let count_p = u16_at(data, 0x08)?;
    let count_b = u16_at(data, 0x0A)?;
    let count_c = u32_at(data, 0x0C)?;
    let meta_word = u32_at(data, 0x10)?;
    let mcm_ptr = u32_at(data, 0x14)?;
    let table_a_ptr = u32_at(data, 0x18)?;
    let table_p_ptr = u32_at(data, 0x1C)?;
    let table_b_ptr = u32_at(data, 0x20)?;
    let table_c_ptr = u32_at(data, 0x24)?;

    if count_a == 0
        || (count_a as usize) > MAX_TABLE_COUNT
        || count_p == 0
        || (count_p as usize) > MAX_TABLE_COUNT
        || count_b == 0
        || (count_b as usize) > MAX_TABLE_COUNT
        || count_c == 0
        || (count_c as usize) > MAX_TABLE_COUNT
    {
        return Err(Error::InvalidField {
            what: "MMM\\0 table count out of bounds",
            value: u64::from(count_c),
        });
    }

    if mcm_ptr < ROM_BUS_BASE + MMM_HEADER_LEN as u32
        || mcm_ptr >= ROM_PTR_MAX
        || !mcm_ptr.is_multiple_of(4)
    {
        return Err(Error::InvalidField {
            what: "MMM\\0 mcm_ptr out of GBA ROM range",
            value: u64::from(mcm_ptr),
        });
    }
    let base_rom_addr = mcm_ptr - MMM_HEADER_LEN as u32;

    // Validate embedded MCM\0 header at +0x28
    if &data[MMM_HEADER_LEN..MMM_HEADER_LEN + 4] != MAGIC_MCM {
        let found = u32::from_be_bytes([
            data[MMM_HEADER_LEN],
            data[MMM_HEADER_LEN + 1],
            data[MMM_HEADER_LEN + 2],
            data[MMM_HEADER_LEN + 3],
        ]);
        return Err(Error::BadMagic {
            offset: MMM_HEADER_LEN,
            expected: u32::from_be_bytes(*MAGIC_MCM),
            found,
        });
    }

    let payload_size = u32_at(data, MMM_HEADER_LEN + 0x04)?;
    let page_class = u32_at(data, MMM_HEADER_LEN + 0x08)?;
    let block_count = u32_at(data, MMM_HEADER_LEN + 0x0C)? as usize;
    let flags = u32_at(data, MMM_HEADER_LEN + 0x10)?;

    if page_class != MCM_PAGE_CLASS
        || (flags != MCM_FLAGS_RAW && flags != MCM_FLAGS_ENCODED)
        || block_count == 0
        || block_count > MAX_BLOCK_COUNT
        || payload_size < 4
        || (payload_size as usize) > MAX_ROM_SIZE
    {
        return Err(Error::InvalidField {
            what: "MMM\\0 embedded MCM\\0 header invalid",
            value: u64::from(payload_size),
        });
    }

    let mcm_header_total = MCM_FIXED_HEADER_LEN + block_count * 4;
    let payload_off = MMM_HEADER_LEN + mcm_header_total;
    let payload_end = payload_off
        .checked_add(payload_size as usize)
        .ok_or(Error::InvalidField {
            what: "MMM\\0 payload_end overflow",
            value: u64::from(payload_size),
        })?;
    if payload_end > data.len() {
        return Err(Error::Truncated {
            offset: payload_off,
            needed: payload_size as usize,
            available: data.len().saturating_sub(payload_off),
        });
    }

    let expected_first_blk_ptr = mcm_ptr
        .checked_add(mcm_header_total as u32)
        .ok_or(Error::InvalidField {
            what: "MMM\\0 first block pointer overflow",
            value: u64::from(mcm_ptr),
        })?;
    let expected_table_a_ptr =
        expected_first_blk_ptr
            .checked_add(payload_size)
            .ok_or(Error::InvalidField {
                what: "MMM\\0 table_a_ptr overflow",
                value: u64::from(payload_size),
            })?;

    if table_a_ptr != expected_table_a_ptr {
        return Err(Error::InvalidField {
            what: "MMM\\0 table_a_ptr mismatch",
            value: u64::from(table_a_ptr),
        });
    }

    let mut block_ptrs = Vec::with_capacity(block_count);
    let mut prev_ptr = 0u32;
    for i in 0..block_count {
        let ptr = u32_at(data, MMM_HEADER_LEN + MCM_FIXED_HEADER_LEN + i * 4)?;
        if i == 0 && ptr != expected_first_blk_ptr {
            return Err(Error::InvalidField {
                what: "MMM\\0 MCM\\0 block_ptrs[0] mismatch",
                value: u64::from(ptr),
            });
        }
        if ptr < expected_first_blk_ptr || ptr >= expected_table_a_ptr || ptr < prev_ptr {
            return Err(Error::InvalidField {
                what: "MMM\\0 MCM\\0 block pointer out of bounds or non-monotonic",
                value: u64::from(ptr),
            });
        }
        prev_ptr = ptr;
        block_ptrs.push(ptr);
    }

    let table_a_len = align_up_8((count_a as usize + 1) * 4);
    let table_p_len = (count_p as usize + 1) * 4;
    let table_b_len = (count_b as usize) * 4;
    let table_c_len = (count_c as usize) * 4;

    let expected_table_p_ptr = table_a_ptr
        .checked_add(table_a_len as u32)
        .ok_or(Error::InvalidField {
            what: "MMM\\0 table_p_ptr overflow",
            value: u64::from(table_a_ptr),
        })?;
    let expected_table_b_ptr = table_p_ptr
        .checked_add(table_p_len as u32)
        .ok_or(Error::InvalidField {
            what: "MMM\\0 table_b_ptr overflow",
            value: u64::from(table_p_ptr),
        })?;
    let expected_table_c_ptr = table_b_ptr
        .checked_add(table_b_len as u32)
        .ok_or(Error::InvalidField {
            what: "MMM\\0 table_c_ptr overflow",
            value: u64::from(table_b_ptr),
        })?;

    if table_p_ptr != expected_table_p_ptr
        || table_b_ptr != expected_table_b_ptr
        || table_c_ptr != expected_table_c_ptr
    {
        return Err(Error::InvalidField {
            what: "MMM\\0 trailing table pointer chain mismatch",
            value: u64::from(table_c_ptr),
        });
    }

    let table_a_off = (table_a_ptr - base_rom_addr) as usize;
    let table_p_off = (table_p_ptr - base_rom_addr) as usize;
    let table_b_off = (table_b_ptr - base_rom_addr) as usize;
    let table_c_off = (table_c_ptr - base_rom_addr) as usize;
    let consumed_end = table_c_off
        .checked_add(table_c_len)
        .ok_or(Error::InvalidField {
            what: "MMM\\0 consumed_end overflow",
            value: table_c_off as u64,
        })?;

    if consumed_end > data.len() {
        return Err(Error::Truncated {
            offset: table_c_off,
            needed: table_c_len,
            available: data.len().saturating_sub(table_c_off),
        });
    }

    Ok(BandaiMmmAsset {
        header: BandaiMmmHeader {
            count_a,
            header_flags,
            count_p,
            count_b,
            count_c,
            meta_word,
            mcm_ptr,
            table_a_ptr,
            table_p_ptr,
            table_b_ptr,
            table_c_ptr,
        },
        mcm: BandaiMcmBlock {
            payload_size,
            page_class,
            flags,
            block_ptrs,
            payload: data[payload_off..payload_end].to_vec(),
        },
        table_a: data[table_a_off..table_p_off].to_vec(),
        table_p: data[table_p_off..table_b_off].to_vec(),
        table_b: data[table_b_off..table_c_off].to_vec(),
        table_c: data[table_c_off..consumed_end].to_vec(),
        consumed_end,
    })
}

/// Scan a GBA ROM image for verified `studio.bandai-mmm` containers.
pub fn scan_bandai_mmm(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    let mut offset = HEADER_SIZE;
    while offset + MMM_HEADER_LEN + MCM_FIXED_HEADER_LEN <= rom.len() {
        if rom[offset..offset + 4] == *MAGIC_MMM {
            if let Ok(asset) = parse(&rom[offset..]) {
                let expected_mcm_ptr = ROM_BUS_BASE
                    .wrapping_add(offset as u32)
                    .wrapping_add(MMM_HEADER_LEN as u32);
                if asset.header.mcm_ptr == expected_mcm_ptr {
                    let size = asset.consumed_end();
                    found.push(DetectedFormatExtent {
                        format_id: FORMAT_ID_BANDAI_MMM,
                        subkind: "mmm0",
                        offset,
                        size,
                    });
                    offset = offset.saturating_add(align_up_4(size).max(4));
                    continue;
                }
            }
        }
        offset += 4;
    }
    found
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn make_valid_bandai_mmm(rom_offset: usize) -> Vec<u8> {
        let base_addr = ROM_BUS_BASE + rom_offset as u32;
        let mcm_ptr = base_addr + MMM_HEADER_LEN as u32;
        let block_count = 2usize;
        let mcm_hdr_len = MCM_FIXED_HEADER_LEN + block_count * 4;
        let payload = (0..64u8).collect::<Vec<_>>();
        let blk0 = mcm_ptr + mcm_hdr_len as u32;
        let blk1 = blk0 + 32;
        let table_a_ptr = blk0 + payload.len() as u32;
        let count_a = 3u16;
        let count_p = 1u16;
        let count_b = 2u16;
        let count_c = 2u32;
        let table_a_len = align_up_8((count_a as usize + 1) * 4);
        let table_p_len = (count_p as usize + 1) * 4;
        let table_b_len = (count_b as usize) * 4;
        let table_c_len = (count_c as usize) * 4;
        let table_p_ptr = table_a_ptr + table_a_len as u32;
        let table_b_ptr = table_p_ptr + table_p_len as u32;
        let table_c_ptr = table_b_ptr + table_b_len as u32;
        let consumed_end = (table_c_ptr - base_addr) as usize + table_c_len;

        BandaiMmmAsset {
            header: BandaiMmmHeader {
                count_a,
                header_flags: 1,
                count_p,
                count_b,
                count_c,
                meta_word: 7,
                mcm_ptr,
                table_a_ptr,
                table_p_ptr,
                table_b_ptr,
                table_c_ptr,
            },
            mcm: BandaiMcmBlock {
                payload_size: payload.len() as u32,
                page_class: MCM_PAGE_CLASS,
                flags: MCM_FLAGS_RAW,
                block_ptrs: vec![blk0, blk1],
                payload,
            },
            table_a: vec![0xAA; table_a_len],
            table_p: vec![0xBB; table_p_len],
            table_b: vec![0xCC; table_b_len],
            table_c: vec![0xDD; table_c_len],
            consumed_end,
        }
        .to_bytes()
        .unwrap()
    }

    #[test]
    fn roundtrip_and_scan() {
        let raw = make_valid_bandai_mmm(0x400);
        assert!(detect(&raw));
        let parsed = parse(&raw).unwrap();
        assert_eq!(parsed.consumed_end(), raw.len());
        assert_eq!(parsed.mcm_payload().len(), 64);
        assert_eq!(parsed.to_bytes().unwrap(), raw);

        let mut rom = vec![0u8; 0x2000];
        rom[0x400..0x400 + raw.len()].copy_from_slice(&raw);
        let hits = scan_bandai_mmm(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, 0x400);
        assert_eq!(hits[0].size, raw.len());
        assert_eq!(hits[0].format_id, FORMAT_ID_BANDAI_MMM);

        // Relocating without updating ROM pointers must NOT match in scanner
        let mut rom2 = vec![0u8; 0x2000];
        rom2[0x800..0x800 + raw.len()].copy_from_slice(&raw);
        assert!(scan_bandai_mmm(&rom2).is_empty());
    }

    #[test]
    fn rejects_untrusted_malformed_inputs() {
        assert!(parse(&[]).is_err());
        assert!(parse(b"MMM\0").is_err());

        let mut bad = make_valid_bandai_mmm(0x400);
        // Corrupt embedded MCM magic
        bad[MMM_HEADER_LEN] = b'X';
        assert!(parse(&bad).is_err());

        // Corrupt table_p_ptr
        let mut bad2 = make_valid_bandai_mmm(0x400);
        bad2[0x1C..0x20].copy_from_slice(&0x0800_0000u32.to_le_bytes());
        assert!(parse(&bad2).is_err());

        // Truncate trailing table
        let raw = make_valid_bandai_mmm(0x400);
        assert!(parse(&raw[..raw.len() - 4]).is_err());
    }
}
