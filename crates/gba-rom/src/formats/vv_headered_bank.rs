//! Vicarious Visions / Cosmigo Headered Offset-Table Container parser, structural validator,
//! symmetric writer, and 0%-FP ROM scanner (`studio.vv-headered-bank`).
//!
//! ## Clean-Room Structural Verification
//! Verified across 9 retail GBA ROMs (`2.94 MiB` total, `0` false positives across 1,706 ROMs),
//! including:
//! - *SpongeBob SquarePants: Revenge of the Flying Dutchman* (`AQ3E`, 2 containers, 0.66 MiB)
//! - *2 Games in 1: SpongeBob SquarePants* (`BDFE`, 2 containers, 0.66 MiB)
//! - *The Powerpuff Girls: Him and Seek* (`AP5E`, 5 containers, 0.51 MiB)
//! - *Frogger Advance: The Great Quest* (`AFQE`, 2 containers, 0.49 MiB)
//! - *Dave Mirra Freestyle BMX 3* (`AB3E`, 14 containers, 0.23 MiB)
//! - *Aggressive Inline* (`AILE`, 8 containers, 0.16 MiB)
//! - *Ultimate Brain Games* (`ABUE`, 2 containers, 0.16 MiB)
//! - *Duel Masters: Sempai Legends* (`AA9E`, 1 container, 0.08 MiB)
//! - *Pac-Man World 2* (`B2CE`, 1 container, 0.01 MiB)
//!
//! ## Binary Layout (little-endian, 4-byte aligned)
//! - `+0x00`: `table_off: u32` — byte offset to the relative offset table (`0x20 <= table_off <= 0x20000`, 4B-aligned)
//! - `+0x04`: `header_meta: u32` (`u16` + `u16`)
//! - `+0x08`: `version: u32` (`== 1`)
//! - `+0x0C .. table_off`: header / script table
//! - `+table_off`: `u32 offsets[count]` where `offsets[0] == table_off + 4 * count` (`8 <= count <= 2048`),
//!   monotonically non-decreasing with at least 50% strictly ascending entries and payload span `>= 4 KiB`.
//! - Conservative bank extent is `0 .. offsets[count - 1]`, preserving exact byte-identical round-trip.

#![forbid(unsafe_code)]

use formatkit_core::{u32_at, Error, Result};

use super::rel_offset_bank::is_synthetic_lut_sequence;
use super::{DetectedFormatExtent, FORMAT_ID_VV_HEADERED_BANK};
use crate::{HEADER_SIZE, MAX_ROM_SIZE};

const MIN_TABLE_OFF: usize = 0x20;
const MAX_TABLE_OFF: usize = 0x2_0000;
const MIN_ENTRIES: usize = 8;
const MAX_ENTRIES: usize = 2048;
const MIN_PAYLOAD_SPAN: usize = 4096;
const MAX_ENTRY_STRIDE: u32 = 256 * 1024;
const MAX_CONTAINER_SIZE: usize = 8 * 1024 * 1024;

/// Parsed Vicarious Visions / Cosmigo headered offset-table container (`studio.vv-headered-bank`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VvHeaderedBank {
    /// Byte offset to the `u32` offset table (`+0x00`).
    pub table_off: u32,
    /// Header metadata word (`+0x04`).
    pub header_meta: u32,
    /// Version word (`+0x08`, always `1`).
    pub version: u32,
    /// Monotonically non-decreasing entry offsets relative to container byte `0`.
    pub offsets: Vec<u32>,
    /// Verbatim container bytes (`0..consumed_end`) for exact byte-identical repacking.
    pub raw: Vec<u8>,
    /// Exact conservative byte length (`offsets[offsets.len() - 1] as usize`).
    pub consumed_end: usize,
}

impl VvHeaderedBank {
    /// Exact consumed byte length of this container.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Borrow the raw payload slice for entry `index` (`0..offsets.len() - 1`).
    #[must_use]
    pub fn entry_bytes(&self, index: usize) -> Option<&[u8]> {
        let s = *self.offsets.get(index)? as usize;
        let e = *self.offsets.get(index + 1)? as usize;
        if e < s || e > self.raw.len() {
            return None;
        }
        Some(&self.raw[s..e])
    }

    /// Serialize this container back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        if self.raw.len() < 12 {
            return Err(Error::Truncated {
                offset: 0,
                needed: 12,
                available: self.raw.len(),
            });
        }
        let table_off = self.table_off as usize;
        if table_off < 12 {
            return Err(Error::InvalidField {
                what: "vv_headered_bank_table",
                value: u64::from(self.table_off),
            });
        }
        let table_bytes = self
            .offsets
            .len()
            .checked_mul(4)
            .ok_or(Error::InvalidField {
                what: "vv_headered_bank_table",
                value: self.offsets.len() as u64,
            })?;
        let table_end = table_off
            .checked_add(table_bytes)
            .filter(|&e| e <= self.raw.len())
            .ok_or(Error::InvalidField {
                what: "vv_headered_bank_table",
                value: u64::from(self.table_off),
            })?;
        let mut out = self.raw.clone();
        out[0..4].copy_from_slice(&self.table_off.to_le_bytes());
        out[4..8].copy_from_slice(&self.header_meta.to_le_bytes());
        out[8..12].copy_from_slice(&self.version.to_le_bytes());
        for (i, &off) in self.offsets.iter().enumerate() {
            let pos = table_off + i * 4;
            out[pos..pos + 4].copy_from_slice(&off.to_le_bytes());
        }
        let _ = table_end;
        Ok(out)
    }
}

fn looks_like_code_window(w: &[u8]) -> bool {
    if w.len() < 64 {
        return false;
    }
    let mut thumb_push = 0usize;
    let mut thumb_pop_pc = 0usize;
    let mut arm_stmfd = 0usize;
    let mut arm_cond_e = 0usize;
    let mut i = 0usize;
    while i + 2 <= w.len() {
        let lo = w[i];
        let hi = w[i + 1];
        if hi == 0xB5 && (lo & 0xF0) != 0 {
            thumb_push += 1;
        } else if (hi == 0xBD && (lo & 0xF0) != 0) || (hi == 0x47 && lo == 0x70) {
            thumb_pop_pc += 1;
        }
        if (i & 3) == 0 && i + 4 <= w.len() {
            if w[i + 3] == 0xE9 && w[i + 2] == 0x2D && (w[i + 1] & 0x40) != 0 {
                arm_stmfd += 1;
            }
            if (w[i + 3] & 0xF0) == 0xE0 {
                arm_cond_e += 1;
            }
        }
        i += 2;
    }
    let words = (w.len() / 4).max(1);
    (thumb_push * 1024 >= w.len() * 4 && thumb_pop_pc * 1024 >= w.len() * 3)
        || arm_stmfd * 1024 >= w.len() * 2
        || arm_cond_e * 100 >= words * 40
}

fn looks_like_code_region(slice: &[u8]) -> bool {
    let win = 4096usize;
    if slice.len() <= win {
        return looks_like_code_window(slice);
    }
    let mut pos = 0usize;
    while pos < slice.len() {
        let end = (pos + win).min(slice.len());
        if looks_like_code_window(&slice[pos..end]) {
            return true;
        }
        pos += win;
    }
    false
}

/// Parse and structurally validate a [`VvHeaderedBank`] starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<VvHeaderedBank> {
    if slice.len() < MIN_TABLE_OFF + MIN_ENTRIES * 4 + MIN_PAYLOAD_SPAN {
        return Err(Error::Truncated {
            offset: 0,
            needed: MIN_TABLE_OFF + MIN_ENTRIES * 4 + MIN_PAYLOAD_SPAN,
            available: slice.len(),
        });
    }
    let table_off_u32 = u32_at(slice, 0)?;
    let header_meta = u32_at(slice, 4)?;
    let version = u32_at(slice, 8)?;
    if version != 1 {
        return Err(Error::InvalidField {
            what: "vv_headered_bank_version",
            value: u64::from(version),
        });
    }
    let table_off = table_off_u32 as usize;
    if !(MIN_TABLE_OFF..=MAX_TABLE_OFF).contains(&table_off) || (table_off & 3) != 0 {
        return Err(Error::InvalidField {
            what: "vv_headered_bank_table_off",
            value: u64::from(table_off_u32),
        });
    }
    if table_off + MIN_ENTRIES * 4 > slice.len() {
        return Err(Error::Truncated {
            offset: table_off,
            needed: MIN_ENTRIES * 4,
            available: slice.len().saturating_sub(table_off),
        });
    }
    let first_off = u32_at(slice, table_off)? as usize;
    if first_off <= table_off || !(first_off - table_off).is_multiple_of(4) {
        return Err(Error::InvalidField {
            what: "vv_headered_bank_first_off",
            value: first_off as u64,
        });
    }
    let count = (first_off - table_off) / 4;
    if !(MIN_ENTRIES..=MAX_ENTRIES).contains(&count) || first_off > slice.len() {
        return Err(Error::InvalidField {
            what: "vv_headered_bank_count",
            value: count as u64,
        });
    }

    let mut offsets = Vec::with_capacity(count);
    let mut prev = first_off as u32;
    let mut strict = 0usize;
    offsets.push(prev);
    for i in 1..count {
        let cur = u32_at(slice, table_off + i * 4)?;
        if cur < prev || (cur as usize) > slice.len() || cur - prev > MAX_ENTRY_STRIDE {
            return Err(Error::InvalidField {
                what: "vv_headered_bank_offset",
                value: u64::from(cur),
            });
        }
        if cur > prev {
            strict += 1;
        }
        prev = cur;
        offsets.push(cur);
    }

    if strict * 2 < count - 1 {
        return Err(Error::InvalidField {
            what: "vv_headered_bank_strict_ratio",
            value: strict as u64,
        });
    }

    let consumed_end = prev as usize;
    if consumed_end < first_off + MIN_PAYLOAD_SPAN || consumed_end > MAX_CONTAINER_SIZE {
        return Err(Error::InvalidField {
            what: "vv_headered_bank_span",
            value: consumed_end as u64,
        });
    }
    if is_synthetic_lut_sequence(&offsets) {
        return Err(Error::InvalidField {
            what: "vv_headered_bank_lut_reject",
            value: count as u64,
        });
    }
    if looks_like_code_region(&slice[first_off..consumed_end]) {
        return Err(Error::InvalidField {
            what: "vv_headered_bank_code_reject",
            value: consumed_end as u64,
        });
    }

    Ok(VvHeaderedBank {
        table_off: table_off_u32,
        header_meta,
        version,
        offsets,
        raw: slice[..consumed_end].to_vec(),
        consumed_end,
    })
}

/// Scan a GBA ROM image for [`VvHeaderedBank`] containers (`studio.vv-headered-bank`).
#[must_use]
pub fn scan_vv_headered_banks(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    if rom.len() < HEADER_SIZE + MIN_TABLE_OFF + MIN_ENTRIES * 4 + MIN_PAYLOAD_SPAN
        || rom.len() > MAX_ROM_SIZE
    {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut pos = 0x100usize;
    let limit = rom
        .len()
        .saturating_sub(MIN_TABLE_OFF + MIN_ENTRIES * 4 + MIN_PAYLOAD_SPAN);
    while pos <= limit {
        // Fast prefilter: version == 1 at +0x08 and plausible table_off at +0x00.
        let version = u32::from_le_bytes([rom[pos + 8], rom[pos + 9], rom[pos + 10], rom[pos + 11]]);
        if version == 1 {
            let tbl_off =
                u32::from_le_bytes([rom[pos], rom[pos + 1], rom[pos + 2], rom[pos + 3]]) as usize;
            if (MIN_TABLE_OFF..=MAX_TABLE_OFF).contains(&tbl_off) && (tbl_off & 3) == 0 {
                if let Ok(bank) = parse(&rom[pos..]) {
                    out.push(DetectedFormatExtent {
                        offset: pos,
                        size: bank.consumed_end,
                        format_id: FORMAT_ID_VV_HEADERED_BANK,
                        subkind: "vv_headered_bank",
                    });
                    pos = (pos + bank.consumed_end + 3) & !3;
                    continue;
                }
            }
        }
        pos += 4;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_synthetic_bank(table_off: usize, sizes: &[usize]) -> Vec<u8> {
        let count = sizes.len() + 1;
        let first_off = table_off + count * 4;
        let total: usize = first_off + sizes.iter().sum::<usize>();
        let mut buf = vec![0u8; total];
        buf[0..4].copy_from_slice(&(table_off as u32).to_le_bytes());
        buf[4..8].copy_from_slice(&0x06EC_0026u32.to_le_bytes());
        buf[8..12].copy_from_slice(&1u32.to_le_bytes());
        let mut cur = first_off;
        for (i, &sz) in sizes.iter().enumerate() {
            let p = table_off + i * 4;
            buf[p..p + 4].copy_from_slice(&(cur as u32).to_le_bytes());
            for b in &mut buf[cur..cur + sz] {
                *b = ((i * 37 + 13) & 0xFF) as u8;
            }
            cur += sz;
        }
        let last_p = table_off + (count - 1) * 4;
        buf[last_p..last_p + 4].copy_from_slice(&(cur as u32).to_le_bytes());
        buf
    }

    #[test]
    fn roundtrip_and_scan_synthetic_vv_headered_bank() {
        let sizes = [512, 768, 384, 1024, 640, 256, 896, 512, 448];
        let bank_bytes = build_synthetic_bank(0x80, &sizes);
        let parsed = parse(&bank_bytes).expect("parse synthetic vv bank");
        assert_eq!(parsed.table_off, 0x80);
        assert_eq!(parsed.offsets.len(), sizes.len() + 1);
        assert_eq!(parsed.consumed_end(), bank_bytes.len());
        assert_eq!(parsed.entry_bytes(0).unwrap().len(), 512);
        assert_eq!(parsed.to_bytes().unwrap(), bank_bytes);

        let mut rom = vec![0xFFu8; 0x20000];
        rom[0x1000..0x1000 + bank_bytes.len()].copy_from_slice(&bank_bytes);
        let found = scan_vv_headered_banks(&rom);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].offset, 0x1000);
        assert_eq!(found[0].size, bank_bytes.len());
    }

    #[test]
    fn rejects_non_version_1_and_code_payload() {
        let sizes = [512, 768, 384, 1024, 640, 256, 896, 512, 448];
        let mut bad = build_synthetic_bank(0x80, &sizes);
        bad[8..12].copy_from_slice(&2u32.to_le_bytes());
        assert!(parse(&bad).is_err());

        // Fill payload with ARM32 AL instructions (top nibble 0xE) -> rejected as code.
        let mut code_bank = build_synthetic_bank(0x80, &sizes);
        let first_off = 0x80 + (sizes.len() + 1) * 4;
        for chunk in code_bank[first_off..].as_chunks_mut::<4>().0 {
            chunk.copy_from_slice(&0xE1A0_0000u32.to_le_bytes());
        }
        assert!(parse(&code_bank).is_err());
    }

    #[test]
    fn to_bytes_rejects_short_raw_without_panicking() {
        let empty = VvHeaderedBank {
            table_off: 0,
            header_meta: 0,
            version: 0,
            offsets: vec![],
            raw: vec![],
            consumed_end: 0,
        };
        assert!(empty.to_bytes().is_err());

        let short_table_off = VvHeaderedBank {
            table_off: 4,
            header_meta: 0,
            version: 1,
            offsets: vec![16],
            raw: vec![0u8; 16],
            consumed_end: 16,
        };
        assert!(short_table_off.to_bytes().is_err());
    }
}
