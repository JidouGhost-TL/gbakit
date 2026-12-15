//! `comm-010` Indexed 100-String-Per-Block Raw LHA `-lh5-` Text Archive parser, symmetric
//! writer, and decompression-verified ROM scanner (`studio.comm10-lh5-text-bank`).
//!
//! Verified via clean-room disassembly of *Shin Megami Tensei: Devil Children - Messiah Riser*
//! (`BDLJ`, `0x08015414` archive reader + `0x0800D954` raw `-lh5-` decompressor) and confirmed
//! across 7 Japanese `comm-010` titles (`A3HJ`, `BPDJ`, `AVDJ`, `APJJ`, `BDLJ`, `BPQJ`, `B3PJ`,
//! `+2.16 MiB` net-new dark over `asset-maps-v28`).
//!
//! ## Container Format
//! - `0..2`: `id_count: u16` (`32..=32_768`)
//! - `2 .. 2 + 2 * id_count`: `id_map: [u16; id_count]` (`0xFFFF` = empty slot, else sequential
//!   string index `0..=max_slot`).
//! - `table_off = 2 + 2 * id_count`: `block_count` entries of `(rel_off: u32, decomp_size: u32)`
//!   where `block_count = (max_slot / 100) + 1` and `rel_off[0] == table_off + block_count * 8`.
//! - `rel_off[i]..`: `block_count` contiguous headerless LHA `-lh5-` streams, each decompressing
//!   to a `u32` string-offset table (`<= 100` strings per block) followed by NUL-terminated
//!   Shift-JIS strings.

#![forbid(unsafe_code)]

use std::collections::BTreeSet;

use formatkit_core::{u16_at, u32_at, Error, Result};
use gba_compress::decode_lh5_raw_with_consumed;

use super::{DetectedFormatExtent, FORMAT_ID_COMM10_LH5_TEXT_BANK};
use crate::{HEADER_SIZE, ROM_BUS_BASE};

/// Number of strings grouped into each `-lh5-` block (`0x64` = 100, verified in `BDLJ 0x0801545E`).
pub const COMM10_LH5_STRINGS_PER_BLOCK: usize = 100;
const MIN_ID_COUNT: usize = 32;
const MAX_ID_COUNT: usize = 32_768;
const MAX_BLOCKS: usize = 2_048;
const MIN_BLOCK_DECOMP: usize = 16;
const MAX_BLOCK_DECOMP: usize = 256 * 1024;
const MAX_LAST_BLOCK_COMP: usize = 256 * 1024;

/// One compressed block entry in a [`Comm10Lh5TextBank`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Comm10Lh5BlockEntry {
    /// Byte offset of the raw `-lh5-` stream relative to the start of the container.
    pub rel_offset: usize,
    /// Expected decompressed byte size of this block.
    pub decomp_size: usize,
    /// Exact compressed bytes consumed by the `-lh5-` decoder.
    pub comp_size: usize,
}

/// Parsed `comm-010` Indexed Raw `-lh5-` Text Archive (`studio.comm10-lh5-text-bank`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comm10Lh5TextBank {
    /// Number of ID slots in `id_map`.
    pub id_count: usize,
    /// Number of non-`0xFFFF` active IDs.
    pub active_ids: usize,
    /// Block descriptors with verified compressed/decompressed sizes.
    pub blocks: Vec<Comm10Lh5BlockEntry>,
    /// Exact raw container bytes (`0..consumed_end`) for byte-identical serialization.
    pub raw: Vec<u8>,
}

impl Comm10Lh5TextBank {
    /// Exact consumed byte length of this container.
    #[must_use]
    pub fn consumed_end(&self) -> usize {
        self.raw.len()
    }

    /// Serialize this container back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

fn validate_decompressed_string_block(data: &[u8]) -> bool {
    if data.len() < 8 {
        return false;
    }
    let first_off = u32::from_le_bytes([data[0], data[1], data[2], data[3]]) as usize;
    if first_off < 4 || (first_off & 3) != 0 || first_off >= data.len() {
        return false;
    }
    let table_entries = first_off / 4;
    if table_entries == 0 || table_entries > COMM10_LH5_STRINGS_PER_BLOCK {
        return false;
    }
    // Check that all string offsets in the block header are either 0 (unused trailing slot in the
    // final partial block) or lie inside the decompressed string payload, with >= 1 active offset.
    let mut valid_offsets = 0usize;
    for idx in 0..table_entries {
        let pos = idx * 4;
        let off = u32::from_le_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]])
            as usize;
        if off == 0 {
            continue;
        }
        if off < first_off || off >= data.len() {
            return false;
        }
        valid_offsets += 1;
    }
    if valid_offsets == 0 {
        return false;
    }
    // At least one NUL-terminated string in the string payload.
    data[first_off..].contains(&0)
}

/// Parse and strictly validate a `comm-010` Indexed Raw `-lh5-` Text Archive starting at `slice[0]`.
///
/// Performs full raw `-lh5-` decompression on every block and verifies its internal string-offset
/// table and NUL-terminated payload structure.
pub fn parse(slice: &[u8]) -> Result<Comm10Lh5TextBank> {
    if slice.len() < 16 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 16,
            available: slice.len(),
        });
    }
    let id_count = usize::from(u16_at(slice, 0)?);
    if !(MIN_ID_COUNT..=MAX_ID_COUNT).contains(&id_count) {
        return Err(Error::InvalidField {
            what: "comm10_lh5_id_count",
            value: id_count as u64,
        });
    }
    let table_off = 2 + id_count * 2;
    if table_off + 8 > slice.len() {
        return Err(Error::Truncated {
            offset: table_off,
            needed: 8,
            available: slice.len().saturating_sub(table_off),
        });
    }

    let first_rel = u32_at(slice, table_off)? as usize;
    let first_decomp = u32_at(slice, table_off + 4)? as usize;
    if first_rel <= table_off
        || !(first_rel - table_off).is_multiple_of(8)
        || !(MIN_BLOCK_DECOMP..=MAX_BLOCK_DECOMP).contains(&first_decomp)
    {
        return Err(Error::InvalidField {
            what: "comm10_lh5_first_block",
            value: first_rel as u64,
        });
    }
    let block_count = (first_rel - table_off) / 8;
    if block_count == 0 || block_count > MAX_BLOCKS || first_rel >= slice.len() {
        return Err(Error::InvalidField {
            what: "comm10_lh5_block_count",
            value: block_count as u64,
        });
    }

    // Validate monotonic block offset table before scanning id_map.
    let mut raw_blocks = Vec::with_capacity(block_count);
    raw_blocks.push((first_rel, first_decomp));
    let mut prev_rel = first_rel;
    for i in 1..block_count {
        let entry_off = table_off + i * 8;
        let rel = u32_at(slice, entry_off)? as usize;
        let decomp = u32_at(slice, entry_off + 4)? as usize;
        if rel <= prev_rel
            || rel >= slice.len()
            || !(MIN_BLOCK_DECOMP..=MAX_BLOCK_DECOMP).contains(&decomp)
        {
            return Err(Error::InvalidField {
                what: "comm10_lh5_block_entry",
                value: rel as u64,
            });
        }
        raw_blocks.push((rel, decomp));
        prev_rel = rel;
    }

    // Verify id_map active slots match block_count = (max_slot / 100) + 1.
    let mut active_ids = 0usize;
    let mut max_slot = 0usize;
    for k in 0..id_count {
        let v = u16_at(slice, 2 + k * 2)?;
        if v != 0xFFFF {
            active_ids += 1;
            let slot = usize::from(v);
            if slot > max_slot {
                max_slot = slot;
            }
        }
    }
    if active_ids < 4 || (max_slot / COMM10_LH5_STRINGS_PER_BLOCK) + 1 != block_count {
        return Err(Error::InvalidField {
            what: "comm10_lh5_slot_count",
            value: max_slot as u64,
        });
    }

    // Decompress and structurally verify every raw `-lh5-` block.
    let mut blocks = Vec::with_capacity(block_count);
    let mut total_end = first_rel;
    for i in 0..block_count {
        let (rel, decomp) = raw_blocks[i];
        let limit = if i + 1 < block_count {
            raw_blocks[i + 1].0
        } else {
            (rel + MAX_LAST_BLOCK_COMP).min(slice.len())
        };
        if rel >= limit {
            return Err(Error::Malformed("comm10_lh5: empty block span".into()));
        }
        let outcome = decode_lh5_raw_with_consumed(&slice[rel..limit], decomp, MAX_BLOCK_DECOMP)?;
        if outcome.bytes.len() != decomp || outcome.consumed == 0 {
            return Err(Error::Malformed(
                "comm10_lh5: decompressed size mismatch".into(),
            ));
        }
        if !validate_decompressed_string_block(&outcome.bytes) {
            return Err(Error::Malformed(
                "comm10_lh5: invalid decompressed string-offset block".into(),
            ));
        }
        let block_end = if i + 1 < block_count {
            raw_blocks[i + 1].0
        } else {
            rel + outcome.consumed
        };
        blocks.push(Comm10Lh5BlockEntry {
            rel_offset: rel,
            decomp_size: decomp,
            comp_size: block_end - rel,
        });
        total_end = block_end;
    }

    Ok(Comm10Lh5TextBank {
        id_count,
        active_ids,
        blocks,
        raw: slice[..total_end].to_vec(),
    })
}

/// Scan a GBA ROM image for decompression-verified `comm-010` Indexed Raw `-lh5-` Text Archives.
pub fn scan_comm10_lh5_text_banks(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    if rom.len() < HEADER_SIZE + 64 {
        return found;
    }

    let rom_end_bus = ROM_BUS_BASE + rom.len() as u32;
    let mut targets = BTreeSet::new();
    let mut pos = HEADER_SIZE;
    while pos + 4 <= rom.len() {
        let v = u32::from_le_bytes([rom[pos], rom[pos + 1], rom[pos + 2], rom[pos + 3]]);
        if v >= ROM_BUS_BASE + HEADER_SIZE as u32 && v < rom_end_bus && (v & 3) == 0 {
            targets.insert((v - ROM_BUS_BASE) as usize);
        }
        pos += 4;
    }

    let mut last_end = 0usize;
    for off in targets {
        if off < last_end {
            continue;
        }
        if let Ok(bank) = parse(&rom[off..]) {
            let size = bank.consumed_end();
            found.push(DetectedFormatExtent {
                format_id: FORMAT_ID_COMM10_LH5_TEXT_BANK,
                subkind: "comm10_lh5_text_bank",
                offset: off,
                size,
            });
            last_end = off + size;
        }
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use gba_compress::encode_lh5_raw;

    #[test]
    fn roundtrip_and_scan_comm10_lh5_text_bank() {
        // Build a synthetic 2-block comm-010 indexed raw-lh5 text bank (id_count = 128).
        let id_count: usize = 128;
        let mut blk0 = Vec::new();
        // 100 strings -> 100 u32 offsets (400 bytes) + simple strings
        let mut str_off = 400u32;
        let mut str_data = Vec::new();
        for i in 0..100u32 {
            blk0.extend_from_slice(&str_off.to_le_bytes());
            let s = format!("MSG_{i:03}\0");
            str_data.extend_from_slice(s.as_bytes());
            str_off += s.len() as u32;
        }
        blk0.extend_from_slice(&str_data);

        let mut blk1 = Vec::new();
        blk1.extend_from_slice(&8u32.to_le_bytes());
        blk1.extend_from_slice(&14u32.to_le_bytes());
        blk1.extend_from_slice(b"HELLO\0WORLD\0");

        let comp0 = encode_lh5_raw(&blk0).expect("encode blk0");
        let comp1 = encode_lh5_raw(&blk1).expect("encode blk1");

        let table_off = 2 + id_count * 2;
        let rel0 = table_off + 16;
        let rel1 = rel0 + comp0.len();

        let mut container = Vec::new();
        container.extend_from_slice(&(id_count as u16).to_le_bytes());
        for i in 0..id_count {
            let v: u16 = if i <= 101 { i as u16 } else { 0xFFFF };
            container.extend_from_slice(&v.to_le_bytes());
        }
        container.extend_from_slice(&(rel0 as u32).to_le_bytes());
        container.extend_from_slice(&(blk0.len() as u32).to_le_bytes());
        container.extend_from_slice(&(rel1 as u32).to_le_bytes());
        container.extend_from_slice(&(blk1.len() as u32).to_le_bytes());
        container.extend_from_slice(&comp0);
        container.extend_from_slice(&comp1);

        let parsed = parse(&container).expect("parse synthetic comm10 lh5 bank");
        assert_eq!(parsed.id_count, id_count);
        assert_eq!(parsed.blocks.len(), 2);
        assert_eq!(parsed.consumed_end(), container.len());
        assert_eq!(parsed.to_bytes().expect("to_bytes"), container);

        // Embed in synthetic ROM with a pointer in the header-adjacent rodata area.
        let mut rom = vec![0u8; 0x300];
        let bank_off = 0x300usize;
        let ptr = (ROM_BUS_BASE + bank_off as u32).to_le_bytes();
        rom[0x100..0x104].copy_from_slice(&ptr);
        rom.extend_from_slice(&container);
        rom.extend_from_slice(&[0xFF; 32]);

        let hits = scan_comm10_lh5_text_banks(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, bank_off);
        assert_eq!(hits[0].size, container.len());
    }
}
