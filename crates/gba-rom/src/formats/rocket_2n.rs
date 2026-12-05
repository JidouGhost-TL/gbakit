//! Rocket Company relative-`u32` bank archive + `ECD\x01` + `end\x1a` parser, symmetric writer,
//! and ROM scanner (`studio.rocket-2n`).
//!
//! Layout (little-endian bank table, big-endian `ECD\x01` chunk headers):
//! - `+0x00`: `rel_offsets: [u32 LE; slot_count]`, where `slot_count = rel_offsets[0] / 4`
//!   (`slot_count >= 2`, `rel_offsets[0] % 4 == 0`).
//! - Up to `3` trailing `0x00000000` alignment padding slots may follow the last active offset so
//!   the offset table aligns to 16 bytes.
//! - Active offsets `rel_offsets[0..active_count]` (`active_count >= 2`) are strictly monotonically
//!   increasing relative to the bank start, with `rel_offsets[active_count - 1]` pointing directly
//!   to the `b"end\x1a"` (`65 6E 64 1A`) terminator sentinel.
//! - Sentinel: 16 bytes (`b"end\x1a"` + 12 zero bytes) when zero-padded, or 4 bytes (`b"end\x1a"`)
//!   when another bank follows immediately.
//! - Member payloads between consecutive offsets may begin with `b"ECD\x01"` (`45 43 44 01`,
//!   followed by big-endian `u32 header_len == 8`, `u32 comp_size`, `u32 decomp_size`).

use formatkit_core::{u32_at, Error, Result};

use super::{DetectedFormatExtent, FORMAT_ID_ROCKET_2N};

/// 4-byte bank terminator sentinel magic (`"end\x1a"`).
pub const END_SENTINEL_MAGIC: &[u8; 4] = b"end\x1a";
/// 4-byte compressed member header magic (`"ECD\x01"`).
pub const ECD01_MAGIC: &[u8; 4] = b"ECD\x01";
/// Byte length of an `ECD\x01` chunk header (`magic` + 3 big-endian `u32`s).
pub const ECD01_HEADER_LEN: usize = 16;

const MIN_ACTIVE_OFFSETS: usize = 2;
const MAX_TABLE_BYTES: usize = 0x20000; // up to 32,768 u32 slots
const MAX_PAD_SLOTS: usize = 3;

/// Parsed `ECD\x01` compressed chunk header inside a Rocket 2N bank member.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ecd01Header {
    /// Header length field (always `8` in valid `ECD\x01` chunks).
    pub header_len: u32,
    /// Compressed payload size in bytes.
    pub comp_size: u32,
    /// Decompressed output size in bytes.
    pub decomp_size: u32,
}

impl Ecd01Header {
    /// Parse a 16-byte `ECD\x01` header starting at `slice[0]`.
    pub fn parse(slice: &[u8]) -> Result<Self> {
        if slice.len() < ECD01_HEADER_LEN {
            return Err(Error::Truncated {
                offset: 0,
                needed: ECD01_HEADER_LEN,
                available: slice.len(),
            });
        }
        if &slice[0..4] != ECD01_MAGIC {
            return Err(Error::InvalidField {
                what: "ECD\\x01 magic",
                value: 0,
            });
        }
        let header_len = u32::from_be_bytes([slice[4], slice[5], slice[6], slice[7]]);
        if header_len != 8 {
            return Err(Error::InvalidField {
                what: "ECD\\x01 header_len must be 8",
                value: u64::from(header_len),
            });
        }
        let comp_size = u32::from_be_bytes([slice[8], slice[9], slice[10], slice[11]]);
        let decomp_size = u32::from_be_bytes([slice[12], slice[13], slice[14], slice[15]]);
        if comp_size == 0 || decomp_size == 0 {
            return Err(Error::InvalidField {
                what: "ECD\\x01 zero size",
                value: 0,
            });
        }
        Ok(Self {
            header_len,
            comp_size,
            decomp_size,
        })
    }
}

/// Parsed Rocket Company relative-`u32` bank archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rocket2nBank {
    /// Strictly increasing relative offsets (`rel_offsets[0]` = table size,
    /// `rel_offsets.last()` = offset of `end\x1a` sentinel).
    pub rel_offsets: Vec<u32>,
    /// Number of trailing `0x00000000` alignment padding slots in the offset table (`0..=3`).
    pub table_pad_slots: usize,
    /// Raw concatenated payload region from `table_bytes` to `end_sentinel_offset`.
    pub data_region: Vec<u8>,
    /// Sentinel length (`4` for `b"end\x1a"`, or `16` for `b"end\x1a"` + 12 zero bytes).
    pub sentinel_len: usize,
    /// Exact consumed byte length of this bank archive.
    pub consumed_end: usize,
}

impl Rocket2nBank {
    /// Exact consumed byte length of this bank archive.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Number of data members (`rel_offsets.len() - 1`).
    #[must_use]
    pub fn member_count(&self) -> usize {
        self.rel_offsets.len().saturating_sub(1)
    }

    /// Byte size of the offset table (including any trailing zero padding slots).
    #[must_use]
    pub fn table_bytes(&self) -> usize {
        (self.rel_offsets.len() + self.table_pad_slots) * 4
    }

    /// Borrow the raw bytes for member `index` (`0..member_count()`).
    #[must_use]
    pub fn member_bytes(&self, index: usize) -> Option<&[u8]> {
        let start = *self.rel_offsets.get(index)? as usize;
        let end = *self.rel_offsets.get(index + 1)? as usize;
        let base = self.table_bytes();
        let rel_start = start.checked_sub(base)?;
        let rel_end = end.checked_sub(base)?;
        self.data_region.get(rel_start..rel_end)
    }

    /// List `(member_index, Ecd01Header)` for all members starting with a valid `ECD\x01` header.
    #[must_use]
    pub fn ecd_members(&self) -> Vec<(usize, Ecd01Header)> {
        let mut out = Vec::new();
        for idx in 0..self.member_count() {
            if let Some(bytes) = self.member_bytes(idx) {
                if let Ok(hdr) = Ecd01Header::parse(bytes) {
                    out.push((idx, hdr));
                }
            }
        }
        out
    }

    /// Serialize this bank archive back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        if self.rel_offsets.len() < MIN_ACTIVE_OFFSETS {
            return Err(Error::InvalidField {
                what: "Rocket 2N bank requires at least 2 offsets",
                value: self.rel_offsets.len() as u64,
            });
        }
        if self.sentinel_len != 4 && self.sentinel_len != 16 {
            return Err(Error::InvalidField {
                what: "Rocket 2N sentinel length must be 4 or 16",
                value: self.sentinel_len as u64,
            });
        }
        let mut out = Vec::with_capacity(self.consumed_end);
        for &off in &self.rel_offsets {
            out.extend_from_slice(&off.to_le_bytes());
        }
        for _ in 0..self.table_pad_slots {
            out.extend_from_slice(&0u32.to_le_bytes());
        }
        out.extend_from_slice(&self.data_region);
        out.extend_from_slice(END_SENTINEL_MAGIC);
        if self.sentinel_len == 16 {
            out.extend_from_slice(&[0u8; 12]);
        }
        Ok(out)
    }
}

/// Parse a Rocket Company relative-`u32` bank archive starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<Rocket2nBank> {
    if slice.len() < 12 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 12,
            available: slice.len(),
        });
    }
    let first = u32_at(slice, 0)? as usize;
    if !(MIN_ACTIVE_OFFSETS * 4..=MAX_TABLE_BYTES).contains(&first)
        || !first.is_multiple_of(4)
        || first + 4 > slice.len()
    {
        return Err(Error::InvalidField {
            what: "Rocket 2N offset table size",
            value: first as u64,
        });
    }
    let slot_count = first / 4;
    let mut raw_slots = Vec::with_capacity(slot_count);
    for i in 0..slot_count {
        raw_slots.push(u32_at(slice, i * 4)?);
    }

    // Trim up to 3 trailing 0x00000000 alignment padding slots.
    let mut pad_slots = 0usize;
    while pad_slots < MAX_PAD_SLOTS
        && raw_slots.len().saturating_sub(pad_slots) > MIN_ACTIVE_OFFSETS
        && raw_slots[raw_slots.len() - 1 - pad_slots] == 0
    {
        pad_slots += 1;
    }
    let active_count = slot_count - pad_slots;
    if active_count < MIN_ACTIVE_OFFSETS {
        return Err(Error::InvalidField {
            what: "Rocket 2N active offset count",
            value: active_count as u64,
        });
    }

    let rel_offsets = raw_slots[..active_count].to_vec();
    for i in 0..active_count - 1 {
        if rel_offsets[i] >= rel_offsets[i + 1] {
            return Err(Error::InvalidField {
                what: "Rocket 2N non-monotonic relative offsets",
                value: u64::from(rel_offsets[i + 1]),
            });
        }
    }

    let end_off = *rel_offsets.last().expect("active_count >= 2") as usize;
    if end_off.checked_add(4).is_none_or(|end| end > slice.len()) {
        return Err(Error::Truncated {
            offset: end_off,
            needed: 4,
            available: slice.len().saturating_sub(end_off),
        });
    }
    if &slice[end_off..end_off + 4] != END_SENTINEL_MAGIC {
        return Err(Error::InvalidField {
            what: "Rocket 2N missing end\\x1a sentinel",
            value: end_off as u64,
        });
    }

    let sentinel_len = if end_off
        .checked_add(16)
        .and_then(|end| slice.get(end_off + 4..end))
        == Some(&[0u8; 12])
    {
        16
    } else {
        4
    };
    let consumed_end = end_off + sentinel_len;

    Ok(Rocket2nBank {
        rel_offsets,
        table_pad_slots: pad_slots,
        data_region: slice[first..end_off].to_vec(),
        sentinel_len,
        consumed_end,
    })
}

/// Check if a candidate bank starting at `base` terminates cleanly at `end_pos`.
fn try_match_bank_at(rom: &[u8], base: usize, end_pos: usize) -> Option<Rocket2nBank> {
    if base + 8 > end_pos {
        return None;
    }
    let first = u32_at(rom, base).ok()? as usize;
    if !(MIN_ACTIVE_OFFSETS * 4..=MAX_TABLE_BYTES).contains(&first)
        || !first.is_multiple_of(4)
        || base + first > end_pos
    {
        return None;
    }
    let slot_count = first / 4;
    let target_rel = u32::try_from(end_pos - base).ok()?;

    // Fast prefilter: verify `target_rel` sits in one of the last `1 + MAX_PAD_SLOTS` slots.
    let mut matched = false;
    for pad in 0..=MAX_PAD_SLOTS.min(slot_count.saturating_sub(MIN_ACTIVE_OFFSETS)) {
        let idx = slot_count - 1 - pad;
        if u32_at(rom, base + idx * 4).ok() == Some(target_rel) {
            matched = true;
            break;
        }
    }
    if !matched {
        return None;
    }

    let bank = parse(&rom[base..]).ok()?;
    if base + *bank.rel_offsets.last()? as usize == end_pos {
        Some(bank)
    } else {
        None
    }
}

/// Scan a GBA ROM image for verified Rocket Company relative-`u32` bank archives.
#[must_use]
pub fn scan_rocket_2n(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut out = Vec::new();
    if rom.len() < 16 {
        return out;
    }

    // Collect all 4-byte-aligned `end\x1a` sentinel positions.
    let mut sentinels = Vec::new();
    let mut pos = 0usize;
    while pos + 4 <= rom.len() {
        if &rom[pos..pos + 4] == END_SENTINEL_MAGIC {
            sentinels.push(pos);
        }
        pos += 4;
    }

    const MAX_FAILED_BACKWARD_PROBES: usize = 64;
    let mut failed_backward_probes = 0usize;
    let mut search_floor = 0usize;
    for end_pos in sentinels {
        if end_pos < search_floor + 8 {
            continue;
        }

        // Fast path: consecutive banks commonly start immediately after the previous bank's
        // sentinel (`search_floor`).
        let matched = if let Some(bank) = try_match_bank_at(rom, search_floor, end_pos) {
            Some((search_floor, bank))
        } else if failed_backward_probes < MAX_FAILED_BACKWARD_PROBES {
            // General search for the earliest valid bank base in `search_floor..end_pos`.
            let mut found = None;
            let mut base = search_floor;
            while base + 8 <= end_pos {
                if let Some(bank) = try_match_bank_at(rom, base, end_pos) {
                    found = Some((base, bank));
                    break;
                }
                base += 4;
            }
            if found.is_none() {
                failed_backward_probes += 1;
            }
            found
        } else {
            None
        };

        if let Some((base, bank)) = matched {
            let subkind = if bank.ecd_members().is_empty() {
                "rocket-2n-bank"
            } else {
                "rocket-2n-ecd-bank"
            };
            let size = bank.consumed_end();
            out.push(DetectedFormatExtent {
                format_id: FORMAT_ID_ROCKET_2N,
                subkind,
                offset: base,
                size,
            });
            search_floor = base + size;
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_ecd_payload(comp_sz: u32, decomp_sz: u32) -> Vec<u8> {
        let mut buf = Vec::with_capacity(16 + comp_sz as usize);
        buf.extend_from_slice(ECD01_MAGIC);
        buf.extend_from_slice(&8u32.to_be_bytes());
        buf.extend_from_slice(&comp_sz.to_be_bytes());
        buf.extend_from_slice(&decomp_sz.to_be_bytes());
        buf.extend_from_slice(&vec![0xABu8; comp_sz as usize]);
        buf
    }

    fn make_bank(members: &[Vec<u8>], pad_slots: usize, sentinel_len: usize) -> Vec<u8> {
        let active = members.len() + 1;
        let table_bytes = (active + pad_slots) * 4;
        let mut rel_offsets = Vec::with_capacity(active);
        let mut cur = table_bytes as u32;
        rel_offsets.push(cur);
        let mut data = Vec::new();
        for m in members {
            data.extend_from_slice(m);
            cur += m.len() as u32;
            rel_offsets.push(cur);
        }
        let bank = Rocket2nBank {
            rel_offsets,
            table_pad_slots: pad_slots,
            data_region: data,
            sentinel_len,
            consumed_end: cur as usize + sentinel_len,
        };
        bank.to_bytes().expect("serialize bank")
    }

    #[test]
    fn roundtrip_bank_with_ecd_and_padding_slots() {
        let m0 = make_ecd_payload(0x20, 0x80);
        let m1 = vec![0x11u8; 0x30];
        let raw = make_bank(&[m0.clone(), m1.clone()], 1, 16);

        let parsed = parse(&raw).expect("parse bank");
        assert_eq!(parsed.member_count(), 2);
        assert_eq!(parsed.table_pad_slots, 1);
        assert_eq!(parsed.sentinel_len, 16);
        assert_eq!(parsed.consumed_end(), raw.len());
        assert_eq!(parsed.member_bytes(0), Some(m0.as_slice()));
        assert_eq!(parsed.member_bytes(1), Some(m1.as_slice()));
        let ecds = parsed.ecd_members();
        assert_eq!(ecds.len(), 1);
        assert_eq!(ecds[0].0, 0);
        assert_eq!(ecds[0].1.comp_size, 0x20);
        assert_eq!(ecds[0].1.decomp_size, 0x80);
        assert_eq!(parsed.to_bytes().expect("repack"), raw);
    }

    #[test]
    fn scan_back_to_back_banks_with_4b_and_16b_sentinels() {
        let b0 = make_bank(&[make_ecd_payload(0x10, 0x40), vec![0x22; 0x10]], 0, 4);
        let b1 = make_bank(&[vec![0x33; 0x20], vec![0x44; 0x20]], 2, 16);
        let mut rom = vec![0xFFu8; 0x100];
        rom.extend_from_slice(&b0);
        rom.extend_from_slice(&b1);
        rom.extend_from_slice(&[0xFFu8; 0x100]);

        let found = scan_rocket_2n(&rom);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].offset, 0x100);
        assert_eq!(found[0].size, b0.len());
        assert_eq!(found[1].offset, 0x100 + b0.len());
        assert_eq!(found[1].size, b1.len());
    }

    #[test]
    fn rejects_invalid_and_truncated_inputs() {
        assert!(parse(&[]).is_err());
        assert!(parse(&[0u8; 16]).is_err());
        assert!(Ecd01Header::parse(b"ECD\x01").is_err());
        let mut bad_ecd = make_ecd_payload(0x10, 0x20);
        bad_ecd[7] = 9; // header_len != 8
        assert!(Ecd01Header::parse(&bad_ecd).is_err());
    }
}
