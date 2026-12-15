//! Camelot Negative-Size M4A 4-bit DPCM Audio Sample (`audio.camelot-m4a-dpcm`).
//!
//! Used by Camelot's extended M4A sound engine in *Mario Tennis: Power Tour* (`BTME`,
//! 541 chained voice samples / 3.35 MiB).
//!
//! ## Layout
//! Standard 16-byte Nintendo M4A `WaveData` header with a **negative signed `size`**
//! field signaling 4-bit compressed voice samples:
//! - `+0x00`: `flags: u32` LE (`0x0000_0000` or `0x4000_0000`)
//! - `+0x04`: `freq_adj: u32` LE (`0x0020_0000..=0x0200_0000`, `(freq_adj & 0x3FF) == 0`)
//! - `+0x08`: `loop_start: u32` LE (`0`)
//! - `+0x0C`: `neg_samples: i32` LE (`< 0`, `samples = neg_samples.unsigned_abs()`,
//!   `64 <= samples <= 524_288`, `samples % 8 == 0`)
//! - `+0x10 .. +0x14 + samples / 2`: 4-byte codec state/guard + `samples / 2` bytes of
//!   4-bit DPCM nibbles (exact total span = `20 + samples / 2` bytes, verified with `diff == 0`
//!   across all 159 consecutive entries in `BTME` voicegroup `0x2545e4` and all 541 samples
//!   across 7 contiguous banks).

#![forbid(unsafe_code)]

use formatkit_core::{u32_at, Error, Result};

use super::{DetectedFormatExtent, FORMAT_ID_CAMELOT_M4A_DPCM};

/// Fixed 16-byte M4A `WaveData` header length.
pub const CAMELOT_M4A_DPCM_HEADER_LEN: usize = 16;

/// Additional 4-byte state/guard overhead per Camelot negative-size M4A DPCM block.
pub const CAMELOT_M4A_DPCM_EXTRA_LEN: usize = 4;

/// Minimum decoded sample count accepted.
const MIN_SAMPLES: usize = 64;

/// Maximum decoded sample count accepted (512 Ki samples -> 256 KiB payload).
const MAX_SAMPLES: usize = 524_288;

/// Minimum contiguous back-to-back chained samples required to admit a bank (`0` FP).
const MIN_CHAIN_LEN: usize = 4;

/// Minimum ROM offset before scanning (skip early boot/code region).
const MIN_SCAN_OFFSET: usize = 0x10000;

/// Parsed Camelot negative-size M4A 4-bit DPCM audio sample (`audio.camelot-m4a-dpcm`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CamelotM4aDpcmSample {
    /// Header flags (`0` or `0x4000_0000`).
    pub flags: u32,
    /// M4A frequency adjustment word (`freq_hz * 1024`).
    pub freq_adj: u32,
    /// Loop start offset (`0`).
    pub loop_start: u32,
    /// Decoded sample count (`(-size_i32) as u32`).
    pub sample_count: u32,
    /// Verbatim sample bytes (`0..consumed_end`) for byte-identical repacking.
    pub raw: Vec<u8>,
    /// Exact consumed byte length (`20 + sample_count / 2`).
    pub consumed_end: usize,
}

impl CamelotM4aDpcmSample {
    /// Exact consumed byte length of this sample block.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Serialize back to exact original bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Validate a 16-byte header at `slice[0..16]` and return `(flags, freq_adj, sample_count, total_len)`.
fn validate_header(slice: &[u8]) -> Result<(u32, u32, u32, usize)> {
    if slice.len() < CAMELOT_M4A_DPCM_HEADER_LEN + CAMELOT_M4A_DPCM_EXTRA_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: CAMELOT_M4A_DPCM_HEADER_LEN + CAMELOT_M4A_DPCM_EXTRA_LEN,
            available: slice.len(),
        });
    }
    let flags = u32_at(slice, 0)?;
    let freq_adj = u32_at(slice, 4)?;
    let loop_start = u32_at(slice, 8)?;
    let size_u = u32_at(slice, 12)?;

    if flags != 0 && flags != 0x4000_0000 {
        return Err(Error::InvalidField {
            what: "Camelot M4A DPCM flags",
            value: u64::from(flags),
        });
    }
    if (freq_adj & 0x3FF) != 0 || !(0x0020_0000..=0x0200_0000).contains(&freq_adj) {
        return Err(Error::InvalidField {
            what: "Camelot M4A DPCM freq_adj",
            value: u64::from(freq_adj),
        });
    }
    if loop_start != 0 {
        return Err(Error::InvalidField {
            what: "Camelot M4A DPCM loop_start",
            value: u64::from(loop_start),
        });
    }
    let size_i = size_u as i32;
    if size_i >= 0 {
        return Err(Error::InvalidField {
            what: "Camelot M4A DPCM negative size",
            value: u64::from(size_u),
        });
    }
    let samples = size_i.unsigned_abs() as usize;
    if !(MIN_SAMPLES..=MAX_SAMPLES).contains(&samples) || !samples.is_multiple_of(8) {
        return Err(Error::InvalidField {
            what: "Camelot M4A DPCM sample_count",
            value: samples as u64,
        });
    }
    let total_len = CAMELOT_M4A_DPCM_HEADER_LEN + CAMELOT_M4A_DPCM_EXTRA_LEN + samples / 2;
    if total_len > slice.len() {
        return Err(Error::Truncated {
            offset: 0,
            needed: total_len,
            available: slice.len(),
        });
    }
    Ok((flags, freq_adj, samples as u32, total_len))
}

/// Parse and strictly validate one Camelot negative-size M4A DPCM sample at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<CamelotM4aDpcmSample> {
    let (flags, freq_adj, sample_count, total_len) = validate_header(slice)?;
    Ok(CamelotM4aDpcmSample {
        flags,
        freq_adj,
        loop_start: 0,
        sample_count,
        raw: slice[..total_len].to_vec(),
        consumed_end: total_len,
    })
}

/// Scan a GBA ROM for contiguous back-to-back chains (`>= 4` samples) of Camelot
/// negative-size M4A 4-bit DPCM samples (`audio.camelot-m4a-dpcm`).
pub fn scan_camelot_m4a_dpcm(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    if rom.len() < MIN_SCAN_OFFSET + 64 {
        return Vec::new();
    }

    let mut out = Vec::new();
    let mut pos = MIN_SCAN_OFFSET;
    let limit = rom.len().saturating_sub(CAMELOT_M4A_DPCM_HEADER_LEN + CAMELOT_M4A_DPCM_EXTRA_LEN);

    while pos <= limit {
        // Fast prefilter before full validation: flags low byte 0, loop_start == 0, size_u high byte 0xFF.
        if rom[pos] != 0
            || rom[pos + 1] != 0
            || rom[pos + 2] != 0
            || rom[pos + 15] != 0xFF
            || rom[pos + 8..pos + 12] != [0, 0, 0, 0]
        {
            pos += 4;
            continue;
        }

        if let Ok((_, _, _, first_len)) = validate_header(&rom[pos..]) {
            let mut chain: Vec<(usize, usize)> = vec![(pos, first_len)];
            let mut cur = pos + first_len;
            while cur <= limit {
                if let Ok((_, _, _, next_len)) = validate_header(&rom[cur..]) {
                    chain.push((cur, next_len));
                    cur += next_len;
                } else {
                    break;
                }
            }
            if chain.len() >= MIN_CHAIN_LEN {
                for (off, size) in chain {
                    out.push(DetectedFormatExtent {
                        format_id: FORMAT_ID_CAMELOT_M4A_DPCM,
                        subkind: "camelot_m4a_dpcm",
                        offset: off,
                        size,
                    });
                }
                pos = cur;
                continue;
            }
        }
        pos += 4;
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_sample(samples: u32) -> Vec<u8> {
        let neg = (-(samples as i32)) as u32;
        let total = 20 + (samples as usize) / 2;
        let mut buf = vec![0x74u8; total];
        buf[0..4].copy_from_slice(&0u32.to_le_bytes());
        buf[4..8].copy_from_slice(&0x00F6_6000u32.to_le_bytes());
        buf[8..12].copy_from_slice(&0u32.to_le_bytes());
        buf[12..16].copy_from_slice(&neg.to_le_bytes());
        buf
    }

    #[test]
    fn parse_and_scan_chain() {
        let mut rom = vec![0u8; MIN_SCAN_OFFSET + 0x4000];
        let mut off = MIN_SCAN_OFFSET + 0x100;
        for &n in &[128u32, 256, 512, 1024] {
            let s = make_sample(n);
            rom[off..off + s.len()].copy_from_slice(&s);
            let parsed = parse(&s).unwrap();
            assert_eq!(parsed.sample_count, n);
            assert_eq!(parsed.consumed_end(), s.len());
            off += s.len();
        }
        let found = scan_camelot_m4a_dpcm(&rom);
        assert_eq!(found.len(), 4);
        assert_eq!(found[0].format_id, FORMAT_ID_CAMELOT_M4A_DPCM);
    }
}
