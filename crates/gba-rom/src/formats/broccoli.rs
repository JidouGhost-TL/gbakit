//! Broccoli GBA studio container family parsers, decoders, byte-identical writers,
//! and 0%-FP ROM scanners:
//! - [`FORMAT_ID_BROCCOLI_MCM_PIPELINE`] (`studio.broccoli-mcm-pipeline`): multi-block
//!   (1..=4096 × 4 KiB) 6-mode GBA BIOS compression pipeline `MCM\0` container
//!   (`0x000` raw, `0x001` RLE, `0x002` LZ77, `0x003` Huffman, `0x103` Huffman→RLE,
//!   `0x203` Huffman→LZ77).
//! - [`FORMAT_ID_BROCCOLI_MMM`] (`studio.broccoli-mmm`): 40-byte `MMM\0` map / sprite-set
//!   container with 5 ROM pointers (`p0..=p4`) and exact end boundary `p4`.
//! - [`FORMAT_ID_BROCCOLI_DSC`] (`studio.broccoli-dsc`): `DSC\0` script / dialogue archive
//!   wrapping an `MCM\0` pipeline stream with `(count + 1)` decompressed offsets.
//! - [`FORMAT_ID_BROCCOLI_DMS`] (`studio.broccoli-dms`): `DMS\0` 3-section stage / map
//!   descriptor container (`p0 = +16`, `p1 -> m0/m1` with valid `MCM\0`, `p2 = end`).

use formatkit_core::{u16_at, u32_at, Error, Result};
use gba_compress::{decode_huffman, decode_lz77, decode_rle};

use super::{
    align_up_4, DetectedFormatExtent, FORMAT_ID_BROCCOLI_DMS, FORMAT_ID_BROCCOLI_DSC,
    FORMAT_ID_BROCCOLI_MCM_PIPELINE, FORMAT_ID_BROCCOLI_MMM,
};
use crate::{MAX_ROM_SIZE, ROM_BUS_BASE};

/// Four-byte `MCM\0` container magic.
pub const MAGIC_MCM: &[u8; 4] = b"MCM\0";
/// Four-byte `MMM\0` container magic.
pub const MAGIC_MMM: &[u8; 4] = b"MMM\0";
/// Four-byte `DSC\0` script archive magic.
pub const MAGIC_DSC: &[u8; 4] = b"DSC\0";
/// Four-byte `DMS\0` stage descriptor magic.
pub const MAGIC_DMS: &[u8; 4] = b"DMS\0";

const MCM_FIXED_HEADER_LEN: usize = 20;
const MCM_PAGE_SIZE: u32 = 0x1000;
const MCM_MAX_DECODED_SIZE: u32 = 0x0100_0000;
const MCM_MAX_BLOCKS: usize = 4096;
const MCM_STAGE_MAX_OUTPUT: usize = 0x10_0000;

const MMM_HEADER_LEN: usize = 40;
const MMM_MAX_SIZE: usize = 0x20_0000;

const DSC_FIXED_HEADER_LEN: usize = 16;
const DSC_MAX_RECORDS: usize = 4096;

const DMS_HEADER_LEN: usize = 16;
const DMS_SUB0_REL_OFFSET: u32 = 56;
const DMS_MAX_SIZE: usize = 0x10_0000;

const ROM_PTR_MAX: u32 = ROM_BUS_BASE + MAX_ROM_SIZE as u32;

/// Two-stage GBA BIOS compression pipeline mode for `studio.broccoli-mcm-pipeline`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McmCompressionMode {
    /// `0x000`: raw uncompressed page bytes.
    Raw,
    /// `0x001`: GBA BIOS RLE (`0x30`).
    Rle,
    /// `0x002`: GBA BIOS LZ77 (`0x10`).
    Lz77,
    /// `0x003`: GBA BIOS Huffman (`0x24` 4-bit or `0x28` 8-bit).
    Huffman,
    /// `0x103`: 2-stage Huffman (`0x24`/`0x28`) → RLE (`0x30`).
    HuffmanRle,
    /// `0x203`: 2-stage Huffman (`0x24`/`0x28`) → LZ77 (`0x10`).
    HuffmanLz77,
}

impl McmCompressionMode {
    /// Parse a 32-bit `flags` word into a supported `MCM\0` compression mode.
    #[must_use]
    pub const fn from_flags(flags: u32) -> Option<Self> {
        match flags {
            0x000 => Some(Self::Raw),
            0x001 => Some(Self::Rle),
            0x002 => Some(Self::Lz77),
            0x003 => Some(Self::Huffman),
            0x103 => Some(Self::HuffmanRle),
            0x203 => Some(Self::HuffmanLz77),
            _ => None,
        }
    }

    /// Return the canonical 32-bit `flags` word for this mode.
    #[must_use]
    pub const fn to_flags(self) -> u32 {
        match self {
            Self::Raw => 0x000,
            Self::Rle => 0x001,
            Self::Lz77 => 0x002,
            Self::Huffman => 0x003,
            Self::HuffmanRle => 0x103,
            Self::HuffmanLz77 => 0x203,
        }
    }
}

/// Parsed `studio.broccoli-mcm-pipeline` multi-block `MCM\0` container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BroccoliMcmAsset {
    /// Total uncompressed payload length in bytes (`1..=0x100000`).
    pub decoded_size: u32,
    /// Page size (always `0x1000`).
    pub page_size: u32,
    /// Number of 4 KiB pages (`1..=64`).
    pub block_count: u32,
    /// Compression pipeline mode.
    pub mode: McmCompressionMode,
    /// GBA ROM pointers (`0x08xxxxxx`) to each page block.
    pub block_ptrs: Vec<u32>,
    /// Exact raw bytes of the container for byte-identical repacking.
    pub raw: Vec<u8>,
    /// Exact consumed byte length (`raw.len()`).
    pub consumed_end: usize,
}

impl BroccoliMcmAsset {
    /// Exact consumed byte length of this container.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Decompress all blocks through the configured GBA BIOS pipeline.
    pub fn decode(&self) -> Result<Vec<u8>> {
        let hdr_end = MCM_FIXED_HEADER_LEN + self.block_ptrs.len() * 4;
        let first_ptr = *self.block_ptrs.first().ok_or(Error::InvalidField {
            what: "MCM block_ptrs empty",
            value: 0,
        })?;
        let base_addr = first_ptr
            .checked_sub(hdr_end as u32)
            .ok_or(Error::InvalidField {
                what: "MCM base_addr underflow",
                value: u64::from(first_ptr),
            })?;
        let (decoded, _) = decode_mcm_blocks(
            &self.raw,
            base_addr,
            self.decoded_size as usize,
            self.mode,
            &self.block_ptrs,
        )?;
        Ok(decoded)
    }

    /// Serialize this container back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

fn decode_mcm_blocks(
    data: &[u8],
    base_addr: u32,
    decoded_size: usize,
    mode: McmCompressionMode,
    block_ptrs: &[u32],
) -> Result<(Vec<u8>, usize)> {
    let hdr_end = MCM_FIXED_HEADER_LEN + block_ptrs.len() * 4;
    let mut out = Vec::with_capacity(decoded_size);
    let mut last_end = hdr_end;

    for &ptr in block_ptrs {
        if ptr < base_addr {
            return Err(Error::InvalidField {
                what: "MCM block pointer before base",
                value: u64::from(ptr),
            });
        }
        let po = (ptr - base_addr) as usize;
        if po < last_end || po >= data.len() || po > last_end.saturating_add(3) {
            return Err(Error::InvalidField {
                what: "MCM block pointer layout",
                value: u64::from(ptr),
            });
        }
        let exp_blk = (MCM_PAGE_SIZE as usize).min(decoded_size.saturating_sub(out.len()));
        if exp_blk == 0 {
            return Err(Error::InvalidField {
                what: "MCM excess block",
                value: out.len() as u64,
            });
        }

        let (blk, end) = match mode {
            McmCompressionMode::Raw => {
                let end = po.checked_add(exp_blk).ok_or(Error::InvalidField {
                    what: "MCM raw block overflow",
                    value: exp_blk as u64,
                })?;
                if end > data.len() {
                    return Err(Error::Truncated {
                        offset: po,
                        needed: exp_blk,
                        available: data.len().saturating_sub(po),
                    });
                }
                (data[po..end].to_vec(), end)
            }
            McmCompressionMode::Rle => {
                let r = decode_rle(&data[po..], exp_blk)?;
                (r.bytes, po + r.consumed)
            }
            McmCompressionMode::Lz77 => {
                let r = decode_lz77(&data[po..], exp_blk)?;
                (r.bytes, po + r.consumed)
            }
            McmCompressionMode::Huffman => {
                let r = decode_huffman(&data[po..], exp_blk)?;
                (r.bytes, po + r.consumed)
            }
            McmCompressionMode::HuffmanRle => {
                let mid = decode_huffman(&data[po..], MCM_STAGE_MAX_OUTPUT)?;
                let r2 = decode_rle(&mid.bytes, exp_blk)?;
                (r2.bytes, po + mid.consumed)
            }
            McmCompressionMode::HuffmanLz77 => {
                let mid = decode_huffman(&data[po..], MCM_STAGE_MAX_OUTPUT)?;
                let r2 = decode_lz77(&mid.bytes, exp_blk)?;
                (r2.bytes, po + mid.consumed)
            }
        };

        if blk.len() != exp_blk {
            return Err(Error::InvalidField {
                what: "MCM decoded block length mismatch",
                value: blk.len() as u64,
            });
        }
        out.extend_from_slice(&blk);
        last_end = end;
    }

    if out.len() != decoded_size {
        return Err(Error::InvalidField {
            what: "MCM total decoded size mismatch",
            value: out.len() as u64,
        });
    }

    Ok((out, last_end))
}

fn parse_mcm_inner(data: &[u8], expected_base_addr: Option<u32>) -> Result<BroccoliMcmAsset> {
    if data.len() < MCM_FIXED_HEADER_LEN + 4 {
        return Err(Error::Truncated {
            offset: 0,
            needed: MCM_FIXED_HEADER_LEN + 4,
            available: data.len(),
        });
    }
    if &data[..4] != MAGIC_MCM {
        let found = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
        return Err(Error::BadMagic {
            offset: 0,
            expected: u32::from_be_bytes(*MAGIC_MCM),
            found,
        });
    }

    let decoded_size = u32_at(data, 4)?;
    let page_size = u32_at(data, 8)?;
    let block_count = u32_at(data, 12)?;
    let flags = u32_at(data, 16)?;

    if page_size != MCM_PAGE_SIZE {
        return Err(Error::InvalidField {
            what: "MCM page_size",
            value: u64::from(page_size),
        });
    }
    if decoded_size == 0 || decoded_size > MCM_MAX_DECODED_SIZE {
        return Err(Error::InvalidField {
            what: "MCM decoded_size",
            value: u64::from(decoded_size),
        });
    }
    if block_count == 0 || (block_count as usize) > MCM_MAX_BLOCKS {
        return Err(Error::InvalidField {
            what: "MCM block_count",
            value: u64::from(block_count),
        });
    }
    let expected_blocks = decoded_size.div_ceil(page_size);
    if block_count != expected_blocks {
        return Err(Error::InvalidField {
            what: "MCM block_count page ceiling mismatch",
            value: u64::from(block_count),
        });
    }
    let mode = McmCompressionMode::from_flags(flags).ok_or(Error::InvalidField {
        what: "MCM compression flags",
        value: u64::from(flags),
    })?;

    let hdr_end = MCM_FIXED_HEADER_LEN + (block_count as usize) * 4;
    if hdr_end > data.len() {
        return Err(Error::Truncated {
            offset: MCM_FIXED_HEADER_LEN,
            needed: (block_count as usize) * 4,
            available: data.len().saturating_sub(MCM_FIXED_HEADER_LEN),
        });
    }

    let mut block_ptrs = Vec::with_capacity(block_count as usize);
    for k in 0..(block_count as usize) {
        block_ptrs.push(u32_at(data, MCM_FIXED_HEADER_LEN + k * 4)?);
    }

    let first_ptr = block_ptrs[0];
    let base_addr = match expected_base_addr {
        Some(expected) => {
            let want_first = expected
                .checked_add(hdr_end as u32)
                .ok_or(Error::InvalidField {
                    what: "MCM first block pointer overflow",
                    value: u64::from(expected),
                })?;
            if first_ptr != want_first {
                return Err(Error::InvalidField {
                    what: "MCM first block pointer mismatch",
                    value: u64::from(first_ptr),
                });
            }
            expected
        }
        None => {
            if !(ROM_BUS_BASE..ROM_PTR_MAX).contains(&first_ptr) {
                return Err(Error::InvalidField {
                    what: "MCM first block pointer out of ROM range",
                    value: u64::from(first_ptr),
                });
            }
            first_ptr
                .checked_sub(hdr_end as u32)
                .filter(|&b| b >= ROM_BUS_BASE)
                .ok_or(Error::InvalidField {
                    what: "MCM base_addr out of ROM range",
                    value: u64::from(first_ptr),
                })?
        }
    };

    let (_, consumed_end) =
        decode_mcm_blocks(data, base_addr, decoded_size as usize, mode, &block_ptrs)?;

    Ok(BroccoliMcmAsset {
        decoded_size,
        page_size,
        block_count,
        mode,
        block_ptrs,
        raw: data[..consumed_end].to_vec(),
        consumed_end,
    })
}

/// Parse and validate a `studio.broccoli-mcm-pipeline` container starting at `data[0]`.
pub fn parse_mcm(data: &[u8]) -> Result<BroccoliMcmAsset> {
    parse_mcm_inner(data, None)
}

/// Fast, panic-free structural detector for `studio.broccoli-mcm-pipeline`.
#[must_use]
pub fn detect_mcm(data: &[u8]) -> bool {
    parse_mcm(data).is_ok()
}

/// Scan a GBA ROM image for `studio.broccoli-mcm-pipeline` containers.
pub fn scan_broccoli_mcm_pipeline(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut hits = Vec::new();
    let n = rom.len().min(MAX_ROM_SIZE);
    let mut pos = 0usize;

    while pos + 4 <= n {
        let Some(rel) = rom[pos..n].windows(4).position(|w| w == MAGIC_MCM) else {
            break;
        };
        let i = pos + rel;
        if i.is_multiple_of(4) {
            let expected_base = ROM_BUS_BASE + i as u32;
            if let Ok(asset) = parse_mcm_inner(&rom[i..n], Some(expected_base)) {
                let end = i + asset.consumed_end;
                hits.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_BROCCOLI_MCM_PIPELINE,
                    subkind: "broccoli_mcm",
                    offset: i,
                    size: asset.consumed_end,
                });
                pos = align_up_4(end);
                continue;
            }
        }
        pos = i + 4;
    }

    hits
}

// ============================================================================
// studio.broccoli-mmm
// ============================================================================

/// Parsed `studio.broccoli-mmm` 40-byte structured map / sprite-set container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BroccoliMmmAsset {
    pub count0: u16,
    pub count1: u16,
    pub count2: u16,
    pub count3: u16,
    pub flags: u32,
    pub aux: u32,
    pub p0: u32,
    pub p1: u32,
    pub p2: u32,
    pub p3: u32,
    pub p4: u32,
    pub raw: Vec<u8>,
    pub consumed_end: usize,
}

impl BroccoliMmmAsset {
    /// Exact consumed byte length of this container.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// If the primary data section (`p0`) starts with an embedded `MCM\0` stream,
    /// decode and return its uncompressed payload.
    pub fn decode_embedded_mcm(&self) -> Result<Option<Vec<u8>>> {
        let primary = &self.raw[MMM_HEADER_LEN..];
        if primary.len() >= 4 && &primary[..4] == MAGIC_MCM {
            let mcm = parse_mcm_inner(primary, Some(self.p0))?;
            Ok(Some(mcm.decode()?))
        } else {
            Ok(None)
        }
    }

    /// Serialize this container back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

fn parse_mmm_inner(
    data: &[u8],
    expected_base_addr: Option<u32>,
    rom_end_addr: u32,
) -> Result<BroccoliMmmAsset> {
    if data.len() < MMM_HEADER_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: MMM_HEADER_LEN,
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

    let count0 = u16_at(data, 4)?;
    let count1 = u16_at(data, 6)?;
    let count2 = u16_at(data, 8)?;
    let count3 = u16_at(data, 10)?;
    let flags = u32_at(data, 12)?;
    let aux = u32_at(data, 16)?;
    let p0 = u32_at(data, 20)?;
    let p1 = u32_at(data, 24)?;
    let p2 = u32_at(data, 28)?;
    let p3 = u32_at(data, 32)?;
    let p4 = u32_at(data, 36)?;

    if count0 == 0 {
        return Err(Error::InvalidField {
            what: "Broccoli MMM count0",
            value: 0,
        });
    }

    let base_addr = match expected_base_addr {
        Some(expected) => {
            if p0 != expected.wrapping_add(MMM_HEADER_LEN as u32) {
                return Err(Error::InvalidField {
                    what: "Broccoli MMM p0 mismatch",
                    value: u64::from(p0),
                });
            }
            expected
        }
        None => {
            if p0 < ROM_BUS_BASE + MMM_HEADER_LEN as u32 || p0 >= ROM_PTR_MAX {
                return Err(Error::InvalidField {
                    what: "Broccoli MMM p0 out of ROM range",
                    value: u64::from(p0),
                });
            }
            p0 - MMM_HEADER_LEN as u32
        }
    };

    if !(p0 < p1 && p1 <= p2 && p2 <= p3 && p3 <= p4 && p4 <= rom_end_addr) {
        return Err(Error::InvalidField {
            what: "Broccoli MMM pointer monotonicity",
            value: u64::from(p4),
        });
    }

    let size = (p4 - base_addr) as usize;
    if size > MMM_MAX_SIZE || size > data.len() {
        return Err(Error::InvalidField {
            what: "Broccoli MMM container size",
            value: size as u64,
        });
    }

    if p4 - p3 != u32::from(count3) * 4 {
        return Err(Error::InvalidField {
            what: "Broccoli MMM trailing pointer table size",
            value: u64::from(p4 - p3),
        });
    }

    let p3_rel = (p3 - base_addr) as usize;
    for k in 0..usize::from(count3) {
        let ptr = u32_at(data, p3_rel + k * 4)?;
        if ptr != 0 && !(ROM_BUS_BASE..rom_end_addr).contains(&ptr) {
            return Err(Error::InvalidField {
                what: "Broccoli MMM trailing ROM pointer",
                value: u64::from(ptr),
            });
        }
    }

    // If primary section starts with MCM\0, it must pass full MCM pipeline decoding.
    if data[MMM_HEADER_LEN..size].len() >= 4 && &data[MMM_HEADER_LEN..MMM_HEADER_LEN + 4] == MAGIC_MCM
    {
        let _ = parse_mcm_inner(&data[MMM_HEADER_LEN..size], Some(p0))?;
    }

    Ok(BroccoliMmmAsset {
        count0,
        count1,
        count2,
        count3,
        flags,
        aux,
        p0,
        p1,
        p2,
        p3,
        p4,
        raw: data[..size].to_vec(),
        consumed_end: size,
    })
}

/// Parse and validate a `studio.broccoli-mmm` container starting at `data[0]`.
pub fn parse_mmm(data: &[u8]) -> Result<BroccoliMmmAsset> {
    parse_mmm_inner(data, None, ROM_PTR_MAX)
}

/// Fast, panic-free structural detector for `studio.broccoli-mmm`.
#[must_use]
pub fn detect_mmm(data: &[u8]) -> bool {
    parse_mmm(data).is_ok()
}

/// Scan a GBA ROM image for `studio.broccoli-mmm` containers.
pub fn scan_broccoli_mmm(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut hits = Vec::new();
    let n = rom.len().min(MAX_ROM_SIZE);
    let rom_end_addr = ROM_BUS_BASE + n as u32;
    let mut pos = 0usize;

    while pos + 4 <= n {
        let Some(rel) = rom[pos..n].windows(4).position(|w| w == MAGIC_MMM) else {
            break;
        };
        let i = pos + rel;
        if i.is_multiple_of(4) && i + MMM_HEADER_LEN <= n {
            let expected_base = ROM_BUS_BASE + i as u32;
            if let Ok(asset) = parse_mmm_inner(&rom[i..n], Some(expected_base), rom_end_addr) {
                let end = i + asset.consumed_end;
                hits.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_BROCCOLI_MMM,
                    subkind: "broccoli_mmm",
                    offset: i,
                    size: asset.consumed_end,
                });
                pos = align_up_4(end);
                continue;
            }
        }
        pos = i + 4;
    }

    hits
}

// ============================================================================
// studio.broccoli-dsc
// ============================================================================

/// Parsed `studio.broccoli-dsc` script / dialogue archive wrapping an `MCM\0` stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BroccoliDscAsset {
    /// Reserved field (always `0`).
    pub reserved: u32,
    /// GBA ROM pointer to the embedded `MCM\0` stream.
    pub mcm_ptr: u32,
    /// `(count + 1)` byte offsets into the decompressed `MCM\0` payload.
    pub offsets: Vec<u32>,
    /// Embedded `MCM\0` pipeline container.
    pub mcm: BroccoliMcmAsset,
    /// Exact consumed byte length.
    pub consumed_end: usize,
}

impl BroccoliDscAsset {
    /// Exact consumed byte length of this archive.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Number of script / dialogue records in this archive.
    #[must_use]
    pub fn record_count(&self) -> usize {
        self.offsets.len().saturating_sub(1)
    }

    /// Decompress the embedded `MCM\0` stream and split it into individual script records.
    pub fn decode_records(&self) -> Result<Vec<Vec<u8>>> {
        let decoded = self.mcm.decode()?;
        let count = self.record_count();
        let mut out = Vec::with_capacity(count);
        for k in 0..count {
            let start = self.offsets[k] as usize;
            let end = self.offsets[k + 1] as usize;
            if start > end || end > decoded.len() {
                return Err(Error::InvalidField {
                    what: "Broccoli DSC record range",
                    value: end as u64,
                });
            }
            out.push(decoded[start..end].to_vec());
        }
        Ok(out)
    }

    /// Serialize this archive back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let count = self.record_count() as u32;
        let mcm_bytes = self.mcm.to_bytes()?;
        let mut out = Vec::with_capacity(self.consumed_end);
        out.extend_from_slice(MAGIC_DSC);
        out.extend_from_slice(&self.reserved.to_le_bytes());
        out.extend_from_slice(&self.mcm_ptr.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        for &off in &self.offsets {
            out.extend_from_slice(&off.to_le_bytes());
        }
        out.extend_from_slice(&mcm_bytes);
        Ok(out)
    }
}

fn parse_dsc_inner(data: &[u8], expected_base_addr: Option<u32>) -> Result<BroccoliDscAsset> {
    if data.len() < DSC_FIXED_HEADER_LEN + 8 {
        return Err(Error::Truncated {
            offset: 0,
            needed: DSC_FIXED_HEADER_LEN + 8,
            available: data.len(),
        });
    }
    if &data[..4] != MAGIC_DSC {
        let found = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
        return Err(Error::BadMagic {
            offset: 0,
            expected: u32::from_be_bytes(*MAGIC_DSC),
            found,
        });
    }

    let reserved = u32_at(data, 4)?;
    let mcm_ptr = u32_at(data, 8)?;
    let count = u32_at(data, 12)? as usize;

    if reserved != 0 {
        return Err(Error::InvalidField {
            what: "Broccoli DSC reserved word",
            value: u64::from(reserved),
        });
    }
    if count == 0 || count > DSC_MAX_RECORDS {
        return Err(Error::InvalidField {
            what: "Broccoli DSC record count",
            value: count as u64,
        });
    }

    let mcm_rel = DSC_FIXED_HEADER_LEN + (count + 1) * 4;
    if mcm_rel >= data.len() {
        return Err(Error::Truncated {
            offset: DSC_FIXED_HEADER_LEN,
            needed: (count + 1) * 4,
            available: data.len().saturating_sub(DSC_FIXED_HEADER_LEN),
        });
    }

    if let Some(expected) = expected_base_addr {
        if mcm_ptr != expected.wrapping_add(mcm_rel as u32) {
            return Err(Error::InvalidField {
                what: "Broccoli DSC mcm_ptr mismatch",
                value: u64::from(mcm_ptr),
            });
        }
    } else if mcm_ptr < ROM_BUS_BASE + mcm_rel as u32 || mcm_ptr >= ROM_PTR_MAX {
        return Err(Error::InvalidField {
            what: "Broccoli DSC mcm_ptr out of ROM range",
            value: u64::from(mcm_ptr),
        });
    }

    let mut offsets = Vec::with_capacity(count + 1);
    for k in 0..=count {
        offsets.push(u32_at(data, DSC_FIXED_HEADER_LEN + k * 4)?);
    }
    if offsets[0] != 0 {
        return Err(Error::InvalidField {
            what: "Broccoli DSC offsets[0]",
            value: u64::from(offsets[0]),
        });
    }
    for k in 0..count {
        if offsets[k] > offsets[k + 1] {
            return Err(Error::InvalidField {
                what: "Broccoli DSC non-monotonic offsets",
                value: u64::from(offsets[k + 1]),
            });
        }
    }

    let mcm = parse_mcm_inner(&data[mcm_rel..], Some(mcm_ptr))?;
    if offsets[count] != mcm.decoded_size {
        return Err(Error::InvalidField {
            what: "Broccoli DSC sentinel offset != MCM decoded_size",
            value: u64::from(offsets[count]),
        });
    }

    let consumed_end = mcm_rel + mcm.consumed_end;
    Ok(BroccoliDscAsset {
        reserved,
        mcm_ptr,
        offsets,
        mcm,
        consumed_end,
    })
}

/// Parse and validate a `studio.broccoli-dsc` archive starting at `data[0]`.
pub fn parse_dsc(data: &[u8]) -> Result<BroccoliDscAsset> {
    parse_dsc_inner(data, None)
}

/// Fast, panic-free structural detector for `studio.broccoli-dsc`.
#[must_use]
pub fn detect_dsc(data: &[u8]) -> bool {
    parse_dsc(data).is_ok()
}

/// Scan a GBA ROM image for `studio.broccoli-dsc` archives.
pub fn scan_broccoli_dsc(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut hits = Vec::new();
    let n = rom.len().min(MAX_ROM_SIZE);
    let mut pos = 0usize;

    while pos + 4 <= n {
        let Some(rel) = rom[pos..n].windows(4).position(|w| w == MAGIC_DSC) else {
            break;
        };
        let i = pos + rel;
        if i.is_multiple_of(4) && i + 24 <= n {
            let expected_base = ROM_BUS_BASE + i as u32;
            if let Ok(asset) = parse_dsc_inner(&rom[i..n], Some(expected_base)) {
                let end = i + asset.consumed_end;
                hits.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_BROCCOLI_DSC,
                    subkind: "broccoli_dsc",
                    offset: i,
                    size: asset.consumed_end,
                });
                pos = align_up_4(end);
                continue;
            }
        }
        pos = i + 4;
    }

    hits
}

// ============================================================================
// studio.broccoli-dms
// ============================================================================

/// Parsed `studio.broccoli-dms` 3-section stage / map descriptor container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BroccoliDmsAsset {
    pub p0: u32,
    pub p1: u32,
    pub p2: u32,
    pub sub0: u32,
    pub sub1: u32,
    pub m0: u32,
    pub m1: u32,
    pub mcm0_decoded_size: u32,
    pub raw: Vec<u8>,
    pub consumed_end: usize,
}

impl BroccoliDmsAsset {
    /// Exact consumed byte length of this container.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Decode the primary tile/collision `MCM\0` stream at `m0`.
    pub fn decode_primary_mcm(&self) -> Result<Vec<u8>> {
        let base_addr = self.p0 - DMS_HEADER_LEN as u32;
        let m0_rel = (self.m0 - base_addr) as usize;
        let mcm = parse_mcm_inner(&self.raw[m0_rel..], Some(self.m0))?;
        mcm.decode()
    }

    /// Serialize this container back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

fn parse_dms_inner(
    data: &[u8],
    expected_base_addr: Option<u32>,
    rom_end_addr: u32,
) -> Result<BroccoliDmsAsset> {
    if data.len() < DMS_HEADER_LEN + 8 {
        return Err(Error::Truncated {
            offset: 0,
            needed: DMS_HEADER_LEN + 8,
            available: data.len(),
        });
    }
    if &data[..4] != MAGIC_DMS {
        let found = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
        return Err(Error::BadMagic {
            offset: 0,
            expected: u32::from_be_bytes(*MAGIC_DMS),
            found,
        });
    }

    let p0 = u32_at(data, 4)?;
    let p1 = u32_at(data, 8)?;
    let p2 = u32_at(data, 12)?;

    let base_addr = match expected_base_addr {
        Some(expected) => {
            if p0 != expected.wrapping_add(DMS_HEADER_LEN as u32) {
                return Err(Error::InvalidField {
                    what: "Broccoli DMS p0 mismatch",
                    value: u64::from(p0),
                });
            }
            expected
        }
        None => {
            if p0 < ROM_BUS_BASE + DMS_HEADER_LEN as u32 || p0 >= ROM_PTR_MAX {
                return Err(Error::InvalidField {
                    what: "Broccoli DMS p0 out of ROM range",
                    value: u64::from(p0),
                });
            }
            p0 - DMS_HEADER_LEN as u32
        }
    };

    if !(p0 < p1 && p1 < p2 && p2 < rom_end_addr) {
        return Err(Error::InvalidField {
            what: "Broccoli DMS pointer order",
            value: u64::from(p2),
        });
    }

    let size = (p2 - base_addr) as usize;
    if size > DMS_MAX_SIZE || size > data.len() {
        return Err(Error::InvalidField {
            what: "Broccoli DMS container size",
            value: size as u64,
        });
    }

    let p0_rel = (p0 - base_addr) as usize;
    let p1_rel = (p1 - base_addr) as usize;
    if p0_rel + 8 > size || p1_rel + 8 > size {
        return Err(Error::Truncated {
            offset: p1_rel,
            needed: 8,
            available: size.saturating_sub(p1_rel),
        });
    }

    let sub0 = u32_at(data, p0_rel)?;
    let sub1 = u32_at(data, p0_rel + 4)?;
    let m0 = u32_at(data, p1_rel)?;
    let m1 = u32_at(data, p1_rel + 4)?;

    if sub0 != base_addr.wrapping_add(DMS_SUB0_REL_OFFSET) || !(sub0 < sub1 && sub1 < p1) {
        return Err(Error::InvalidField {
            what: "Broccoli DMS stage sub-pointers",
            value: u64::from(sub0),
        });
    }
    if m0 != p1.wrapping_add(8) || !(m0 < m1 && m1 <= p2) {
        return Err(Error::InvalidField {
            what: "Broccoli DMS tile/collision pointers",
            value: u64::from(m0),
        });
    }

    let m0_rel = (m0 - base_addr) as usize;
    let mcm0 = parse_mcm_inner(&data[m0_rel..size], Some(m0))?;

    Ok(BroccoliDmsAsset {
        p0,
        p1,
        p2,
        sub0,
        sub1,
        m0,
        m1,
        mcm0_decoded_size: mcm0.decoded_size,
        raw: data[..size].to_vec(),
        consumed_end: size,
    })
}

/// Parse and validate a `studio.broccoli-dms` container starting at `data[0]`.
pub fn parse_dms(data: &[u8]) -> Result<BroccoliDmsAsset> {
    parse_dms_inner(data, None, ROM_PTR_MAX)
}

/// Fast, panic-free structural detector for `studio.broccoli-dms`.
#[must_use]
pub fn detect_dms(data: &[u8]) -> bool {
    parse_dms(data).is_ok()
}

/// Scan a GBA ROM image for `studio.broccoli-dms` containers.
pub fn scan_broccoli_dms(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut hits = Vec::new();
    let n = rom.len().min(MAX_ROM_SIZE);
    let rom_end_addr = ROM_BUS_BASE + n as u32;
    let mut pos = 0usize;

    while pos + 4 <= n {
        let Some(rel) = rom[pos..n].windows(4).position(|w| w == MAGIC_DMS) else {
            break;
        };
        let i = pos + rel;
        if i.is_multiple_of(4) && i + 24 <= n {
            let expected_base = ROM_BUS_BASE + i as u32;
            if let Ok(asset) = parse_dms_inner(&rom[i..n], Some(expected_base), rom_end_addr) {
                let end = i + asset.consumed_end;
                hits.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_BROCCOLI_DMS,
                    subkind: "broccoli_dms",
                    offset: i,
                    size: asset.consumed_end,
                });
                pos = align_up_4(end);
                continue;
            }
        }
        pos = i + 4;
    }

    hits
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use gba_compress::{encode_huffman_8bit, encode_lz77, encode_rle};

    pub(crate) fn build_mcm(base_addr: u32, mode: McmCompressionMode, payload: &[u8]) -> Vec<u8> {
        let page = MCM_PAGE_SIZE as usize;
        let block_count = payload.len().div_ceil(page);
        let hdr_end = MCM_FIXED_HEADER_LEN + block_count * 4;

        let mut encoded_blocks: Vec<Vec<u8>> = Vec::with_capacity(block_count);
        for chunk in payload.chunks(page) {
            let blk = match mode {
                McmCompressionMode::Raw => chunk.to_vec(),
                McmCompressionMode::Rle => encode_rle(chunk).unwrap(),
                McmCompressionMode::Lz77 => encode_lz77(chunk).unwrap(),
                McmCompressionMode::Huffman => encode_huffman_8bit(chunk).unwrap(),
                McmCompressionMode::HuffmanRle => {
                    let r = encode_rle(chunk).unwrap();
                    encode_huffman_8bit(&r).unwrap()
                }
                McmCompressionMode::HuffmanLz77 => {
                    let l = encode_lz77(chunk).unwrap();
                    encode_huffman_8bit(&l).unwrap()
                }
            };
            encoded_blocks.push(blk);
        }

        let mut ptrs = Vec::with_capacity(block_count);
        let mut cur = hdr_end;
        for blk in &encoded_blocks {
            ptrs.push(base_addr + cur as u32);
            cur = align_up_4(cur + blk.len());
        }

        let mut out = Vec::with_capacity(cur);
        out.extend_from_slice(MAGIC_MCM);
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(&MCM_PAGE_SIZE.to_le_bytes());
        out.extend_from_slice(&(block_count as u32).to_le_bytes());
        out.extend_from_slice(&mode.to_flags().to_le_bytes());
        for p in &ptrs {
            out.extend_from_slice(&p.to_le_bytes());
        }
        for (idx, blk) in encoded_blocks.iter().enumerate() {
            out.extend_from_slice(blk);
            if idx + 1 < encoded_blocks.len() {
                while !out.len().is_multiple_of(4) {
                    out.push(0);
                }
            }
        }
        out
    }

    #[test]
    fn mcm_all_six_modes_multi_block_roundtrip_and_decode() {
        let mut payload = Vec::with_capacity(0x1400);
        for i in 0..0x1400usize {
            payload.push(((i / 16) as u8).wrapping_mul(3).wrapping_add((i & 3) as u8));
        }

        let modes = [
            McmCompressionMode::Raw,
            McmCompressionMode::Rle,
            McmCompressionMode::Lz77,
            McmCompressionMode::Huffman,
            McmCompressionMode::HuffmanRle,
            McmCompressionMode::HuffmanLz77,
        ];

        for mode in modes {
            let base = ROM_BUS_BASE + 0x1000;
            let raw = build_mcm(base, mode, &payload);
            let parsed = parse_mcm(&raw).unwrap();
            assert_eq!(parsed.mode, mode);
            assert_eq!(parsed.block_count, 2);
            assert_eq!(parsed.decoded_size, payload.len() as u32);
            assert_eq!(parsed.consumed_end(), raw.len());
            assert_eq!(parsed.to_bytes().unwrap(), raw);
            assert_eq!(parsed.decode().unwrap(), payload);

            let mut rom = vec![0xFFu8; 0x6000];
            rom[0x1000..0x1000 + raw.len()].copy_from_slice(&raw);
            let hits = scan_broccoli_mcm_pipeline(&rom);
            assert_eq!(hits.len(), 1);
            assert_eq!(hits[0].format_id, FORMAT_ID_BROCCOLI_MCM_PIPELINE);
            assert_eq!(hits[0].offset, 0x1000);
            assert_eq!(hits[0].size, raw.len());
        }
    }

    #[test]
    fn mmm_roundtrip_and_embedded_mcm_decode() {
        let base_off = 0x400usize;
        let base = ROM_BUS_BASE + base_off as u32;
        let payload = vec![0x5Au8; 256];
        let mcm = build_mcm(base + MMM_HEADER_LEN as u32, McmCompressionMode::Rle, &payload);

        let p0 = base + MMM_HEADER_LEN as u32;
        let p1 = p0 + align_up_4(mcm.len()) as u32;
        let p2 = p1 + 8;
        let p3 = p2 + 4;
        let p4 = p3 + 8; // count3 = 2

        let mut raw = Vec::new();
        raw.extend_from_slice(MAGIC_MMM);
        raw.extend_from_slice(&4u16.to_le_bytes()); // count0
        raw.extend_from_slice(&1u16.to_le_bytes()); // count1
        raw.extend_from_slice(&1u16.to_le_bytes()); // count2
        raw.extend_from_slice(&2u16.to_le_bytes()); // count3
        raw.extend_from_slice(&0u32.to_le_bytes()); // flags
        raw.extend_from_slice(&0u32.to_le_bytes()); // aux
        raw.extend_from_slice(&p0.to_le_bytes());
        raw.extend_from_slice(&p1.to_le_bytes());
        raw.extend_from_slice(&p2.to_le_bytes());
        raw.extend_from_slice(&p3.to_le_bytes());
        raw.extend_from_slice(&p4.to_le_bytes());
        raw.extend_from_slice(&mcm);
        while raw.len() < (p1 - base) as usize {
            raw.push(0);
        }
        raw.extend_from_slice(&[0x11u8; 8]); // p1..p2
        raw.extend_from_slice(&[0x22u8; 4]); // p2..p3
        raw.extend_from_slice(&(ROM_BUS_BASE + 0x100).to_le_bytes());
        raw.extend_from_slice(&0u32.to_le_bytes());

        let parsed = parse_mmm(&raw).unwrap();
        assert_eq!(parsed.consumed_end(), raw.len());
        assert_eq!(parsed.to_bytes().unwrap(), raw);
        assert_eq!(parsed.decode_embedded_mcm().unwrap(), Some(payload));

        let mut rom = vec![0x00u8; 0x2000];
        rom[base_off..base_off + raw.len()].copy_from_slice(&raw);
        let hits = scan_broccoli_mmm(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].format_id, FORMAT_ID_BROCCOLI_MMM);
        assert_eq!(hits[0].offset, base_off);
        assert_eq!(hits[0].size, raw.len());
    }

    #[test]
    fn dsc_roundtrip_and_record_extraction() {
        let base_off = 0x800usize;
        let base = ROM_BUS_BASE + base_off as u32;
        let rec0 = b"HELLO_SCRIPT_0\0";
        let rec1 = b"SECOND_DIALOGUE_LINE\0";
        let mut combined = Vec::new();
        combined.extend_from_slice(rec0);
        combined.extend_from_slice(rec1);

        let mcm_rel = DSC_FIXED_HEADER_LEN + 3 * 4;
        let mcm_ptr = base + mcm_rel as u32;
        let mcm = build_mcm(mcm_ptr, McmCompressionMode::Lz77, &combined);

        let mut raw = Vec::new();
        raw.extend_from_slice(MAGIC_DSC);
        raw.extend_from_slice(&0u32.to_le_bytes()); // reserved
        raw.extend_from_slice(&mcm_ptr.to_le_bytes());
        raw.extend_from_slice(&2u32.to_le_bytes()); // count
        raw.extend_from_slice(&0u32.to_le_bytes());
        raw.extend_from_slice(&(rec0.len() as u32).to_le_bytes());
        raw.extend_from_slice(&(combined.len() as u32).to_le_bytes());
        raw.extend_from_slice(&mcm);

        let parsed = parse_dsc(&raw).unwrap();
        assert_eq!(parsed.record_count(), 2);
        assert_eq!(parsed.consumed_end(), raw.len());
        assert_eq!(parsed.to_bytes().unwrap(), raw);
        let recs = parsed.decode_records().unwrap();
        assert_eq!(recs[0], rec0);
        assert_eq!(recs[1], rec1);

        let mut rom = vec![0x00u8; 0x2000];
        rom[base_off..base_off + raw.len()].copy_from_slice(&raw);
        let hits = scan_broccoli_dsc(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].format_id, FORMAT_ID_BROCCOLI_DSC);
        assert_eq!(hits[0].offset, base_off);
        assert_eq!(hits[0].size, raw.len());
    }

    #[test]
    fn dms_roundtrip_and_primary_mcm_decode() {
        let base_off = 0x1000usize;
        let base = ROM_BUS_BASE + base_off as u32;
        let p0 = base + 16;
        let sub0 = base + 56;
        let sub1 = base + 80;
        let p1 = base + 112;
        let m0 = p1 + 8;

        let tile_data = vec![0x33u8; 128];
        let mcm0 = build_mcm(m0, McmCompressionMode::Huffman, &tile_data);
        let m1 = m0 + align_up_4(mcm0.len()) as u32;
        let p2 = m1 + 16;

        let mut raw = vec![0u8; (p2 - base) as usize];
        raw[0..4].copy_from_slice(MAGIC_DMS);
        raw[4..8].copy_from_slice(&p0.to_le_bytes());
        raw[8..12].copy_from_slice(&p1.to_le_bytes());
        raw[12..16].copy_from_slice(&p2.to_le_bytes());
        raw[16..20].copy_from_slice(&sub0.to_le_bytes());
        raw[20..24].copy_from_slice(&sub1.to_le_bytes());
        raw[112..116].copy_from_slice(&m0.to_le_bytes());
        raw[116..120].copy_from_slice(&m1.to_le_bytes());
        raw[120..120 + mcm0.len()].copy_from_slice(&mcm0);

        let parsed = parse_dms(&raw).unwrap();
        assert_eq!(parsed.consumed_end(), raw.len());
        assert_eq!(parsed.to_bytes().unwrap(), raw);
        assert_eq!(parsed.decode_primary_mcm().unwrap(), tile_data);

        let mut rom = vec![0x00u8; 0x3000];
        rom[base_off..base_off + raw.len()].copy_from_slice(&raw);
        let hits = scan_broccoli_dms(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].format_id, FORMAT_ID_BROCCOLI_DMS);
        assert_eq!(hits[0].offset, base_off);
        assert_eq!(hits[0].size, raw.len());
    }

    #[test]
    fn rejects_corrupt_and_false_positive_headers() {
        assert!(!detect_mcm(b"MCM\0\x00\x00\x00\x00\x00\x10\x00\x00\x01\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x08"));
        assert!(!detect_mmm(b"MMM\0\x00\x00\x00\x00"));
        assert!(!detect_dsc(b"DSC\0\x01\x00\x00\x00\x00\x00\x00\x08\x01\x00\x00\x00"));
        assert!(!detect_dms(b"DMS\0\x00\x00\x00\x00"));
    }
}
