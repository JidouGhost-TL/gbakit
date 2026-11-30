//! Griptonite 4-mode graphics container (Mode-3 Elias-gamma LZ77 + dictionary RLE banks)
//! parser, symmetric writer, and ROM scanner (`studio.griptonite-gfx`).
//!
//! Outer 4-byte graphics header (`u32 LE`):
//! - low byte `b0`: mode = `(b0 & 0x7F) >> 5` (`0` = raw DMA, `1` = BIOS RLE, `2` = BIOS LZ77,
//!   `3` = Griptonite Mode-3 codec, with `b0` in `{0x60, 0xE0}`)
//! - upper 24 bits (`word >> 8`): exact expected uncompressed byte length.
//!
//! Contiguous 4-byte-aligned Mode-3 streams are grouped into a single [`GriptoniteMode3Bank`] so
//! ROM asset maps remain compact while preserving 100% byte-identical repacking.

use formatkit_core::{u32_at, Error, Result};
use gba_compress::{decode_griptonite_m3, GRIPTONITE_M3_MAX_DICT, GRIPTONITE_M3_MAX_OUTPUT};

use super::{DetectedFormatExtent, FORMAT_ID_GRIPTONITE_GFX};

/// Minimum uncompressed byte length required for standalone Mode-3 detection.
const MIN_UNPACKED_LEN: usize = 32;

/// Minimum encoded Mode-3 stream size (4-byte outer + 4-byte inner + 4-byte dict + 4-byte word).
const MIN_ENCODED_LEN: usize = 16;

/// One verified Griptonite Mode-3 graphics entry inside a bank.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GriptoniteMode3Entry {
    /// Raw low byte of the 4-byte outer graphics header (`0x60` or `0xE0`).
    pub outer_flags: u8,
    /// Expected uncompressed byte count from the 24-bit outer header field.
    pub unpacked_size: u32,
    /// Raw encoded Mode-3 payload bytes (excluding the 4-byte outer header).
    pub encoded: Vec<u8>,
}

impl GriptoniteMode3Entry {
    /// Total serialized byte length of this entry (`4 + encoded.len()`).
    #[must_use]
    pub fn total_len(&self) -> usize {
        4 + self.encoded.len()
    }

    /// Decompress this Mode-3 entry's payload.
    pub fn decode(&self) -> Result<Vec<u8>> {
        let out = decode_griptonite_m3(&self.encoded, self.unpacked_size as usize)?;
        Ok(out.bytes)
    }
}

/// Contiguous bank of one or more Griptonite Mode-3 graphics entries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GriptoniteMode3Bank {
    /// Consecutive Mode-3 entries packed back-to-back.
    pub entries: Vec<GriptoniteMode3Entry>,
    /// Exact consumed byte length of the bank.
    pub consumed_end: usize,
}

impl GriptoniteMode3Bank {
    /// Exact consumed byte length of this bank.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Serialize this bank back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(self.consumed_end);
        for entry in &self.entries {
            let hdr = u32::from(entry.outer_flags) | (entry.unpacked_size << 8);
            out.extend_from_slice(&hdr.to_le_bytes());
            out.extend_from_slice(&entry.encoded);
        }
        Ok(out)
    }
}

#[inline]
fn prefilter_mode3(slice: &[u8]) -> Option<(u8, usize)> {
    if slice.len() < MIN_ENCODED_LEN {
        return None;
    }
    let w0 = u32_at(slice, 0).ok()?;
    let b0 = (w0 & 0xFF) as u8;
    if b0 != 0x60 && b0 != 0xE0 {
        return None;
    }
    let unpacked = (w0 >> 8) as usize;
    if !(MIN_UNPACKED_LEN..=GRIPTONITE_M3_MAX_OUTPUT).contains(&unpacked) {
        return None;
    }
    let w1 = u32_at(slice, 4).ok()?;
    let dict_len = (w1 & 0xFF) as usize;
    let dist_extra = ((w1 >> 16) & 0xFF) as u8;
    let prefix_bits = ((w1 >> 24) & 0xFF) as u8;
    if dict_len == 0
        || (dict_len & 3) != 0
        || dict_len > GRIPTONITE_M3_MAX_DICT
        || prefix_bits > 8
        || dist_extra > 16
    {
        return None;
    }
    Some((b0, unpacked))
}

fn parse_single_entry(slice: &[u8]) -> Option<GriptoniteMode3Entry> {
    let (outer_flags, unpacked) = prefilter_mode3(slice)?;
    let outcome = decode_griptonite_m3(&slice[4..], unpacked).ok()?;
    if outcome.bytes.len() != unpacked || outcome.consumed < 12 {
        return None;
    }
    Some(GriptoniteMode3Entry {
        outer_flags,
        unpacked_size: unpacked as u32,
        encoded: slice[4..4 + outcome.consumed].to_vec(),
    })
}

/// Parse a contiguous bank of one or more Griptonite Mode-3 graphics streams starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<GriptoniteMode3Bank> {
    let mut entries = Vec::new();
    let mut pos = 0usize;

    while pos < slice.len() {
        let Some(entry) = parse_single_entry(&slice[pos..]) else {
            break;
        };
        pos += entry.total_len();
        entries.push(entry);
    }

    if entries.is_empty() {
        return Err(Error::InvalidField {
            what: "Griptonite Mode-3 graphics header",
            value: u32_at(slice, 0).map(u64::from).unwrap_or(0),
        });
    }

    Ok(GriptoniteMode3Bank {
        entries,
        consumed_end: pos,
    })
}

/// Scan a GBA ROM image for Griptonite Mode-3 graphics banks.
pub fn scan_griptonite_gfx(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    let mut off = 0x100usize;
    while off + MIN_ENCODED_LEN <= rom.len() {
        if prefilter_mode3(&rom[off..]).is_some() {
            if let Ok(bank) = parse(&rom[off..]) {
                let size = bank.consumed_end;
                found.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_GRIPTONITE_GFX,
                    subkind: if bank.entries.len() > 1 {
                        "griptonite_m3_bank"
                    } else {
                        "griptonite_m3"
                    },
                    offset: off,
                    size,
                });
                off += size;
                continue;
            }
        }
        off += 4;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use gba_compress::encode_griptonite_m3;

    #[test]
    fn roundtrip_mode3_bank() {
        let raw0 = [0x11u8, 0x22, 0x33, 0x44].repeat(32);
        let raw1 = [0x00u8; 128];
        let enc0 = encode_griptonite_m3(&raw0).unwrap();
        let enc1 = encode_griptonite_m3(&raw1).unwrap();

        let mut buf = Vec::new();
        buf.extend_from_slice(&(0xE0u32 | ((raw0.len() as u32) << 8)).to_le_bytes());
        buf.extend_from_slice(&enc0);
        buf.extend_from_slice(&(0x60u32 | ((raw1.len() as u32) << 8)).to_le_bytes());
        buf.extend_from_slice(&enc1);

        let bank = parse(&buf).unwrap();
        assert_eq!(bank.entries.len(), 2);
        assert_eq!(bank.consumed_end(), buf.len());
        assert_eq!(bank.to_bytes().unwrap(), buf);
        assert_eq!(bank.entries[0].decode().unwrap(), raw0);
        assert_eq!(bank.entries[1].decode().unwrap(), raw1);
    }
}
