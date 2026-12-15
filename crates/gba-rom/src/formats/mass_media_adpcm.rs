//! Code-anchored Mass Media 4-bit IMA ADPCM audio parser, decoder, and ROM scanner
//! (`audio.mass-media-adpcm`).
//!
//! Used across Mass Media GBA titles (Rock 'N Roll Racing, Pac-Man Collection,
//! Blackthorne, The Lost Vikings). Each stream begins with a 12-byte header:
//! - `[0]`: `0x02` (ADPCM format tag)
//! - `[1]`: `0x04` (4 bits per sample)
//! - `[2..4]`: `sample_rate: u16 LE` (`4000..=32000`, typically `8600` Hz)
//! - `[4..8]`: `payload_len: u32 LE` (compressed ADPCM byte length)
//! - `[8..12]`: `loop_offset: u32 LE` (`<= payload_len`, typically `0`)
//!
//! Followed by `payload_len` bytes of high-nibble-first 4-bit IMA ADPCM samples.

use formatkit_core::{u16_at, u32_at, Error, Result};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_MASS_MEDIA_ADPCM};

/// Header size in bytes for a Mass Media ADPCM stream.
pub const MASS_MEDIA_ADPCM_HEADER_LEN: usize = 12;

/// Minimum plausible compressed ADPCM payload length in bytes.
const MIN_PAYLOAD_LEN: usize = 128;

/// Maximum plausible compressed ADPCM payload length in bytes (2 MiB).
const MAX_PAYLOAD_LEN: usize = 2 * 1024 * 1024;

/// Plausible GBA sample rate bounds (Hz).
const MIN_SAMPLE_RATE: u16 = 4_000;
const MAX_SAMPLE_RATE: u16 = 32_000;

/// Standard 89-entry IMA ADPCM step-size table.
pub const IMA_STEP_TABLE: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66,
    73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449,
    494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272,
    2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630, 9493,
    10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794, 32767,
];

/// Standard 16-entry IMA ADPCM index adjustment table.
const IMA_INDEX_TABLE: [i32; 16] = [-1, -1, -1, -1, 2, 4, 6, 8, -1, -1, -1, -1, 2, 4, 6, 8];

/// First 16 entries of the `u16 LE` IMA ADPCM step table used as a code/rodata anchor.
const IMA_STEP_TABLE_SIG: [u8; 32] = [
    7, 0, 8, 0, 9, 0, 10, 0, 11, 0, 12, 0, 13, 0, 14, 0, 16, 0, 17, 0, 19, 0, 21, 0, 23, 0, 25, 0,
    28, 0, 31, 0,
];

/// Maximum code/rodata offset to search for the IMA ADPCM step table anchor.
const CODE_ANCHOR_LIMIT: usize = 0x18_0000;

/// Parsed Mass Media 4-bit IMA ADPCM audio stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MassMediaAdpcm {
    /// Sample rate in Hz (typically `8600`).
    pub sample_rate: u16,
    /// Byte length of the ADPCM payload.
    pub payload_len: usize,
    /// Loop byte offset within the ADPCM payload (`<= payload_len`).
    pub loop_offset: usize,
    /// Raw 4-bit IMA ADPCM payload bytes (high nibble first).
    pub payload: Vec<u8>,
}

impl MassMediaAdpcm {
    /// Total encoded stream byte length (12-byte header + payload).
    #[must_use]
    pub const fn encoded_len(&self) -> usize {
        MASS_MEDIA_ADPCM_HEADER_LEN + self.payload_len
    }

    /// Serialize back to exact original bytes (12-byte header + payload).
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let payload_len_u32 = u32::try_from(self.payload_len).map_err(|_| Error::InvalidField {
            what: "Mass Media ADPCM payload_len overflow",
            value: self.payload_len as u64,
        })?;
        let loop_u32 = u32::try_from(self.loop_offset).map_err(|_| Error::InvalidField {
            what: "Mass Media ADPCM loop_offset overflow",
            value: self.loop_offset as u64,
        })?;
        let mut out = Vec::with_capacity(self.encoded_len());
        out.push(0x02);
        out.push(0x04);
        out.extend_from_slice(&self.sample_rate.to_le_bytes());
        out.extend_from_slice(&payload_len_u32.to_le_bytes());
        out.extend_from_slice(&loop_u32.to_le_bytes());
        out.extend_from_slice(&self.payload);
        Ok(out)
    }

    /// Decode the 4-bit IMA ADPCM payload (high nibble first) into signed 16-bit mono PCM.
    #[must_use]
    pub fn decode_i16(&self) -> Vec<i16> {
        decode_ima_adpcm_hi_first(&self.payload)
    }
}

#[inline]
fn decode_nibble(nibble: u8, predictor: &mut i32, step_index: &mut i32) -> i16 {
    let step = IMA_STEP_TABLE[*step_index as usize];
    let mut diff = step >> 3;
    if (nibble & 4) != 0 {
        diff += step;
    }
    if (nibble & 2) != 0 {
        diff += step >> 1;
    }
    if (nibble & 1) != 0 {
        diff += step >> 2;
    }
    if (nibble & 8) != 0 {
        *predictor -= diff;
    } else {
        *predictor += diff;
    }
    *predictor = (*predictor).clamp(i32::from(i16::MIN), i32::from(i16::MAX));
    *step_index = (*step_index + IMA_INDEX_TABLE[usize::from(nibble & 0x0F)]).clamp(0, 88);
    *predictor as i16
}

/// Decode high-nibble-first 4-bit IMA ADPCM bytes into signed 16-bit PCM samples.
#[must_use]
pub fn decode_ima_adpcm_hi_first(payload: &[u8]) -> Vec<i16> {
    let mut out = Vec::with_capacity(payload.len().saturating_mul(2));
    let mut predictor = 0i32;
    let mut step_index = 0i32;
    for &byte in payload {
        out.push(decode_nibble(byte >> 4, &mut predictor, &mut step_index));
        out.push(decode_nibble(byte & 0x0F, &mut predictor, &mut step_index));
    }
    out
}

/// Parse a Mass Media 4-bit IMA ADPCM stream starting at `data[0]`.
pub fn parse_mass_media_adpcm(data: &[u8]) -> Result<MassMediaAdpcm> {
    if data.len() < MASS_MEDIA_ADPCM_HEADER_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: MASS_MEDIA_ADPCM_HEADER_LEN,
            available: data.len(),
        });
    }
    if data[0] != 0x02 || data[1] != 0x04 {
        return Err(Error::InvalidField {
            what: "Mass Media ADPCM magic (expected 0x02 0x04)",
            value: u64::from(u16::from_le_bytes([data[0], data[1]])),
        });
    }
    let sample_rate = u16_at(data, 2)?;
    if !(MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE).contains(&sample_rate) {
        return Err(Error::InvalidField {
            what: "Mass Media ADPCM sample_rate",
            value: u64::from(sample_rate),
        });
    }
    let payload_len = u32_at(data, 4)? as usize;
    let loop_offset = u32_at(data, 8)? as usize;
    if !(MIN_PAYLOAD_LEN..=MAX_PAYLOAD_LEN).contains(&payload_len) {
        return Err(Error::InvalidField {
            what: "Mass Media ADPCM payload_len",
            value: payload_len as u64,
        });
    }
    if loop_offset > payload_len {
        return Err(Error::InvalidField {
            what: "Mass Media ADPCM loop_offset",
            value: loop_offset as u64,
        });
    }
    let end = MASS_MEDIA_ADPCM_HEADER_LEN
        .checked_add(payload_len)
        .filter(|&e| e <= data.len())
        .ok_or(Error::Truncated {
            offset: MASS_MEDIA_ADPCM_HEADER_LEN,
            needed: payload_len,
            available: data.len().saturating_sub(MASS_MEDIA_ADPCM_HEADER_LEN),
        })?;

    Ok(MassMediaAdpcm {
        sample_rate,
        payload_len,
        loop_offset,
        payload: data[MASS_MEDIA_ADPCM_HEADER_LEN..end].to_vec(),
    })
}

/// Check whether `rom` contains the `u16 LE` IMA ADPCM step table code/rodata anchor.
#[must_use]
pub fn has_mass_media_ima_anchor(rom: &[u8]) -> bool {
    let limit = rom.len().min(CODE_ANCHOR_LIMIT);
    if limit < IMA_STEP_TABLE_SIG.len() {
        return false;
    }
    rom[..limit]
        .windows(IMA_STEP_TABLE_SIG.len())
        .any(|w| w == IMA_STEP_TABLE_SIG)
}

/// Verify that a decoded IMA ADPCM prefix is non-degenerate audio (not constant/empty padding).
fn verify_decoded_adpcm_payload(payload: &[u8]) -> bool {
    let probe_len = payload.len().min(512);
    let samples = decode_ima_adpcm_hi_first(&payload[..probe_len]);
    if samples.len() < 64 {
        return false;
    }
    let mut non_zero = 0usize;
    let mut min_v = i16::MAX;
    let mut max_v = i16::MIN;
    for &s in &samples {
        if s != 0 {
            non_zero += 1;
        }
        if s < min_v {
            min_v = s;
        }
        if s > max_v {
            max_v = s;
        }
    }
    non_zero >= samples.len() / 8 && i32::from(max_v) - i32::from(min_v) >= 32
}

/// Scan a GBA ROM for code-anchored Mass Media 4-bit IMA ADPCM audio streams.
#[must_use]
pub fn scan_mass_media_adpcm(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    if rom.len() < 0x1000 || !has_mass_media_ima_anchor(rom) {
        return Vec::new();
    }

    let n = rom.len();
    let mut found = Vec::new();
    let mut off = 0x1000usize;

    while off + MASS_MEDIA_ADPCM_HEADER_LEN + MIN_PAYLOAD_LEN <= n {
        if rom[off] == 0x02 && rom[off + 1] == 0x04 {
            if let Ok(stream) = parse_mass_media_adpcm(&rom[off..]) {
                if verify_decoded_adpcm_payload(&stream.payload) {
                    let size = stream.encoded_len();
                    found.push(DetectedFormatExtent {
                        format_id: FORMAT_ID_MASS_MEDIA_ADPCM,
                        subkind: "mass_media_ima_adpcm",
                        offset: off,
                        size,
                    });
                    off = align_up_4(off + size);
                    continue;
                }
            }
        }
        off += 4;
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_and_decodes_mass_media_adpcm() {
        let mut rom = vec![0u8; 0x4000];
        // Plant IMA step table anchor in code/rodata
        rom[0x800..0x800 + IMA_STEP_TABLE_SIG.len()].copy_from_slice(&IMA_STEP_TABLE_SIG);

        // Build synthetic ADPCM stream at 0x2000
        let payload: Vec<u8> = (0..256).map(|i| ((i * 7 + 3) & 0xFF) as u8).collect();
        let stream = MassMediaAdpcm {
            sample_rate: 8600,
            payload_len: payload.len(),
            loop_offset: 0,
            payload,
        };
        let encoded = stream.to_bytes().expect("serialize");
        rom[0x2000..0x2000 + encoded.len()].copy_from_slice(&encoded);

        let extents = scan_mass_media_adpcm(&rom);
        assert_eq!(extents.len(), 1);
        assert_eq!(extents[0].offset, 0x2000);
        assert_eq!(extents[0].size, encoded.len());

        let parsed = parse_mass_media_adpcm(&rom[0x2000..]).expect("parse");
        assert_eq!(parsed, stream);
        let pcm = parsed.decode_i16();
        assert_eq!(pcm.len(), 512);
    }

    #[test]
    fn rejects_without_ima_anchor() {
        let mut rom = vec![0u8; 0x4000];
        rom[0x2000..0x200C].copy_from_slice(&[
            0x02, 0x04, 0x98, 0x21, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ]);
        assert!(scan_mass_media_adpcm(&rom).is_empty());
    }
}
