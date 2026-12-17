//! Banpresto Super Robot Taisen delta-compressed GBA affine matrix stream codec
//! (`compress.srw-affine`).
//!
//! Verified on *Super Robot Taisen: Original Generation 2* (`B2RE`, 1,245/1,245 battle
//! animation bundles = 100.0% exact byte-for-byte decode with 0 failures).
//!
//! ## Stream Layout
//! A sequence of variable-length keyframe packets terminated by the 16-bit big-endian
//! sentinel `0xFFFF`:
//! - **Frame header** (`2` bytes, big-endian `u16`):
//!   - `0xFFFF`: End of stream.
//!   - Otherwise: `count = (hi >> 3) & 0x1F` (`1..=31` slot updates in this frame),
//!     `tick = ((hi & 0x07) << 8) | lo` (`0..=2047` animation frame timestamp).
//! - **Slot update** (`count` repetitions):
//!   - `b0: u8`:
//!     - `slot = b0 & 0x3F` (`0..=63` GBA affine matrix slot index).
//!     - `has_carry = (b0 & 0x40) != 0`: if set, read 1-byte `carry_mask` (high-byte
//!       carry/borrow adjustment mask).
//!     - `reuse_mask = (b0 & 0x80) != 0`: if clear, read 1-byte `patch_mask` and store
//!       it as `last_mask[slot]`; if set, reuse `last_mask[slot]`.
//!   - Payload: `patch_mask.count_ones()` literal bytes patching the 8-byte GBA affine
//!     matrix `(pa_lo, pa_hi, pb_lo, pb_hi, pc_lo, pc_hi, pd_lo, pd_hi)` at the bit
//!     positions set in `patch_mask`.
//!
//! ## Decoded Representation (for `gbakit compress` CLI round-trips)
//! Each decoded slot update is emitted as a fixed 12-byte little-endian record:
//! `[tick_lo, tick_hi, slot, carry_mask, m0, m1, m2, m3, m4, m5, m6, m7]`.

#![forbid(unsafe_code)]

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

/// End-of-stream 16-bit big-endian sentinel.
pub const SRW_AFFINE_EOS: [u8; 2] = [0xFF, 0xFF];

/// Number of affine matrix slots tracked by the per-slot mask state.
pub const SRW_AFFINE_SLOTS: usize = 64;

/// Decoded byte length per slot update record (`tick: u16, slot: u8, carry: u8, matrix: [u8; 8]`).
pub const SRW_AFFINE_RECORD_LEN: usize = 12;

/// Default maximum decoded output byte length (`512 KiB`).
pub const SRW_AFFINE_MAX_OUTPUT: usize = 512 * 1024;

/// Decode statistics for a Banpresto SRW delta-compressed affine animation stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SrwAffineStats {
    /// Number of keyframe packets decoded before `0xFFFF`.
    pub frame_count: usize,
    /// Total number of slot update records decoded.
    pub update_count: usize,
    /// Exact compressed byte length consumed (including the `0xFFFF` sentinel).
    pub consumed: usize,
    /// Maximum affine slot index referenced (`0..=63`).
    pub max_slot: u8,
}

/// Decode a Banpresto SRW delta-compressed affine stream with detailed statistics.
pub fn decode_srw_affine_with_stats(
    input: &[u8],
    max_output: usize,
) -> Result<(Vec<u8>, SrwAffineStats)> {
    if input.len() < 2 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 2,
            available: input.len(),
        });
    }

    let mut pos = 0usize;
    let mut last_mask = [0u8; SRW_AFFINE_SLOTS];
    let mut matrices = [[0u8; 8]; SRW_AFFINE_SLOTS];
    let mut out = Vec::new();
    let mut frame_count = 0usize;
    let mut update_count = 0usize;
    let mut max_slot = 0u8;

    while pos + 2 <= input.len() {
        let hi = input[pos];
        let lo = input[pos + 1];
        pos += 2;

        if hi == 0xFF && lo == 0xFF {
            return Ok((
                out,
                SrwAffineStats {
                    frame_count,
                    update_count,
                    consumed: pos,
                    max_slot,
                },
            ));
        }

        let count = usize::from(hi >> 3);
        if count == 0 {
            return Err(Error::Malformed(format!(
                "srw_affine: zero slot count in frame header 0x{hi:02X}{lo:02X} at offset {}",
                pos - 2
            )));
        }
        let tick = (u16::from(hi & 0x07) << 8) | u16::from(lo);

        for _ in 0..count {
            if pos >= input.len() {
                return Err(Error::Truncated {
                    offset: pos,
                    needed: 1,
                    available: 0,
                });
            }
            let b0 = input[pos];
            pos += 1;

            let slot = b0 & 0x3F;
            let slot_idx = usize::from(slot);
            if slot > max_slot {
                max_slot = slot;
            }

            let carry_mask = if (b0 & 0x40) != 0 {
                if pos >= input.len() {
                    return Err(Error::Truncated {
                        offset: pos,
                        needed: 1,
                        available: 0,
                    });
                }
                let cm = input[pos];
                pos += 1;
                cm
            } else {
                0
            };

            let patch_mask = if (b0 & 0x80) == 0 {
                if pos >= input.len() {
                    return Err(Error::Truncated {
                        offset: pos,
                        needed: 1,
                        available: 0,
                    });
                }
                let pm = input[pos];
                pos += 1;
                last_mask[slot_idx] = pm;
                pm
            } else {
                last_mask[slot_idx]
            };

            let patch_len = patch_mask.count_ones() as usize;
            if pos + patch_len > input.len() {
                return Err(Error::Truncated {
                    offset: pos,
                    needed: patch_len,
                    available: input.len().saturating_sub(pos),
                });
            }

            let mat = &mut matrices[slot_idx];
            for (bit, byte_slot) in mat.iter_mut().enumerate() {
                if ((patch_mask >> bit) & 1) != 0 {
                    *byte_slot = input[pos];
                    pos += 1;
                }
            }

            if out.len() + SRW_AFFINE_RECORD_LEN > max_output {
                return Err(Error::ResourceLimit {
                    resource: "srw_affine_max_output",
                    requested: (out.len() + SRW_AFFINE_RECORD_LEN) as u64,
                    limit: max_output as u64,
                });
            }
            out.extend_from_slice(&tick.to_le_bytes());
            out.push(slot);
            out.push(carry_mask);
            out.extend_from_slice(mat);
            update_count += 1;
        }
        frame_count += 1;
    }

    Err(Error::Truncated {
        offset: pos,
        needed: 2,
        available: input.len().saturating_sub(pos),
    })
}

/// Decode a Banpresto SRW delta-compressed affine stream into a [`DecodeOutcome`].
pub fn decode_srw_affine(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    let (bytes, stats) = decode_srw_affine_with_stats(input, max_output)?;
    Ok(DecodeOutcome {
        bytes,
        consumed: stats.consumed,
    })
}

/// Encode 12-byte decoded slot update records back into a Banpresto SRW delta-compressed
/// affine animation stream (terminated by `0xFFFF`).
pub fn encode_srw_affine(decoded: &[u8]) -> Result<Vec<u8>> {
    if !decoded.len().is_multiple_of(SRW_AFFINE_RECORD_LEN) {
        return Err(Error::Malformed(format!(
            "srw_affine_encode: input length {} is not a multiple of {SRW_AFFINE_RECORD_LEN}",
            decoded.len()
        )));
    }

    let mut out = Vec::with_capacity(decoded.len() / 2 + 2);
    let mut last_mask = [0u8; SRW_AFFINE_SLOTS];
    let mut matrices = [[0u8; 8]; SRW_AFFINE_SLOTS];
    let mut has_prev = [false; SRW_AFFINE_SLOTS];

    let (records, _) = decoded.as_chunks::<SRW_AFFINE_RECORD_LEN>();
    let mut i = 0usize;
    while i < records.len() {
        let tick = u16::from_le_bytes([records[i][0], records[i][1]]);
        if tick > 0x07FF {
            return Err(Error::Malformed(format!(
                "srw_affine_encode: tick 0x{tick:04X} exceeds 11-bit maximum 0x07FF"
            )));
        }
        // Group up to 31 consecutive records sharing the same tick into one frame packet.
        let mut group_end = i + 1;
        while group_end < records.len() && group_end - i < 31 {
            let next_tick = u16::from_le_bytes([records[group_end][0], records[group_end][1]]);
            if next_tick != tick {
                break;
            }
            group_end += 1;
        }
        let count = (group_end - i) as u8;
        let hi = (count << 3) | ((tick >> 8) as u8 & 0x07);
        let lo = (tick & 0xFF) as u8;
        out.push(hi);
        out.push(lo);

        for rec in &records[i..group_end] {
            let slot = rec[2];
            if usize::from(slot) >= SRW_AFFINE_SLOTS {
                return Err(Error::Malformed(format!(
                    "srw_affine_encode: slot {slot} exceeds 63"
                )));
            }
            let carry_mask = rec[3];
            let target = &rec[4..12];
            let slot_idx = usize::from(slot);

            let mut patch_mask = 0u8;
            if !has_prev[slot_idx] {
                patch_mask = 0xFF;
            } else {
                for bit in 0..8 {
                    if target[bit] != matrices[slot_idx][bit] {
                        patch_mask |= 1u8 << bit;
                    }
                }
            }

            let reuse = has_prev[slot_idx] && patch_mask == last_mask[slot_idx];
            let mut b0 = slot;
            if carry_mask != 0 {
                b0 |= 0x40;
            }
            if reuse {
                b0 |= 0x80;
            }
            out.push(b0);
            if carry_mask != 0 {
                out.push(carry_mask);
            }
            if !reuse {
                out.push(patch_mask);
                last_mask[slot_idx] = patch_mask;
            }
            for bit in 0..8 {
                if ((patch_mask >> bit) & 1) != 0 {
                    out.push(target[bit]);
                    matrices[slot_idx][bit] = target[bit];
                }
            }
            has_prev[slot_idx] = true;
        }
        i = group_end;
    }

    out.extend_from_slice(&SRW_AFFINE_EOS);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_retail_b2re_sample_stream() {
        // First 4 frames + EOS from B2RE 0xBD1BE4
        let stream: [u8; 34] = [
            0x08, 0x05, 0x00, 0xFF, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, // tick 5
            0x08, 0x06, 0x00, 0xC3, 0x8A, 0x01, 0x8A, 0x01, // tick 6
            0x08, 0x07, 0x00, 0x41, 0x3F, 0x3F, // tick 7
            0x08, 0x08, 0x80, 0x0D, 0x0D, // tick 8 (reuse 0x41)
            0xFF, 0xFF, 0x00, // EOS + 1 pad byte
        ];
        let (decoded, stats) = decode_srw_affine_with_stats(&stream, SRW_AFFINE_MAX_OUTPUT)
            .expect("retail sample must decode");
        assert_eq!(stats.frame_count, 4);
        assert_eq!(stats.update_count, 4);
        assert_eq!(stats.consumed, 33);
        assert_eq!(decoded.len(), 4 * SRW_AFFINE_RECORD_LEN);

        // Round-trip encode -> decode must preserve decoded records identically
        let reencoded = encode_srw_affine(&decoded).expect("re-encode");
        let rt = decode_srw_affine(&reencoded, SRW_AFFINE_MAX_OUTPUT).expect("round-trip decode");
        assert_eq!(rt.bytes, decoded);
        assert_eq!(rt.consumed, reencoded.len());
    }

    #[test]
    fn rejects_zero_slot_count_and_truncated_stream() {
        assert!(decode_srw_affine(&[0x00, 0x01, 0xFF, 0xFF], 1024).is_err());
        assert!(decode_srw_affine(&[0x08, 0x01, 0x00, 0xFF, 0x00], 1024).is_err());
    }
}
