//! Exient XGS 4-bit quadratic DPCM audio codec (`exient-dpcm4`).
//!
//! Verified from retail Exient / EA Sports GBA decompilations:
//! - *FIFA Soccer 07* (`B7FE`, `FUN_08079cfe`)
//! - *FIFA Soccer 06* (`BF6E`, decoder at `0x0806D83C`)
//! - *2006 FIFA World Cup - Germany 2006* (`B6WE`, decoder at `0x08080858`)
//!
//! ## Codec Specification
//! Each packed byte holds two signed 4-bit nibbles (`-8..=+7`), **low nibble first**:
//! - For signed 4-bit nibble `n`:
//!   - `delta = if n > 0 { n * n } else { -(n * n) }` (range `-64..=+49`)
//!   - `sample = (sample + delta).clamp(-127, 127)`
//! - Output is signed 8-bit PCM (`i8`, cast to `u8`).

#![forbid(unsafe_code)]

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

/// Default maximum decompressed PCM8 output size (8 MiB) for Exient 4-bit DPCM streams.
pub const EXIENT_DPCM4_MAX_OUTPUT: usize = 8 * 1024 * 1024;

/// Sign-extend a 4-bit nibble (`0..=15`) to `i32` in `-8..=+7` and compute its quadratic delta.
#[inline]
pub const fn nibble_quadratic_delta(nibble: u8) -> i32 {
    let signed = ((nibble & 0x0F) as i8) << 4 >> 4;
    let n = signed as i32;
    if n > 0 {
        n * n
    } else {
        -(n * n)
    }
}

/// Decode an Exient XGS 4-bit quadratic DPCM stream starting from `initial_sample` (`0` default)
/// into signed 8-bit PCM bytes (`2` PCM8 samples per input byte, low nibble first).
pub fn decode_exient_dpcm4_from(
    input: &[u8],
    initial_sample: i8,
    max_output: usize,
) -> Result<DecodeOutcome> {
    let out_len = input.len().checked_mul(2).ok_or(Error::ResourceLimit {
        resource: "exient_dpcm4_output",
        requested: u64::MAX,
        limit: max_output as u64,
    })?;
    if out_len > max_output {
        return Err(Error::ResourceLimit {
            resource: "exient_dpcm4_output",
            requested: out_len as u64,
            limit: max_output as u64,
        });
    }

    let mut out = Vec::with_capacity(out_len);
    let mut sample = initial_sample as i32;
    for &byte in input {
        sample = (sample + nibble_quadratic_delta(byte & 0x0F)).clamp(-127, 127);
        out.push(sample as i8 as u8);
        sample = (sample + nibble_quadratic_delta(byte >> 4)).clamp(-127, 127);
        out.push(sample as i8 as u8);
    }

    Ok(DecodeOutcome {
        bytes: out,
        consumed: input.len(),
    })
}

/// Decode an Exient XGS 4-bit quadratic DPCM stream starting from `initial_sample = 0`.
pub fn decode_exient_dpcm4(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    decode_exient_dpcm4_from(input, 0, max_output)
}

#[inline]
fn best_nibble(current: i32, target: i32) -> (u8, i32) {
    let mut best_nib = 0u8;
    let mut best_next = current;
    let mut best_err = i32::MAX;
    for nib in 0u8..16u8 {
        let next = (current + nibble_quadratic_delta(nib)).clamp(-127, 127);
        let err = (target - next).abs();
        if err < best_err {
            best_err = err;
            best_nib = nib;
            best_next = next;
            if err == 0 {
                break;
            }
        }
    }
    (best_nib, best_next)
}

/// Encode signed 8-bit PCM bytes into Exient XGS 4-bit quadratic DPCM (greedy nearest-delta,
/// low nibble first). If `pcm8.len()` is odd, a trailing `0` sample is padded.
pub fn encode_exient_dpcm4(pcm8: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(pcm8.len().div_ceil(2));
    let mut sample = 0i32;
    let mut i = 0usize;
    while i < pcm8.len() {
        let t0 = (pcm8[i] as i8) as i32;
        let (n0, s1) = best_nibble(sample, t0);
        sample = s1;
        let n1 = if i + 1 < pcm8.len() {
            let t1 = (pcm8[i + 1] as i8) as i32;
            let (nib, s2) = best_nibble(sample, t1);
            sample = s2;
            nib
        } else {
            0
        };
        out.push((n0 & 0x0F) | ((n1 & 0x0F) << 4));
        i += 2;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quadratic_delta_matches_ghidra() {
        // Positive nibbles 1..=7 -> +1, +4, +9, +16, +25, +36, +49
        assert_eq!(nibble_quadratic_delta(0), 0);
        assert_eq!(nibble_quadratic_delta(1), 1);
        assert_eq!(nibble_quadratic_delta(7), 49);
        // Negative nibbles -8..=-1 (0x8..=0xF) -> -64, -49, ..., -1
        assert_eq!(nibble_quadratic_delta(0x8), -64);
        assert_eq!(nibble_quadratic_delta(0xF), -1);
    }

    #[test]
    fn decode_retail_silence_leadin() {
        // Verified first 8 bytes of B7FE / BF6E / B6WE DPCM4 bank
        let leadin = [0x0Fu8, 0x10, 0xF0, 0x10, 0xF0, 0x00, 0x00, 0xF0];
        let dec = decode_exient_dpcm4(&leadin, EXIENT_DPCM4_MAX_OUTPUT).unwrap();
        assert_eq!(dec.consumed, 8);
        assert_eq!(dec.bytes.len(), 16);
        // Every sample stays within [-2, 1] (quiet lead-in)
        for &b in &dec.bytes {
            let s = b as i8;
            assert!((-2..=1).contains(&s), "unexpected sample {s}");
        }
    }

    #[test]
    fn encode_decode_smooth_sine_wave() {
        let pcm: Vec<u8> = (0..128)
            .map(|i| {
                let v = ((i as f64 * 0.25).sin() * 80.0).round() as i8;
                v as u8
            })
            .collect();
        let enc = encode_exient_dpcm4(&pcm);
        assert_eq!(enc.len(), 64);
        let dec = decode_exient_dpcm4(&enc, EXIENT_DPCM4_MAX_OUTPUT).unwrap();
        assert_eq!(dec.bytes.len(), 128);
        // Mean absolute error of 4-bit quadratic DPCM on smooth sine is small (< 4)
        let mae: f64 = pcm
            .iter()
            .zip(dec.bytes.iter())
            .map(|(&a, &b)| ((a as i8) as i32 - (b as i8) as i32).abs() as f64)
            .sum::<f64>()
            / 128.0;
        assert!(mae < 4.0, "MAE too high: {mae}");
    }
}
