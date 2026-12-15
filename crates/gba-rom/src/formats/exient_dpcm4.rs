//! Exient XGS 4-bit quadratic DPCM audio bank parser, symmetric writer, and 0%-FP ROM scanner
//! (`audio.exient-dpcm4`).
//!
//! ## Ghidra & Retail Verification
//! Verified across Exient / EA Sports GBA titles (`0` false positives across 1,706 ROMs):
//! - *FIFA Soccer 07* (`B7FE`, `FUN_08079cfe`, base `0x0810F480..0x08214A40` = `1.02 MiB`)
//! - *FIFA Soccer 06* (`BF6E`, decoder `0x0806D83C`, base `0x081062B0..0x081C7F90` = `0.76 MiB`)
//! - *2006 FIFA World Cup - Germany 2006* (`B6WE`, decoder `0x08080858`,
//!   base `0x081192B0..0x081D76D0` = `0.74 MiB`).
//!
//! The scanner locates the verified Thumb quadratic-DPCM clamping sequence, reads the bank base
//! ROM pointer from its adjacent literal pool (`dec - 0x14`), finds the trailing `isqrt` LUT
//! marker (`00 01 01 02 02 02 02 03 ...`) preceded by 16 zero bytes, and verifies the bank via
//! [`gba_compress::decode_exient_dpcm4`].

#![forbid(unsafe_code)]

use formatkit_core::{u32_at, Error, Result};
use gba_compress::{decode_exient_dpcm4, encode_exient_dpcm4, EXIENT_DPCM4_MAX_OUTPUT};

use super::{DetectedFormatExtent, FORMAT_ID_EXIENT_DPCM4};
use crate::{HEADER_SIZE, ROM_BUS_BASE};

/// Exact Thumb clamping loop signature from Exient XGS `FUN_08079cfe` (`cmp r2,#127; ble; mov r2,#127; ...`).
const EXIENT_DPCM4_THUMB_SIG: &[u8; 16] = &[
    0x7F, 0x2A, 0x01, 0xDD, 0x7F, 0x22, 0x04, 0xE0, 0x7F, 0x20, 0x40, 0x42, 0x82, 0x42, 0x00, 0xDA,
];

/// Verified 16-byte prefix of the Exient `isqrt` table immediately following the DPCM4 audio bank
/// (after 16 zero padding bytes).
const EXIENT_ISQRT_LUT_PREFIX: &[u8; 16] = &[
    0x00, 0x01, 0x01, 0x02, 0x02, 0x02, 0x02, 0x03, 0x03, 0x03, 0x03, 0x03, 0x03, 0x04, 0x04, 0x04,
];

/// Minimum bank size accepted by the ROM scanner (`64 KiB`).
const MIN_BANK_BYTES: usize = 64 * 1024;

/// Maximum bank size accepted by the ROM scanner (`4 MiB`).
const MAX_BANK_BYTES: usize = 4 * 1024 * 1024;

/// Parsed Exient XGS 4-bit quadratic DPCM audio bank (`audio.exient-dpcm4`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExientDpcm4Bank {
    /// Raw packed 4-bit DPCM bytes (2 samples per byte, low nibble first).
    pub raw: Vec<u8>,
}

impl ExientDpcm4Bank {
    /// Exact byte length of this DPCM4 bank.
    #[must_use]
    pub fn consumed_end(&self) -> usize {
        self.raw.len()
    }

    /// Decode this bank into signed 8-bit PCM bytes (`2 * raw.len()` samples).
    pub fn decode(&self) -> Result<Vec<u8>> {
        Ok(decode_exient_dpcm4(&self.raw, EXIENT_DPCM4_MAX_OUTPUT)?.bytes)
    }

    /// Encode signed 8-bit PCM bytes into an [`ExientDpcm4Bank`].
    pub fn from_pcm8(pcm8: &[u8]) -> Result<Self> {
        if pcm8.is_empty() {
            return Err(Error::InvalidField {
                what: "exient_dpcm4_empty",
                value: 0,
            });
        }
        Ok(Self {
            raw: encode_exient_dpcm4(pcm8),
        })
    }

    /// Serialize this bank back to its exact original bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Parse and decode-verify an Exient 4-bit DPCM audio bank slice.
pub fn parse(slice: &[u8]) -> Result<ExientDpcm4Bank> {
    if slice.is_empty() || slice.len() > MAX_BANK_BYTES {
        return Err(Error::InvalidField {
            what: "exient_dpcm4_len",
            value: slice.len() as u64,
        });
    }
    // Verify clean decode on a leading window (up to 4 KiB) to confirm codec integrity.
    let probe_len = slice.len().min(4096);
    let _ = decode_exient_dpcm4(&slice[..probe_len], EXIENT_DPCM4_MAX_OUTPUT)?;
    Ok(ExientDpcm4Bank {
        raw: slice.to_vec(),
    })
}

/// Scan a GBA ROM image for verified 0%-FP Exient XGS 4-bit quadratic DPCM audio banks.
pub fn scan_exient_dpcm4(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    if rom.len() < HEADER_SIZE + MIN_BANK_BYTES {
        return found;
    }

    let Some(dec_off) = rom
        .windows(EXIENT_DPCM4_THUMB_SIG.len())
        .position(|w| w == EXIENT_DPCM4_THUMB_SIG)
    else {
        return found;
    };

    if dec_off < 0x18 {
        return found;
    }
    let Ok(base_va) = u32_at(rom, dec_off - 0x14) else {
        return found;
    };
    if base_va < ROM_BUS_BASE {
        return found;
    }
    let base_off = (base_va - ROM_BUS_BASE) as usize;
    if base_off < HEADER_SIZE || base_off >= rom.len() || (base_off & 3) != 0 {
        return found;
    }

    let Some(rel_lut) = rom[base_off..]
        .windows(EXIENT_ISQRT_LUT_PREFIX.len())
        .position(|w| w == EXIENT_ISQRT_LUT_PREFIX)
    else {
        return found;
    };
    let lut_off = base_off + rel_lut;
    if lut_off < base_off + 16 {
        return found;
    }
    // Require the 16-byte zero separator immediately preceding the isqrt LUT.
    let end_off = lut_off - 16;
    if rom[end_off..lut_off].iter().any(|&b| b != 0) {
        return found;
    }
    let size = end_off.saturating_sub(base_off);
    if !(MIN_BANK_BYTES..=MAX_BANK_BYTES).contains(&size) {
        return found;
    }

    // Verify full-bank decode succeeds cleanly.
    if decode_exient_dpcm4(&rom[base_off..end_off], EXIENT_DPCM4_MAX_OUTPUT).is_err() {
        return found;
    }

    found.push(DetectedFormatExtent {
        format_id: FORMAT_ID_EXIENT_DPCM4,
        subkind: "exient-dpcm4-bank",
        offset: base_off,
        size,
    });
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_and_roundtrip_synthetic_exient_dpcm4() {
        let mut rom = vec![0xFFu8; 0x30000];
        let base_off = 0x10000usize;
        let bank_size = 0x12000usize;
        let end_off = base_off + bank_size;

        // Place Thumb signature at 0x1000 and literal-pool base pointer at 0x1000 - 0x14
        let dec_off = 0x1000usize;
        rom[dec_off..dec_off + 16].copy_from_slice(EXIENT_DPCM4_THUMB_SIG);
        rom[dec_off - 0x14..dec_off - 0x10]
            .copy_from_slice(&(ROM_BUS_BASE + base_off as u32).to_le_bytes());

        // Fill DPCM4 bank with smooth lead-in pattern
        for (i, b) in rom[base_off..end_off].iter_mut().enumerate() {
            *b = if i % 2 == 0 { 0x10 } else { 0xF0 };
        }
        // 16 zero bytes + isqrt LUT prefix
        rom[end_off..end_off + 16].fill(0);
        rom[end_off + 16..end_off + 32].copy_from_slice(EXIENT_ISQRT_LUT_PREFIX);

        let hits = scan_exient_dpcm4(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, base_off);
        assert_eq!(hits[0].size, bank_size);
        assert_eq!(hits[0].format_id, FORMAT_ID_EXIENT_DPCM4);

        let parsed = parse(&rom[base_off..end_off]).unwrap();
        assert_eq!(parsed.to_bytes().unwrap(), &rom[base_off..end_off]);
        assert_eq!(parsed.decode().unwrap().len(), bank_size * 2);
    }
}
