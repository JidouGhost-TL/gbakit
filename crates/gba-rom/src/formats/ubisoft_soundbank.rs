//! Ubisoft Milan `C_SOUNDBANK` v1/v2 audio sample & instrument bank parser, PCM decoder,
//! symmetric writer, and 0%-FP ROM scanner (`audio.ubisoft-milan-soundbank`).
//!
//! Binary layout (little-endian, 4-byte aligned):
//! - Bank Header (`base`):
//!   - `+0x00`: `u16` `num_instruments` (`1..=1024`)
//!   - `+0x02`: `u16` `num_samples` (`4..=1024`)
//!   - `+0x04`: `u32` `instr_table_off` (`0x0C` for v1, `0x10` for v2)
//!   - `+0x08`: `u32` `sample_table_off` (`instr_table_off + num_instruments * 4 ..= 0x40000`)
//!   - `+0x0C`: `u32` `total_size` (v2 only: `max_sample_end ..= max_sample_end + 64`)
//! - Instrument region: `[instr_table_off .. sample_table_off]`
//! - Sample offset table at `sample_table_off`: `u32[num_samples]` monotonically non-decreasing
//!   relative offsets (`>= sample_table_off + num_samples * 4`)
//! - Sample / descriptor records at `base + sample_offs[i]`:
//!   - `stype == 3`: DirectSound 8-bit signed PCM sample (16-byte header + `pcm_size` bytes):
//!     - `+0x00`: `u8` `stype` (`0x03`)
//!     - `+0x01`: `u8` `loop_flag` (`0` = one-shot, `1` = looping)
//!     - `+0x02`: `u16` `rate_word` (`>= 0xF000`)
//!     - `+0x04`: `u32` `pcm_size` (`0..=0x400000`)
//!     - `+0x08`: `u32` `loop_start` (`0x42424242` if one-shot, else `< loop_end`)
//!     - `+0x0C`: `u32` `loop_end` (`0x42424242` if one-shot, else `<= pcm_size`)
//!     - `+0x10`: `i8[pcm_size]` raw signed 8-bit mono PCM samples
//!   - `stype in {0, 4, 6, 7}`: PSG / envelope / control / wave descriptor (`(w0 >> 24) == 0xFF`)

use std::collections::HashSet;


#[inline]
const fn invalid(what: &'static str) -> Error {
    Error::InvalidField { what, value: 0 }
}

use formatkit_core::{u16_at, u32_at, Endian, Error, Result};
use formatkit_layout::{CountedOffsetArraySpec, IntWidth, OffsetOrderPolicy};

use super::{DetectedFormatExtent, FORMAT_ID_UBISOFT_MILAN_SOUNDBANK};

/// One-shot PCM loop sentinel (`"BBBB"`).
pub const ONE_SHOT_SENTINEL: u32 = 0x4242_4242;
/// 8-byte anchor pattern (`"BBBBBBBB"`) formed by `(loop_start, loop_end)` on one-shot PCM samples.
const SENTINEL_ANCHOR: &[u8; 8] = b"BBBBBBBB";

const MIN_INSTRUMENTS: u16 = 1;
const MAX_INSTRUMENTS: u16 = 1024;
const MIN_SAMPLES: u16 = 4;
const MAX_SAMPLES: u16 = 1024;
const MAX_SAMPLE_TABLE_OFF: usize = 0x4_0000;
const MAX_PCM_SIZE: usize = 0x40_0000;
const MIN_PCM_COUNT: usize = 4;
const MIN_SENTINEL_COUNT: usize = 1;
const MIN_PCM_BYTES_TOTAL: usize = 256;
const MAX_V2_TRAILING_PAD: usize = 64;

/// A single sample or PSG/envelope descriptor inside a Ubisoft Milan soundbank.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UbisoftSampleKind {
    /// DirectSound 8-bit signed PCM sample (`stype == 3`).
    Pcm {
        /// `0` = one-shot, `1` = looping.
        loop_flag: u8,
        /// Timer / playback rate word (`>= 0xF000`).
        rate_word: u16,
        /// Loop start offset (`0x42424242` for one-shot).
        loop_start: u32,
        /// Loop end offset (`0x42424242` for one-shot).
        loop_end: u32,
        /// Raw signed 8-bit mono PCM payload.
        pcm_data: Vec<u8>,
    },
    /// Non-PCM PSG / envelope / control / wave descriptor (`stype in {0, 4, 6, 7}`).
    Descriptor {
        /// Descriptor entry type (`0`, `4`, `6`, or `7`).
        stype: u8,
        /// First 32-bit header word (`(header_word >> 24) == 0xFF`).
        header_word: u32,
        /// Exact raw descriptor bytes (at least 12 bytes when non-overlapping).
        raw_data: Vec<u8>,
    },
}

/// An indexed sample/descriptor record in a Ubisoft Milan soundbank.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UbisoftSampleEntry {
    /// Relative byte offset from bank start.
    pub rel_offset: usize,
    /// Parsed sample or descriptor payload.
    pub kind: UbisoftSampleKind,
}

impl UbisoftSampleEntry {
    /// Decode PCM samples to signed 16-bit mono values (`[-128, 127]`), or `None` for descriptors.
    #[must_use]
    pub fn decode_pcm_i16(&self) -> Option<Vec<i16>> {
        match &self.kind {
            UbisoftSampleKind::Pcm { pcm_data, .. } => {
                Some(pcm_data.iter().map(|&b| (b as i8) as i16).collect())
            }
            UbisoftSampleKind::Descriptor { .. } => None,
        }
    }

    /// Serialized byte length of this record.
    #[must_use]
    pub fn byte_len(&self) -> usize {
        match &self.kind {
            UbisoftSampleKind::Pcm { pcm_data, .. } => 16 + pcm_data.len(),
            UbisoftSampleKind::Descriptor { raw_data, .. } => raw_data.len(),
        }
    }
}

/// Parsed Ubisoft Milan `C_SOUNDBANK` v1/v2 container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UbisoftSoundbank {
    /// Container header version (`1` for 12-byte header, `2` for 16-byte header).
    pub version: u8,
    /// Number of instrument entries (`1..=1024`).
    pub num_instruments: u16,
    /// Number of sample/descriptor entries (`4..=1024`).
    pub num_samples: u16,
    /// Byte offset of instrument table (`0x0C` for v1, `0x10` for v2).
    pub instr_table_off: u32,
    /// Byte offset of sample offset table.
    pub sample_table_off: u32,
    /// Explicit total bank size from v2 header (`None` for v1).
    pub total_size_header: Option<u32>,
    /// Raw instrument offset table and instrument records (`[instr_table_off .. sample_table_off]`).
    pub instr_region: Vec<u8>,
    /// Raw relative offsets from the sample offset table.
    pub sample_offsets: Vec<u32>,
    /// Parsed sample and descriptor records.
    pub samples: Vec<UbisoftSampleEntry>,
    /// Exact inter-record and trailing padding spans `(rel_offset, bytes)` preserved for round-trip.
    pub padding_spans: Vec<(usize, Vec<u8>)>,
    /// Total consumed byte length of the bank.
    consumed_end: usize,
}

impl UbisoftSoundbank {
    /// Exact consumed byte length of the soundbank.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Count of DirectSound PCM samples (`stype == 3`).
    #[must_use]
    pub fn pcm_sample_count(&self) -> usize {
        self.samples
            .iter()
            .filter(|s| matches!(s.kind, UbisoftSampleKind::Pcm { .. }))
            .count()
    }

    /// Total PCM payload bytes across all DirectSound samples.
    #[must_use]
    pub fn total_pcm_bytes(&self) -> usize {
        self.samples
            .iter()
            .map(|s| match &s.kind {
                UbisoftSampleKind::Pcm { pcm_data, .. } => pcm_data.len(),
                UbisoftSampleKind::Descriptor { .. } => 0,
            })
            .sum()
    }

    /// Serialize back to exact byte-identical `C_SOUNDBANK` bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = vec![0u8; self.consumed_end];

        // Header
        if self.consumed_end < 12 {
            return Err(invalid("ubisoft soundbank too small"));
        }
        out[0..2].copy_from_slice(&self.num_instruments.to_le_bytes());
        out[2..4].copy_from_slice(&self.num_samples.to_le_bytes());
        out[4..8].copy_from_slice(&self.instr_table_off.to_le_bytes());
        out[8..12].copy_from_slice(&self.sample_table_off.to_le_bytes());
        if let Some(tot) = self.total_size_header {
            if self.consumed_end < 16 {
                return Err(invalid("ubisoft v2 soundbank too small"));
            }
            out[12..16].copy_from_slice(&tot.to_le_bytes());
        }

        // Instrument region
        let inst_off = self.instr_table_off as usize;
        let inst_end = inst_off + self.instr_region.len();
        if inst_end > out.len() {
            return Err(invalid("instrument region out of bounds"));
        }
        out[inst_off..inst_end].copy_from_slice(&self.instr_region);

        // Sample offset table
        let samp_off = self.sample_table_off as usize;
        for (i, &o) in self.sample_offsets.iter().enumerate() {
            let p = samp_off + i * 4;
            if p + 4 > out.len() {
                return Err(invalid("sample table out of bounds"));
            }
            out[p..p + 4].copy_from_slice(&o.to_le_bytes());
        }

        // Preserved gap/padding spans
        for (off, bytes) in &self.padding_spans {
            let end = off + bytes.len();
            if end > out.len() {
                return Err(invalid("padding span out of bounds"));
            }
            out[*off..end].copy_from_slice(bytes);
        }

        // Structured sample and descriptor records
        for entry in &self.samples {
            let p = entry.rel_offset;
            match &entry.kind {
                UbisoftSampleKind::Pcm {
                    loop_flag,
                    rate_word,
                    loop_start,
                    loop_end,
                    pcm_data,
                } => {
                    let end = p + 16 + pcm_data.len();
                    if end > out.len() {
                        return Err(invalid("PCM sample out of bounds"));
                    }
                    let w0 = 3u32 | ((*loop_flag as u32) << 8) | ((*rate_word as u32) << 16);
                    out[p..p + 4].copy_from_slice(&w0.to_le_bytes());
                    out[p + 4..p + 8].copy_from_slice(&(pcm_data.len() as u32).to_le_bytes());
                    out[p + 8..p + 12].copy_from_slice(&loop_start.to_le_bytes());
                    out[p + 12..p + 16].copy_from_slice(&loop_end.to_le_bytes());
                    out[p + 16..end].copy_from_slice(pcm_data);
                }
                UbisoftSampleKind::Descriptor { raw_data, .. } => {
                    let end = p + raw_data.len();
                    if end > out.len() {
                        return Err(invalid("descriptor out of bounds"));
                    }
                    out[p..end].copy_from_slice(raw_data);
                }
            }
        }

        Ok(out)
    }
}

/// Parse and structurally validate a Ubisoft Milan `C_SOUNDBANK` v1/v2 container at the start of `data`.
pub fn parse(data: &[u8]) -> Result<UbisoftSoundbank> {
    if data.len() < 16 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 16,
            available: data.len(),
        });
    }

    let num_instruments = u16_at(data, 0)?;
    let num_samples = u16_at(data, 2)?;
    let instr_table_off = u32_at(data, 4)?;
    let sample_table_off = u32_at(data, 8)?;

    if !(MIN_INSTRUMENTS..=MAX_INSTRUMENTS).contains(&num_instruments)
        || !(MIN_SAMPLES..=MAX_SAMPLES).contains(&num_samples)
    {
        return Err(invalid("ubisoft soundbank counts out of range"));
    }

    if instr_table_off != 12 && instr_table_off != 16 {
        return Err(invalid("ubisoft soundbank invalid instr_table_off"));
    }

    let is_v2 = instr_table_off == 16;
    let total_size_header = if is_v2 { Some(u32_at(data, 12)?) } else { None };

    let inst_off = instr_table_off as usize;
    let samp_off = sample_table_off as usize;
    let min_samp_off = inst_off + (num_instruments as usize) * 4;
    if samp_off < min_samp_off || samp_off > MAX_SAMPLE_TABLE_OFF {
        return Err(invalid("ubisoft soundbank invalid sample_table_off"));
    }

    let n_samp = num_samples as usize;
    let min_rel = samp_off + n_samp * 4;
    if min_rel > data.len() {
        return Err(Error::Truncated {
            offset: samp_off,
            needed: n_samp * 4,
            available: data.len().saturating_sub(samp_off),
        });
    }

    let offset_spec = CountedOffsetArraySpec::new(
        samp_off,
        n_samp,
        IntWidth::U32,
        Endian::Little,
        MAX_SAMPLES as usize,
    )
    .with_order_policy(OffsetOrderPolicy::RequireMonotonic);
    let spans = offset_spec
        .parse(data)
        .map_err(|_| invalid("ubisoft soundbank invalid sample offset"))?;
    let mut sample_offsets = Vec::with_capacity(n_samp);
    for span in &spans {
        let o = span.offset as usize;
        if o < min_rel || o.checked_add(12).is_none_or(|e| e > data.len()) {
            return Err(invalid("ubisoft soundbank invalid sample offset"));
        }
        sample_offsets.push(o as u32);
    }

    let mut pcm_count = 0usize;
    let mut sentinel_count = 0usize;
    let mut pcm_bytes_total = 0usize;
    let mut max_end = min_rel;
    let mut samples = Vec::with_capacity(n_samp);

    for (idx, &o_u32) in sample_offsets.iter().enumerate() {
        let o = o_u32 as usize;
        let w0 = u32_at(data, o)?;
        let w1 = u32_at(data, o + 4)?;
        let w2 = u32_at(data, o + 8)?;
        let stype = (w0 & 0xFF) as u8;

        match stype {
            3 => {
                if o + 16 > data.len() {
                    return Err(Error::Truncated {
                        offset: o,
                        needed: 16,
                        available: data.len().saturating_sub(o),
                    });
                }
                let w3 = u32_at(data, o + 12)?;
                let loop_flag = ((w0 >> 8) & 0xFF) as u8;
                let rate_word = ((w0 >> 16) & 0xFFFF) as u16;
                let pcm_size = w1 as usize;

                if loop_flag > 1 || rate_word < 0xF000 {
                    return Err(invalid("ubisoft soundbank invalid PCM header"));
                }
                if pcm_size > MAX_PCM_SIZE
                    || o.checked_add(16 + pcm_size).is_none_or(|e| e > data.len())
                {
                    return Err(invalid("ubisoft soundbank PCM payload out of bounds"));
                }

                if loop_flag == 0 {
                    if w2 != ONE_SHOT_SENTINEL || w3 != ONE_SHOT_SENTINEL {
                        return Err(invalid("ubisoft soundbank missing one-shot sentinel"));
                    }
                    sentinel_count += 1;
                } else if !(w2 < w3 && w3 <= w1) {
                    return Err(invalid("ubisoft soundbank invalid PCM loop bounds"));
                }

                let end_rel = o + 16 + pcm_size;
                if end_rel > max_end {
                    max_end = end_rel;
                }
                pcm_count += 1;
                pcm_bytes_total += pcm_size;
                samples.push(UbisoftSampleEntry {
                    rel_offset: o,
                    kind: UbisoftSampleKind::Pcm {
                        loop_flag,
                        rate_word,
                        loop_start: w2,
                        loop_end: w3,
                        pcm_data: data[o + 16..end_rel].to_vec(),
                    },
                });
            }
            0 | 4 | 6 | 7 => {
                if (w0 >> 24) != 0xFF {
                    return Err(invalid("ubisoft soundbank invalid descriptor header"));
                }
                let end_rel = if idx + 1 < n_samp {
                    sample_offsets[idx + 1] as usize
                } else {
                    o + 12
                };
                if end_rel > max_end {
                    max_end = end_rel;
                }
                let raw_end = end_rel.max(o);
                samples.push(UbisoftSampleEntry {
                    rel_offset: o,
                    kind: UbisoftSampleKind::Descriptor {
                        stype,
                        header_word: w0,
                        raw_data: data[o..raw_end].to_vec(),
                    },
                });
            }
            _ => {
                return Err(invalid("ubisoft soundbank unknown sample type"));
            }
        }
    }

    if pcm_count < MIN_PCM_COUNT
        || sentinel_count < MIN_SENTINEL_COUNT
        || pcm_bytes_total < MIN_PCM_BYTES_TOTAL
    {
        return Err(invalid("ubisoft soundbank below minimum sample thresholds"));
    }

    let bank_size = if let Some(tot_hdr) = total_size_header {
        let tot = tot_hdr as usize;
        if tot < max_end || tot > max_end + MAX_V2_TRAILING_PAD || tot > data.len() {
            return Err(invalid("ubisoft v2 soundbank total_size mismatch"));
        }
        tot
    } else {
        max_end
    };

    // Record exact uncovered gap/padding spans in [min_rel .. bank_size] for byte-identical round-trip.
    let mut covered = vec![false; bank_size - min_rel];
    for entry in &samples {
        let s = entry.rel_offset.saturating_sub(min_rel);
        let e = (entry.rel_offset + entry.byte_len())
            .min(bank_size)
            .saturating_sub(min_rel);
        for slot in &mut covered[s..e] {
            *slot = true;
        }
    }
    let mut padding_spans = Vec::new();
    let mut i = 0usize;
    while i < covered.len() {
        if !covered[i] {
            let start = i;
            while i < covered.len() && !covered[i] {
                i += 1;
            }
            let abs_start = min_rel + start;
            let abs_end = min_rel + i;
            padding_spans.push((abs_start, data[abs_start..abs_end].to_vec()));
        } else {
            i += 1;
        }
    }

    Ok(UbisoftSoundbank {
        version: if is_v2 { 2 } else { 1 },
        num_instruments,
        num_samples,
        instr_table_off,
        sample_table_off,
        total_size_header,
        instr_region: data[inst_off..samp_off].to_vec(),
        sample_offsets,
        samples,
        padding_spans,
        consumed_end: bank_size,
    })
}

/// Scan a GBA ROM image for verified Ubisoft Milan `C_SOUNDBANK` v1/v2 containers (0.00% FP).
pub fn scan_ubisoft_milan_soundbank(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let rom_len = rom.len();
    if rom_len < 64 {
        return Vec::new();
    }

    let mut found_bases = HashSet::new();
    let mut entries: Vec<DetectedFormatExtent> = Vec::new();
    let mut pos = 0usize;

    while pos + SENTINEL_ANCHOR.len() <= rom_len {
        let Some(rel) = find_bytes(&rom[pos..], SENTINEL_ANCHOR) else {
            break;
        };
        let idx = pos + rel;
        pos = idx + 4;

        if idx < 24 || (idx & 3) != 0 {
            continue;
        }
        let s_off = idx - 8;
        let Ok(w0) = u32_at(rom, s_off) else {
            continue;
        };
        let Ok(w1) = u32_at(rom, s_off + 4) else {
            continue;
        };
        if (w0 & 0xFFFF) != 0x0003
            || (w0 >> 16) < 0xF000
            || !(16..=MAX_PCM_SIZE as u32).contains(&w1)
        {
            continue;
        }

        // Skip if this sample lies inside an already-matched bank.
        if entries
            .iter()
            .any(|e| e.offset <= s_off && s_off < e.offset + e.size)
        {
            continue;
        }

        // Walk backwards from s_off - 4 in 4-byte steps to recover offs[0].
        let mut p = s_off;
        let mut prev_v: Option<u32> = None;
        let mut count = 0usize;
        while p >= 8 && count < MAX_SAMPLES as usize {
            p -= 4;
            let Ok(v) = u32_at(rom, p) else {
                break;
            };
            if v == 0 || v > 0x80_0000 {
                break;
            }
            if let Some(pv) = prev_v {
                if v > pv {
                    break;
                }
            }
            prev_v = Some(v);
            count += 1;
        }

        let Some(first_off) = prev_v else {
            continue;
        };
        let first_off = first_off as usize;
        if s_off < first_off {
            continue;
        }
        let base = s_off - first_off;
        if (base & 3) != 0 || found_bases.contains(&base) {
            continue;
        }

        if let Ok(bank) = parse(&rom[base..]) {
            found_bases.insert(base);
            entries.push(DetectedFormatExtent {
                format_id: FORMAT_ID_UBISOFT_MILAN_SOUNDBANK,
                subkind: if bank.version == 2 {
                    "soundbank_v2"
                } else {
                    "soundbank_v1"
                },
                offset: base,
                size: bank.consumed_end(),
            });
        }
    }

    entries
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    let first = needle[0];
    let mut i = 0usize;
    let limit = haystack.len() - needle.len();
    while i <= limit {
        let rel = haystack[i..=limit].iter().position(|&b| b == first)?;
        let cand = i + rel;
        if &haystack[cand..cand + needle.len()] == needle {
            return Some(cand);
        }
        i = cand + 1;
    }
    None
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn make_synthetic_soundbank(v2: bool, trailing_pad: usize) -> Vec<u8> {
        let num_instruments: u16 = 2;
        let num_samples: u16 = 5; // 4 PCM + 1 PSG descriptor
        let instr_table_off: u32 = if v2 { 16 } else { 12 };
        let instr_region = vec![0xAAu8; 16]; // 2*4 + 8 bytes of instrument data
        let sample_table_off = instr_table_off + instr_region.len() as u32;
        let data_start = sample_table_off as usize + (num_samples as usize) * 4;

        let mut payload = Vec::new();
        let mut offsets = Vec::new();

        // Sample 0: one-shot PCM (64 bytes)
        offsets.push((data_start + payload.len()) as u32);
        payload.extend_from_slice(&(0xFF40_0003u32).to_le_bytes());
        payload.extend_from_slice(&64u32.to_le_bytes());
        payload.extend_from_slice(&ONE_SHOT_SENTINEL.to_le_bytes());
        payload.extend_from_slice(&ONE_SHOT_SENTINEL.to_le_bytes());
        payload.extend((0..64u8).map(|i| i.wrapping_mul(3)));

        // Sample 1: looping PCM (96 bytes)
        offsets.push((data_start + payload.len()) as u32);
        payload.extend_from_slice(&(0xFFFF_0103u32).to_le_bytes());
        payload.extend_from_slice(&96u32.to_le_bytes());
        payload.extend_from_slice(&16u32.to_le_bytes());
        payload.extend_from_slice(&96u32.to_le_bytes());
        payload.extend((0..96u8).map(|i| i.wrapping_mul(5)));

        // Sample 2: one-shot PCM (64 bytes)
        offsets.push((data_start + payload.len()) as u32);
        payload.extend_from_slice(&(0xFF40_0003u32).to_le_bytes());
        payload.extend_from_slice(&64u32.to_le_bytes());
        payload.extend_from_slice(&ONE_SHOT_SENTINEL.to_le_bytes());
        payload.extend_from_slice(&ONE_SHOT_SENTINEL.to_le_bytes());
        payload.extend((0..64u8).map(|i| i.wrapping_add(0x20)));

        // Sample 3: one-shot PCM (64 bytes)
        offsets.push((data_start + payload.len()) as u32);
        payload.extend_from_slice(&(0xFF80_0003u32).to_le_bytes());
        payload.extend_from_slice(&64u32.to_le_bytes());
        payload.extend_from_slice(&ONE_SHOT_SENTINEL.to_le_bytes());
        payload.extend_from_slice(&ONE_SHOT_SENTINEL.to_le_bytes());
        payload.extend((0..64u8).map(|i| i.wrapping_add(0x40)));

        // Sample 4: PSG descriptor (stype = 0, 12 bytes)
        offsets.push((data_start + payload.len()) as u32);
        payload.extend_from_slice(&0xFFFF_FF00u32.to_le_bytes());
        payload.extend_from_slice(&0x0000_0010u32.to_le_bytes());
        payload.extend_from_slice(&0x0000_0020u32.to_le_bytes());

        let max_end = data_start + payload.len();
        let total_size = max_end + if v2 { trailing_pad } else { 0 };

        let mut out = Vec::with_capacity(total_size);
        out.extend_from_slice(&num_instruments.to_le_bytes());
        out.extend_from_slice(&num_samples.to_le_bytes());
        out.extend_from_slice(&instr_table_off.to_le_bytes());
        out.extend_from_slice(&sample_table_off.to_le_bytes());
        if v2 {
            out.extend_from_slice(&(total_size as u32).to_le_bytes());
        }
        out.extend_from_slice(&instr_region);
        for o in offsets {
            out.extend_from_slice(&o.to_le_bytes());
        }
        out.extend_from_slice(&payload);
        if v2 && trailing_pad > 0 {
            out.extend(std::iter::repeat_n(0xCCu8, trailing_pad));
        }
        out
    }

    #[test]
    fn parses_and_roundtrips_v1_and_v2_soundbanks() {
        for (v2, pad) in [(false, 0), (true, 0), (true, 12)] {
            let raw = make_synthetic_soundbank(v2, pad);
            let bank = parse(&raw).expect("should parse synthetic soundbank");
            assert_eq!(bank.version, if v2 { 2 } else { 1 });
            assert_eq!(bank.num_instruments, 2);
            assert_eq!(bank.num_samples, 5);
            assert_eq!(bank.pcm_sample_count(), 4);
            assert_eq!(bank.total_pcm_bytes(), 288);
            assert_eq!(bank.consumed_end(), raw.len());

            let pcm0 = bank.samples[0].decode_pcm_i16().expect("PCM sample");
            assert_eq!(pcm0.len(), 64);
            assert!(bank.samples[4].decode_pcm_i16().is_none());

            let repacked = bank.to_bytes().expect("roundtrip");
            assert_eq!(repacked, raw);
        }
    }

    #[test]
    fn scans_soundbank_in_rom_and_rejects_noise() {
        let bank = make_synthetic_soundbank(true, 8);
        let mut rom = vec![0xFFu8; 0x1000];
        rom[0x200..0x200 + bank.len()].copy_from_slice(&bank);

        let hits = scan_ubisoft_milan_soundbank(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].format_id, FORMAT_ID_UBISOFT_MILAN_SOUNDBANK);
        assert_eq!(hits[0].subkind, "soundbank_v2");
        assert_eq!(hits[0].offset, 0x200);
        assert_eq!(hits[0].size, bank.len());

        // Stray BBBBBBBB sentinel without a valid header produces zero hits.
        let mut noise = vec![0x00u8; 0x400];
        noise[0x100..0x108].copy_from_slice(SENTINEL_ANCHOR);
        assert!(scan_ubisoft_milan_soundbank(&noise).is_empty());
    }

    #[test]
    fn rejects_invalid_loop_bounds_and_v2_size_mismatch() {
        let mut bad_loop = make_synthetic_soundbank(false, 0);
        // Corrupt sample 1 loop_start >= loop_end
        let samp1_off = u32_at(&bad_loop, 28 + 4).unwrap() as usize;
        bad_loop[samp1_off + 8..samp1_off + 12].copy_from_slice(&96u32.to_le_bytes());
        assert!(parse(&bad_loop).is_err());

        let mut bad_v2_sz = make_synthetic_soundbank(true, 0);
        // Corrupt v2 total_size to exceed max_end + 64
        let bad_tot = (bad_v2_sz.len() + 100) as u32;
        bad_v2_sz[12..16].copy_from_slice(&bad_tot.to_le_bytes());
        assert!(parse(&bad_v2_sz).is_err());
    }
}
