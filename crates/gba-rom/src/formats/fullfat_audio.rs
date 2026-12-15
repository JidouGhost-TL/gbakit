//! Full Fat Sound Engine contiguous sample bank parser, OKI ADPCM / S8 PCM decoder,
//! symmetric writer, and pointer-anchored ROM scanner (`audio.fullfat-sample-bank`).
//!
//! Binary layout (little-endian, 4-byte aligned per sample):
//! - `+0x00`: `u32` `codec`: `0` = XOR-`0xEC` 4-bit OKI/Dialogic ADPCM (high nibble first),
//!   `1` = signed 8-bit PCM
//! - `+0x04`: `u32` `payload_size` (`16 <= payload_size <= 0x200000`)
//! - `+0x08`: `u32` `loop_offset` (`0` = one-shot, otherwise `< payload_size`)
//! - `+0x0C`: `u32` `reserved` (always `0`)
//! - `+0x10`: `[u8; payload_size]` encoded sample bytes, followed by `0..3` alignment pad bytes
//!   to the next 4-byte boundary (`next = (cur + 16 + payload_size + 3) & !3`).

use std::collections::BTreeMap;

use formatkit_core::{u32_at, Error, Result};
use formatkit_layout::{
    pack_chunk_stream, parse_chunk_stream_with_extent, ChunkInput, ChunkSizeMode, ChunkStreamSpec,
    IntFieldSpec, PackPolicy,
};

use super::{DetectedFormatExtent, FORMAT_ID_FULLFAT_SAMPLE_BANK};

const FULLFAT_CHUNK_SPEC: ChunkStreamSpec = ChunkStreamSpec::new(
    0,
    SAMPLE_HEADER_SIZE,
    IntFieldSpec::u32_le(4),
    ChunkSizeMode::PayloadOnly,
    65_536,
)
.with_alignment(4)
.with_require_eof_closure(true);

/// GBA Wait State 0 ROM bus base address.
const ROM_BASE: u32 = 0x0800_0000;
/// Minimum ROM offset for a valid sample header.
const MIN_SAMPLE_ROM_OFFSET: usize = 0x4000;
/// Sample header byte length.
pub const SAMPLE_HEADER_SIZE: usize = 16;
/// Minimum sample payload size in bytes.
pub const MIN_PAYLOAD_SIZE: u32 = 16;
/// Maximum sample payload size in bytes (2 MiB).
pub const MAX_PAYLOAD_SIZE: u32 = 0x20_0000;
/// Minimum payload size for un-tabled contiguous tail samples.
pub const MIN_TAIL_PAYLOAD_SIZE: u32 = 64;
/// Minimum number of pointer-verified contiguous samples to anchor a bank.
pub const MIN_ANCHOR_CHAIN: usize = 3;
/// XOR mask applied to each Full Fat OKI ADPCM byte before nibble extraction.
pub const ADPCM_XOR_MASK: u8 = 0xEC;

/// 49-entry OKI MSM6295 ADPCM step-size table.
pub const OKI_STEPS: [i32; 49] = [
    16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66, 73, 80, 88, 97, 107, 118, 130,
    143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449, 494, 544, 598, 658, 724, 796,
    876, 963, 1060, 1166, 1282, 1408, 1552,
];

/// OKI ADPCM step-index adjustment table indexed by magnitude nibble (`0..8`).
pub const OKI_INDEX_ADJ: [i32; 8] = [-1, -1, -1, -1, 2, 4, 6, 8];

/// Build the full 784-entry delta table (`49 * 16`) and 392-entry next-step table (`49 * 8`)
/// matching the Full Fat ARM7TDMI mixer tables bit-for-bit.
#[must_use]
pub fn build_adpcm_tables() -> ([i16; 784], [u8; 392]) {
    let mut delta_tab = [0i16; 784];
    let mut step_tab = [0u8; 392];
    for (s, &step) in OKI_STEPS.iter().enumerate() {
        for nib in 0..16usize {
            let mut diff = step >> 3;
            if (nib & 1) != 0 {
                diff += step >> 2;
            }
            if (nib & 2) != 0 {
                diff += step >> 1;
            }
            if (nib & 4) != 0 {
                diff += step;
            }
            if (nib & 8) != 0 {
                diff = -diff;
            }
            delta_tab[(s << 4) | nib] = diff as i16;
        }
        for (mag, &adj) in OKI_INDEX_ADJ.iter().enumerate() {
            let ns = (s as i32 + adj).clamp(0, 48) as u8;
            step_tab[(s << 3) | mag] = ns;
        }
    }
    (delta_tab, step_tab)
}

/// Full Fat sample codec identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FullFatCodec {
    /// Codec `0`: XOR-`0xEC` 4-bit OKI/Dialogic ADPCM (high nibble first).
    OkiAdpcmXorEc = 0,
    /// Codec `1`: Signed 8-bit linear PCM.
    SignedPcm8 = 1,
}

impl FullFatCodec {
    /// Convert a raw `u32` codec tag into a [`FullFatCodec`].
    #[must_use]
    pub const fn from_u32(val: u32) -> Option<Self> {
        match val {
            0 => Some(Self::OkiAdpcmXorEc),
            1 => Some(Self::SignedPcm8),
            _ => None,
        }
    }
}

/// A single 16-byte-header audio sample inside a Full Fat sample bank.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FullFatSample {
    /// Relative byte offset of this sample from the start of the bank.
    pub rel_offset: usize,
    /// Audio codec (`0` = OKI ADPCM XOR `0xEC`, `1` = signed 8-bit PCM).
    pub codec: FullFatCodec,
    /// Exact byte length of `payload`.
    pub payload_size: u32,
    /// Byte offset into `payload` for loop start (`0` = one-shot).
    pub loop_offset: u32,
    /// Encoded sample bytes.
    pub payload: Vec<u8>,
    /// Trailing `0..3` alignment pad bytes before the next sample (empty for last sample).
    pub padding: Vec<u8>,
}

impl FullFatSample {
    /// Decode this sample to signed PCM values (`i16` in `[-256, 255]` for ADPCM,
    /// `[-128, 127]` for S8 PCM), matching the Full Fat ARM7TDMI mixer bit-for-bit.
    #[must_use]
    pub fn decode_pcm(&self) -> Vec<i16> {
        match self.codec {
            FullFatCodec::SignedPcm8 => self.payload.iter().map(|&b| (b as i8) as i16).collect(),
            FullFatCodec::OkiAdpcmXorEc => {
                let mut pred: i32 = 0;
                let mut step_idx: usize = 0;
                let mut out = Vec::with_capacity(self.payload.len() * 2);
                for &b in &self.payload {
                    let x = b ^ ADPCM_XOR_MASK;
                    for nib in [(x >> 4) & 0xF, x & 0xF] {
                        let step = OKI_STEPS[step_idx];
                        let mut diff = step >> 3;
                        if (nib & 1) != 0 {
                            diff += step >> 2;
                        }
                        if (nib & 2) != 0 {
                            diff += step >> 1;
                        }
                        if (nib & 4) != 0 {
                            diff += step;
                        }
                        if (nib & 8) != 0 {
                            diff = -diff;
                        }
                        pred = (pred + diff).clamp(-2048, 2047);
                        step_idx =
                            (step_idx as i32 + OKI_INDEX_ADJ[(nib & 7) as usize]).clamp(0, 48)
                                as usize;
                        out.push((pred >> 3) as i16);
                    }
                }
                out
            }
        }
    }
}

/// Parsed contiguous Full Fat Sound Engine sample bank.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FullFatSampleBank {
    /// Contiguous samples in this bank.
    pub samples: Vec<FullFatSample>,
    /// Exact consumed byte length of this bank.
    pub consumed_end: usize,
}

impl FullFatSampleBank {
    /// Exact consumed byte length of this bank.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Number of samples in this bank.
    #[must_use]
    pub fn sample_count(&self) -> usize {
        self.samples.len()
    }

    /// Serialize back to its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        if self.samples.is_empty() {
            return Err(Error::InvalidField {
                what: "fullfat sample bank empty",
                value: 0,
            });
        }
        let mut templates: Vec<[u8; SAMPLE_HEADER_SIZE]> = Vec::with_capacity(self.samples.len());
        for (idx, s) in self.samples.iter().enumerate() {
            if s.payload.len() != s.payload_size as usize {
                return Err(Error::InvalidField {
                    what: "fullfat sample payload_size mismatch",
                    value: idx as u64,
                });
            }
            let mut hdr = [0u8; SAMPLE_HEADER_SIZE];
            hdr[0..4].copy_from_slice(&(s.codec as u32).to_le_bytes());
            hdr[4..8].copy_from_slice(&s.payload_size.to_le_bytes());
            hdr[8..12].copy_from_slice(&s.loop_offset.to_le_bytes());
            templates.push(hdr);
        }
        let inputs: Vec<ChunkInput<'_>> = self
            .samples
            .iter()
            .zip(templates.iter())
            .map(|(s, hdr)| ChunkInput {
                tag: &[],
                payload: s.payload.as_slice(),
                header_template: Some(hdr.as_slice()),
                trailer: None,
            })
            .collect();
        let pad_final = !self.samples[self.samples.len() - 1].padding.is_empty();
        let policy = PackPolicy::TIGHT.with_pad_final_entry(pad_final);
        let mut out = pack_chunk_stream(&FULLFAT_CHUNK_SPEC, &policy, &[], &inputs).map_err(
            |_| Error::InvalidField {
                what: "fullfat pack_chunk_stream",
                value: self.samples.len() as u64,
            },
        )?;
        // Preserve any non-zero inter-sample alignment pad bytes verbatim.
        let mut pos = 0usize;
        for (idx, s) in self.samples.iter().enumerate() {
            let pad_start = pos + SAMPLE_HEADER_SIZE + s.payload.len();
            let is_last = idx + 1 == self.samples.len();
            if !s.padding.is_empty() && pad_start + s.padding.len() <= out.len() {
                out[pad_start..pad_start + s.padding.len()].copy_from_slice(&s.padding);
            }
            pos = if is_last && !pad_final {
                pad_start
            } else {
                (pad_start + 3) & !3
            };
        }
        Ok(out)
    }
}

/// Parse a contiguous Full Fat sample bank slice (`slice[0..slice.len()]`).
pub fn parse(slice: &[u8]) -> Result<FullFatSampleBank> {
    if slice.len() < SAMPLE_HEADER_SIZE + MIN_PAYLOAD_SIZE as usize {
        return Err(Error::Truncated {
            offset: 0,
            needed: SAMPLE_HEADER_SIZE + MIN_PAYLOAD_SIZE as usize,
            available: slice.len(),
        });
    }

    let stream = parse_chunk_stream_with_extent(slice, &FULLFAT_CHUNK_SPEC).map_err(|_| {
        Error::InvalidField {
            what: "fullfat sample chunk stream",
            value: slice.len() as u64,
        }
    })?;
    if stream.chunks.is_empty() || stream.consumed_end != slice.len() {
        return Err(Error::InvalidField {
            what: "fullfat sample bank length",
            value: stream.consumed_end as u64,
        });
    }

    let mut samples = Vec::with_capacity(stream.chunks.len());
    for ch in &stream.chunks {
        let pos = ch.header_offset;
        let raw_codec = u32_at(slice, pos)?;
        let payload_size = ch.payload_size as u32;
        let loop_offset = u32_at(slice, pos + 8)?;
        let reserved = u32_at(slice, pos + 12)?;

        let Some(codec) = FullFatCodec::from_u32(raw_codec) else {
            return Err(Error::InvalidField {
                what: "fullfat sample codec",
                value: raw_codec as u64,
            });
        };
        if reserved != 0 {
            return Err(Error::InvalidField {
                what: "fullfat sample reserved",
                value: reserved as u64,
            });
        }
        if !(MIN_PAYLOAD_SIZE..=MAX_PAYLOAD_SIZE).contains(&payload_size) {
            return Err(Error::InvalidField {
                what: "fullfat sample payload_size",
                value: payload_size as u64,
            });
        }
        if loop_offset >= payload_size {
            return Err(Error::InvalidField {
                what: "fullfat sample loop_offset",
                value: loop_offset as u64,
            });
        }

        let payload_end = ch.payload_offset + ch.payload_size;
        let payload = slice[ch.payload_offset..payload_end].to_vec();
        let padding = slice[payload_end..payload_end + ch.pad_size].to_vec();
        samples.push(FullFatSample {
            rel_offset: pos,
            codec,
            payload_size,
            loop_offset,
            payload,
            padding,
        });
    }

    Ok(FullFatSampleBank {
        samples,
        consumed_end: stream.consumed_end,
    })
}

#[inline]
fn valid_fullfat_hdr(rom: &[u8], ro: usize) -> Option<(u32, u32, u32)> {
    let n = rom.len();
    if ro < MIN_SAMPLE_ROM_OFFSET || ro + 32 > n || (ro & 3) != 0 {
        return None;
    }
    let h0 = u32::from_le_bytes(rom[ro..ro + 4].try_into().ok()?);
    let h1 = u32::from_le_bytes(rom[ro + 4..ro + 8].try_into().ok()?);
    let h2 = u32::from_le_bytes(rom[ro + 8..ro + 12].try_into().ok()?);
    let h3 = u32::from_le_bytes(rom[ro + 12..ro + 16].try_into().ok()?);
    if (h0 != 0 && h0 != 1)
        || h3 != 0
        || !(MIN_PAYLOAD_SIZE..=MAX_PAYLOAD_SIZE).contains(&h1)
        || h2 >= h1
    {
        return None;
    }
    if ro.checked_add(SAMPLE_HEADER_SIZE)?.checked_add(h1 as usize)? > n {
        return None;
    }
    Some((h0, h1, h2))
}

/// Scan a GBA ROM image for pointer-anchored Full Fat Sound Engine sample banks.
pub fn scan_fullfat_sample_banks(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let n = rom.len();
    if n < MIN_SAMPLE_ROM_OFFSET + 32 {
        return Vec::new();
    }

    let max_bus = ROM_BASE.saturating_add((n - 32) as u32);
    let min_bus = ROM_BASE + MIN_SAMPLE_ROM_OFFSET as u32;
    let mut samples: BTreeMap<usize, (u32, u32, u32)> = BTreeMap::new();

    let mut i = 0usize;
    while i + 12 <= n {
        let p0 = u32::from_le_bytes([rom[i], rom[i + 1], rom[i + 2], rom[i + 3]]);
        if p0 >= min_bus && p0 < max_bus && (p0 & 3) == 0 {
            let ro = (p0 - ROM_BASE) as usize;
            if let Some((h0, h1, h2)) = valid_fullfat_hdr(rom, ro) {
                let nxt_off = (ro + SAMPLE_HEADER_SIZE + h1 as usize + 3) & !3;
                let nxt_expected = ROM_BASE.wrapping_add(nxt_off as u32);
                let p1 = u32::from_le_bytes([rom[i + 4], rom[i + 5], rom[i + 6], rom[i + 7]]);
                if p1 == nxt_expected {
                    let mut chain = vec![(ro, h0, h1, h2)];
                    let mut j = i + 4;
                    let mut cur_p = p1;
                    while j + 4 <= n {
                        let p = u32::from_le_bytes([rom[j], rom[j + 1], rom[j + 2], rom[j + 3]]);
                        if p != cur_p {
                            break;
                        }
                        let r = (p - ROM_BASE) as usize;
                        let Some((a0, a1, a2)) = valid_fullfat_hdr(rom, r) else {
                            break;
                        };
                        chain.push((r, a0, a1, a2));
                        let next_r = (r + SAMPLE_HEADER_SIZE + a1 as usize + 3) & !3;
                        cur_p = ROM_BASE.wrapping_add(next_r as u32);
                        j += 4;
                    }

                    if chain.len() >= MIN_ANCHOR_CHAIN {
                        let first_ro = chain[0].0;
                        for (r, a0, a1, a2) in chain {
                            samples.insert(r, (a0, a1, a2));
                        }
                        // Walk backward contiguously from start of anchored chain for un-tabled
                        // prefix samples (e.g. long streaming ADPCM music tracks right before
                        // the pointer-tabled SFX bank).
                        let mut cur_start = first_ro;
                        while cur_start > MIN_SAMPLE_ROM_OFFSET + SAMPLE_HEADER_SIZE + 256 {
                            let lo = cur_start
                                .saturating_sub(0x10_0000)
                                .max(MIN_SAMPLE_ROM_OFFSET);
                            let mut prev_found = None;
                            let mut cand = cur_start.saturating_sub(SAMPLE_HEADER_SIZE + 256) & !3;
                            while cand >= lo {
                                if let Some((b0, b1, b2)) = valid_fullfat_hdr(rom, cand) {
                                    if b1 >= 256
                                        && ((cand + SAMPLE_HEADER_SIZE + b1 as usize + 3) & !3)
                                            == cur_start
                                    {
                                        prev_found = Some((cand, b0, b1, b2));
                                        break;
                                    }
                                }
                                if cand < 4 {
                                    break;
                                }
                                cand -= 4;
                            }
                            let Some((prev_ro, b0, b1, b2)) = prev_found else {
                                break;
                            };
                            samples.insert(prev_ro, (b0, b1, b2));
                            cur_start = prev_ro;
                        }
                        // Walk forward contiguously from end of anchored chain for un-tabled tails.
                        let mut cur_r = (cur_p - ROM_BASE) as usize;
                        while let Some((f0, f1, f2)) = valid_fullfat_hdr(rom, cur_r) {
                            if f1 < MIN_TAIL_PAYLOAD_SIZE {
                                break;
                            }
                            samples.insert(cur_r, (f0, f1, f2));
                            cur_r = (cur_r + SAMPLE_HEADER_SIZE + f1 as usize + 3) & !3;
                        }
                        i = j;
                        continue;
                    }
                }
            }
        }
        i += 4;
    }

    if samples.is_empty() {
        return Vec::new();
    }

    // Group contiguous samples into bank spans.
    let mut banks: Vec<Vec<(usize, u32)>> = Vec::new();
    let mut cur_bank: Vec<(usize, u32)> = Vec::new();
    let mut cur_end: usize = 0;

    for (ro, (_codec, psz, _loff)) in samples {
        let aligned_end = (ro + SAMPLE_HEADER_SIZE + psz as usize + 3) & !3;
        if !cur_bank.is_empty() && ro == cur_end {
            cur_bank.push((ro, psz));
            cur_end = aligned_end;
        } else {
            if !cur_bank.is_empty() {
                banks.push(cur_bank);
            }
            cur_bank = vec![(ro, psz)];
            cur_end = aligned_end;
        }
    }
    if !cur_bank.is_empty() {
        banks.push(cur_bank);
    }

    let mut results = Vec::with_capacity(banks.len());
    for bk in banks {
        let start_off = bk[0].0;
        let (last_ro, last_psz) = bk[bk.len() - 1];
        let total_sz = (last_ro + SAMPLE_HEADER_SIZE + last_psz as usize) - start_off;
        results.push(DetectedFormatExtent {
            format_id: FORMAT_ID_FULLFAT_SAMPLE_BANK,
            subkind: "fullfat_sample_bank",
            offset: start_off,
            size: total_sz,
        });
    }
    results
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_sample(
        buf: &mut Vec<u8>,
        codec: u32,
        payload: &[u8],
        loop_off: u32,
        pad_to_4: bool,
    ) {
        buf.extend_from_slice(&codec.to_le_bytes());
        buf.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        buf.extend_from_slice(&loop_off.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(payload);
        if pad_to_4 {
            while (buf.len() & 3) != 0 {
                buf.push(0);
            }
        }
    }

    #[test]
    fn builds_oki_adpcm_tables_and_decodes_both_codecs() {
        let (dtab, stab) = build_adpcm_tables();
        assert_eq!(dtab.len(), 784);
        assert_eq!(stab.len(), 392);
        // Step 0 (step=16): nib=0 -> diff=2, nib=8 -> diff=-2
        assert_eq!(dtab[0], 2);
        assert_eq!(dtab[8], -2);
        // Step 48 (step=1552): nib=7 -> 194 + 388 + 776 + 1552 = 2910
        assert_eq!(dtab[(48 << 4) | 7], 2910);
        // Step clamping at boundaries
        assert_eq!(stab[0], 0);
        assert_eq!(stab[(48 << 3) | 7], 48);

        let adpcm_sample = FullFatSample {
            rel_offset: 0,
            codec: FullFatCodec::OkiAdpcmXorEc,
            payload_size: 16,
            loop_offset: 0,
            payload: vec![0xEC; 16], // XOR 0xEC -> 0x00 (nibbles 0, 0)
            padding: Vec::new(),
        };
        let pcm = adpcm_sample.decode_pcm();
        assert_eq!(pcm.len(), 32);
        assert!(pcm.iter().all(|&v| (-256..=255).contains(&v)));

        let pcm8_sample = FullFatSample {
            rel_offset: 0,
            codec: FullFatCodec::SignedPcm8,
            payload_size: 16,
            loop_offset: 4,
            payload: (0..16u8).map(|i| i.wrapping_mul(16)).collect(),
            padding: Vec::new(),
        };
        let pcm8 = pcm8_sample.decode_pcm();
        assert_eq!(pcm8.len(), 16);
        assert_eq!(pcm8[0], 0);
        assert_eq!(pcm8[8], -128);
    }

    #[test]
    fn scans_pointer_anchored_bank_with_tail_and_roundtrips() {
        let mut rom = vec![0xFFu8; 0x6000];
        let bank_start = 0x4200usize;

        let mut bank_bytes = Vec::new();
        let mut ptrs = Vec::new();

        // 3 pointer-anchored samples (including non-4-aligned payload size)
        ptrs.push(ROM_BASE + (bank_start + bank_bytes.len()) as u32);
        write_sample(&mut bank_bytes, 0, &[0xAA; 33], 0, true);
        ptrs.push(ROM_BASE + (bank_start + bank_bytes.len()) as u32);
        write_sample(&mut bank_bytes, 1, &[0x10; 48], 8, true);
        ptrs.push(ROM_BASE + (bank_start + bank_bytes.len()) as u32);
        write_sample(&mut bank_bytes, 0, &[0x55; 64], 0, true);
        // 1 un-tabled contiguous tail sample (>= 64B payload)
        write_sample(&mut bank_bytes, 0, &[0xCC; 80], 0, false);

        rom[bank_start..bank_start + bank_bytes.len()].copy_from_slice(&bank_bytes);
        // Write pointer table at 0x1000
        for (i, p) in ptrs.iter().enumerate() {
            let off = 0x1000 + i * 4;
            rom[off..off + 4].copy_from_slice(&p.to_le_bytes());
        }

        let found = scan_fullfat_sample_banks(&rom);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].format_id, FORMAT_ID_FULLFAT_SAMPLE_BANK);
        assert_eq!(found[0].offset, bank_start);
        assert_eq!(found[0].size, bank_bytes.len());

        let slice = &rom[found[0].offset..found[0].offset + found[0].size];
        let parsed = parse(slice).unwrap();
        assert_eq!(parsed.sample_count(), 4);
        assert_eq!(parsed.consumed_end(), slice.len());
        assert_eq!(parsed.to_bytes().unwrap(), slice);
    }
}
