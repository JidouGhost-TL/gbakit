//! Nintendo SPD1 / WarioWare 2-Stage Split-Stream RLE + 4bpp Bitpack Codec (`compress.spd1-rle`).
//!
//! Verified via clean-room ARM/Thumb disassembly of *WarioWare: Twisted!* (`RZWE`, Stage 1 ARM
//! `0x0800109C`, Stage 2 DMA3-RLE ARM `0x08000B94`, loader `FUN_08003cd6`), *WarioWare, Inc.*
//! (`AZWE`), and *Rhythm Tengoku* (`BRIJ`), covering `4,254` compressed graphics assets (`~8.93 MiB`
//! raw, `~6.33 MiB` net-new dark across the trilogy).
//!
//! ## Format Layout
//! Each compressed asset is a contiguous ROM region `[start .. desc_off + 16)` ending with a
//! 16-byte Stage 2 descriptor (`desc`):
//! - `+0x00`: `p0: u32_le` — ROM bus pointer (`0x08000000 + off`).
//!   - If `mode == 0`: pointer to raw 16-bit halfword literal stream.
//!   - If `mode == 1`: pointer to a 16-byte Stage 1 bitpack descriptor (`p0 + 16 == p1`).
//! - `+0x04`: `p1: u32_le` — ROM bus pointer to Stage 2 byte control stream (`ctrl`).
//! - `+0x08`: `ctrl_count: u16_le` — number of non-zero control runs in `ctrl`.
//! - `+0x0A`: `out_halfwords: u16_le` — exact output size in 16-bit halfwords (`bytes / 2`).
//! - `+0x0C`: `mode: u32_le` — `0` (Stage 2 RLE only) or `1` (Stage 1 4bpp bitpack + Stage 2 RLE).
//!
//! ### Stage 2 (DMA3 16-bit Alternating Literal/Repeat RLE)
//! Alternates between copying `n` halfwords from the literal stream and repeating the last written
//! halfword `n` times. A control byte of `0` means `255` halfwords and stays in the same phase
//! without decrementing `ctrl_count`; a non-zero byte `n` decrements `ctrl_count` and flips phase.
//!
//! ### Stage 1 (4bpp Palette-Indexed 1bpp/2bpp Bitpack, `mode == 1`)
//! 16-byte descriptor at `p0`:
//! `(data_ptr: u32, out_halfwords: u16, unit_count: u16, flag1_ptr: u32, flag2_ptr: u32)`.
//! `flag1` and `flag2` are LSB-first 32-bit word bitstreams. For each of `unit_count` units:
//! - `flag1 == 0`: emit 1 raw `u16` from `data_ptr`.
//! - `flag1 == 1, flag2 == 0` (1bpp -> 4bpp): read `fp: u16` (`c0 = fp & 0xF`, `c1 = (fp >> 4) & 0xF`,
//!   `reps = (fp >> 8) + 1`), then read `reps` `u16` bitmasks expanding each bit to 4bpp (`4` `u16`s).
//! - `flag1 == 1, flag2 == 1` (2bpp -> 4bpp): read `fp: u16` (4 palette nibbles), read `r4: u16`
//!   (high byte = 4 initial 2-bit pixels -> `1` `u16`; low byte = `reps - 1`), then read `reps`
//!   `u16` bitmasks expanding each 2-bit pair to 4bpp (`2` `u16`s).

#![forbid(unsafe_code)]

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

/// Maximum uncompressed output accepted by [`decode_spd1_rle`] (`256 KiB`).
pub const SPD1_RLE_MAX_OUTPUT: usize = 256 * 1024;

/// GBA ROM bus base address (`0x0800_0000`).
const ROM_BUS_BASE: u32 = 0x0800_0000;

/// Metadata returned when decoding a Stage 2 descriptor in-place from a full ROM buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spd1RleRomSpan {
    /// Earliest ROM byte offset belonging to this compressed asset.
    pub start: usize,
    /// Exclusive ROM byte offset (`desc_off + 16`).
    pub end: usize,
    /// Exact decompressed byte length (`out_halfwords * 2`).
    pub decoded_len: usize,
    /// Compression mode (`0` = Stage 2 RLE only, `1` = Stage 1 bitpack + Stage 2 RLE).
    pub mode: u32,
}

#[inline]
fn read_u16_le(buf: &[u8], off: usize) -> Option<u16> {
    let bytes: [u8; 2] = buf.get(off..off + 2)?.try_into().ok()?;
    Some(u16::from_le_bytes(bytes))
}

#[inline]
fn read_u32_le(buf: &[u8], off: usize) -> Option<u32> {
    let bytes: [u8; 4] = buf.get(off..off + 4)?.try_into().ok()?;
    Some(u32::from_le_bytes(bytes))
}

/// Decode Stage 1 (4bpp palette-indexed 1bpp/2bpp bitpack) from `buf` given relative offsets.
///
/// Returns `(decoded_bytes, data_end, flag1_end, flag2_end)`.
fn decode_stage1_at(
    buf: &[u8],
    data_off: usize,
    out_hw: usize,
    unit_cnt: usize,
    f1_off: usize,
    f2_off: usize,
) -> Result<(Vec<u8>, usize, usize, usize)> {
    if unit_cnt == 0 || out_hw == 0 || out_hw * 2 > SPD1_RLE_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "spd1_s1_header",
            value: ((unit_cnt as u64) << 16) | (out_hw as u64),
        });
    }
    let target_bytes = out_hw * 2;
    let mut dp = data_off;
    let mut f1p = f1_off;
    let mut f2p = f2_off;

    let mut f1_word = read_u32_le(buf, f1p).ok_or(Error::Truncated {
        offset: f1p,
        needed: 4,
        available: buf.len().saturating_sub(f1p),
    })?;
    f1p += 4;
    let mut f1_bits: u32 = 32;

    let mut f2_word = read_u32_le(buf, f2p).ok_or(Error::Truncated {
        offset: f2p,
        needed: 4,
        available: buf.len().saturating_sub(f2p),
    })?;
    f2p += 4;
    let mut f2_bits: u32 = 32;

    let mut out = Vec::with_capacity(target_bytes);

    for _ in 0..unit_cnt {
        let b1 = f1_word & 1;
        f1_word >>= 1;
        f1_bits -= 1;

        if b1 == 0 {
            if out.len() + 2 > target_bytes {
                return Err(Error::InvalidField {
                    what: "spd1_s1_overflow",
                    value: out.len() as u64,
                });
            }
            let hw = read_u16_le(buf, dp).ok_or(Error::Truncated {
                offset: dp,
                needed: 2,
                available: buf.len().saturating_sub(dp),
            })?;
            dp += 2;
            out.extend_from_slice(&hw.to_le_bytes());
        } else {
            let b2 = f2_word & 1;
            f2_word >>= 1;
            f2_bits -= 1;

            if b2 == 0 {
                let fp = read_u16_le(buf, dp).ok_or(Error::Truncated {
                    offset: dp,
                    needed: 2,
                    available: buf.len().saturating_sub(dp),
                })?;
                dp += 2;
                let c = [fp & 0x0F, (fp >> 4) & 0x0F];
                let reps = ((fp >> 8) as usize) + 1;
                if out.len() + reps * 8 > target_bytes {
                    return Err(Error::InvalidField {
                        what: "spd1_s1_1bpp_overflow",
                        value: (out.len() + reps * 8) as u64,
                    });
                }
                for _ in 0..reps {
                    let ip = read_u16_le(buf, dp).ok_or(Error::Truncated {
                        offset: dp,
                        needed: 2,
                        available: buf.len().saturating_sub(dp),
                    })?;
                    dp += 2;
                    for g in 0..4usize {
                        let mut hw: u16 = 0;
                        for k in 0..4usize {
                            let bit = ((ip >> (g * 4 + k)) & 1) as usize;
                            hw |= c[bit] << (k * 4);
                        }
                        out.extend_from_slice(&hw.to_le_bytes());
                    }
                }
            } else {
                let fp = read_u16_le(buf, dp).ok_or(Error::Truncated {
                    offset: dp,
                    needed: 4,
                    available: buf.len().saturating_sub(dp),
                })?;
                let r4 = read_u16_le(buf, dp + 2).ok_or(Error::Truncated {
                    offset: dp + 2,
                    needed: 2,
                    available: buf.len().saturating_sub(dp + 2),
                })?;
                dp += 4;
                let c = [
                    fp & 0x0F,
                    (fp >> 4) & 0x0F,
                    (fp >> 8) & 0x0F,
                    (fp >> 12) & 0x0F,
                ];
                let reps = ((r4 & 0xFF) as usize) + 1;
                if out.len() + 2 + reps * 4 > target_bytes {
                    return Err(Error::InvalidField {
                        what: "spd1_s1_2bpp_overflow",
                        value: (out.len() + 2 + reps * 4) as u64,
                    });
                }
                let mut hw0: u16 = 0;
                for k in 0..4usize {
                    let idx = ((r4 >> (8 + k * 2)) & 3) as usize;
                    hw0 |= c[idx] << (k * 4);
                }
                out.extend_from_slice(&hw0.to_le_bytes());

                for _ in 0..reps {
                    let ip = read_u16_le(buf, dp).ok_or(Error::Truncated {
                        offset: dp,
                        needed: 2,
                        available: buf.len().saturating_sub(dp),
                    })?;
                    dp += 2;
                    for g in 0..2usize {
                        let mut hw: u16 = 0;
                        for k in 0..4usize {
                            let idx = ((ip >> (g * 8 + k * 2)) & 3) as usize;
                            hw |= c[idx] << (k * 4);
                        }
                        out.extend_from_slice(&hw.to_le_bytes());
                    }
                }
            }

            if f2_bits == 0 {
                if let Some(w) = read_u32_le(buf, f2p) {
                    f2_word = w;
                    f2p += 4;
                }
                f2_bits = 32;
            }
        }

        if f1_bits == 0 {
            if let Some(w) = read_u32_le(buf, f1p) {
                f1_word = w;
                f1p += 4;
            }
            f1_bits = 32;
        }
    }

    if out.len() != target_bytes {
        return Err(Error::InvalidField {
            what: "spd1_s1_out_len",
            value: out.len() as u64,
        });
    }
    Ok((out, dp, f1p, f2p))
}

/// Decode Stage 2 (DMA3 16-bit alternating literal/repeat RLE) given a literal stream and a
/// control stream slice. Returns `(decoded_bytes, lit_consumed_bytes, ctrl_consumed_bytes)`.
fn decode_stage2_streams(
    lit_buf: &[u8],
    ctrl_buf: &[u8],
    ctrl_cnt: usize,
    out_hw: usize,
    max_output: usize,
) -> Result<(Vec<u8>, usize, usize)> {
    let target_bytes = out_hw.saturating_mul(2);
    let limit = max_output.min(SPD1_RLE_MAX_OUTPUT);
    if ctrl_cnt == 0 || out_hw == 0 || target_bytes > limit {
        return Err(Error::InvalidField {
            what: "spd1_s2_header",
            value: target_bytes as u64,
        });
    }

    let mut out = Vec::with_capacity(target_bytes);
    let mut sp = 0usize;
    let mut cp = 0usize;
    let mut rem = ctrl_cnt;
    let mut is_lit = true;

    while rem > 0 {
        if cp >= ctrl_buf.len() {
            return Err(Error::Truncated {
                offset: cp,
                needed: 1,
                available: 0,
            });
        }
        let n = ctrl_buf[cp];
        cp += 1;
        let cnt = if n == 0 { 255usize } else { n as usize };
        if n != 0 {
            rem -= 1;
        }

        if is_lit {
            let byte_cnt = cnt * 2;
            if sp + byte_cnt > lit_buf.len() {
                return Err(Error::Truncated {
                    offset: sp,
                    needed: byte_cnt,
                    available: lit_buf.len().saturating_sub(sp),
                });
            }
            if out.len() + byte_cnt > target_bytes {
                return Err(Error::InvalidField {
                    what: "spd1_s2_lit_overflow",
                    value: (out.len() + byte_cnt) as u64,
                });
            }
            out.extend_from_slice(&lit_buf[sp..sp + byte_cnt]);
            sp += byte_cnt;
            if n != 0 {
                is_lit = false;
            }
        } else {
            if out.len() < 2 {
                return Err(Error::InvalidField {
                    what: "spd1_s2_repeat_empty",
                    value: 0,
                });
            }
            let byte_cnt = cnt * 2;
            if out.len() + byte_cnt > target_bytes {
                return Err(Error::InvalidField {
                    what: "spd1_s2_rep_overflow",
                    value: (out.len() + byte_cnt) as u64,
                });
            }
            let lo = out[out.len() - 2];
            let hi = out[out.len() - 1];
            for _ in 0..cnt {
                out.push(lo);
                out.push(hi);
            }
            if n != 0 {
                is_lit = true;
            }
        }
    }

    if out.len() != target_bytes {
        return Err(Error::InvalidField {
            what: "spd1_s2_out_len",
            value: out.len() as u64,
        });
    }
    Ok((out, sp, cp))
}

/// Verify and decode an SPD1/WarioWare descriptor located at `desc_off` inside a full GBA ROM.
///
/// Enforces tight contiguity invariants observed across 100% of *WarioWare: Twisted!*,
/// *WarioWare, Inc.*, and *Rhythm Tengoku* assets:
/// - `p0 < p1 < desc_off`, `desc_off - p0 < 256 KiB`
/// - `ctrl` ends within `0..=3` alignment bytes of `desc_off`
/// - `mode == 0`: literal stream ends within `0..=3` alignment bytes of `p1`
/// - `mode == 1`: `p0 + 16 == p1`, Stage 1 decodes cleanly to `stage1.out_hw * 2`, and Stage 2
///   consumes 100% of Stage 1's output.
pub fn decode_spd1_rle_in_rom(
    rom: &[u8],
    desc_off: usize,
    max_output: usize,
) -> Result<(Vec<u8>, Spd1RleRomSpan)> {
    if desc_off + 16 > rom.len() {
        return Err(Error::Truncated {
            offset: desc_off,
            needed: 16,
            available: rom.len().saturating_sub(desc_off),
        });
    }
    let p0 = read_u32_le(rom, desc_off).unwrap();
    let p1 = read_u32_le(rom, desc_off + 4).unwrap();
    let ctrl_cnt = read_u16_le(rom, desc_off + 8).unwrap() as usize;
    let out_hw = read_u16_le(rom, desc_off + 10).unwrap() as usize;
    let mode = read_u32_le(rom, desc_off + 12).unwrap();

    if mode > 1 || ctrl_cnt == 0 || out_hw == 0 {
        return Err(Error::InvalidField {
            what: "spd1_desc_fields",
            value: mode as u64,
        });
    }
    let rom_end_bus = ROM_BUS_BASE.saturating_add(rom.len() as u32);
    if p0 < ROM_BUS_BASE || p0 >= rom_end_bus || p1 < ROM_BUS_BASE || p1 >= rom_end_bus {
        return Err(Error::InvalidField {
            what: "spd1_desc_ptrs",
            value: p0 as u64,
        });
    }
    let p0o = (p0 - ROM_BUS_BASE) as usize;
    let p1o = (p1 - ROM_BUS_BASE) as usize;
    if !(p0o < p1o && p1o < desc_off && desc_off - p0o < SPD1_RLE_MAX_OUTPUT) {
        return Err(Error::InvalidField {
            what: "spd1_desc_order",
            value: p0o as u64,
        });
    }

    let ctrl_slice = &rom[p1o..desc_off];

    if mode == 0 {
        let lit_slice = &rom[p0o..p1o];
        let (out, sp, cp) =
            decode_stage2_streams(lit_slice, ctrl_slice, ctrl_cnt, out_hw, max_output)?;
        if desc_off - (p1o + cp) > 3 || p1o - (p0o + sp) > 3 {
            return Err(Error::InvalidField {
                what: "spd1_m0_slack",
                value: (desc_off - (p1o + cp)) as u64,
            });
        }
        let span = Spd1RleRomSpan {
            start: p0o,
            end: desc_off + 16,
            decoded_len: out.len(),
            mode: 0,
        };
        Ok((out, span))
    } else {
        if p0o + 16 != p1o || (p0o & 3) != 0 {
            return Err(Error::InvalidField {
                what: "spd1_m1_p0_align",
                value: p0o as u64,
            });
        }
        let s1_data = read_u32_le(rom, p0o).unwrap();
        let s1_out_hw = read_u16_le(rom, p0o + 4).unwrap() as usize;
        let s1_units = read_u16_le(rom, p0o + 6).unwrap() as usize;
        let s1_f1 = read_u32_le(rom, p0o + 8).unwrap();
        let s1_f2 = read_u32_le(rom, p0o + 12).unwrap();

        if s1_data < ROM_BUS_BASE
            || s1_data >= p0
            || (s1_data & 1) != 0
            || s1_f1 < ROM_BUS_BASE
            || s1_f1 >= p0
            || (s1_f1 & 3) != 0
            || s1_f2 < ROM_BUS_BASE
            || s1_f2 >= p0
            || (s1_f2 & 3) != 0
        {
            return Err(Error::InvalidField {
                what: "spd1_s1_ptrs",
                value: s1_data as u64,
            });
        }
        let d_off = (s1_data - ROM_BUS_BASE) as usize;
        let f1_off = (s1_f1 - ROM_BUS_BASE) as usize;
        let f2_off = (s1_f2 - ROM_BUS_BASE) as usize;
        let earliest = d_off.min(f1_off).min(f2_off).min(p0o);
        if desc_off - earliest >= SPD1_RLE_MAX_OUTPUT {
            return Err(Error::InvalidField {
                what: "spd1_m1_span",
                value: (desc_off - earliest) as u64,
            });
        }

        let (s1_bytes, _dp_end, _f1_end, _f2_end) =
            decode_stage1_at(rom, d_off, s1_out_hw, s1_units, f1_off, f2_off)?;
        let (out, sp, cp) =
            decode_stage2_streams(&s1_bytes, ctrl_slice, ctrl_cnt, out_hw, max_output)?;
        if desc_off - (p1o + cp) > 3 || sp != s1_bytes.len() {
            return Err(Error::InvalidField {
                what: "spd1_m1_slack",
                value: (desc_off - (p1o + cp)) as u64,
            });
        }
        let span = Spd1RleRomSpan {
            start: earliest,
            end: desc_off + 16,
            decoded_len: out.len(),
            mode: 1,
        };
        Ok((out, span))
    }
}

/// Decode a standalone contiguous SPD1/WarioWare compressed slice (`[start .. desc_off + 16)`).
///
/// Reconstructs the ROM base offset directly from the trailing 16-byte descriptor so no external
/// ROM offset is needed.
pub fn decode_spd1_rle(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    if input.len() < 20 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 20,
            available: input.len(),
        });
    }
    let desc_rel = input.len() - 16;
    let p0 = read_u32_le(input, desc_rel).unwrap();
    let p1 = read_u32_le(input, desc_rel + 4).unwrap();
    let ctrl_cnt = read_u16_le(input, desc_rel + 8).unwrap() as usize;
    let out_hw = read_u16_le(input, desc_rel + 10).unwrap() as usize;
    let mode = read_u32_le(input, desc_rel + 12).unwrap();

    if mode > 1 || ctrl_cnt == 0 || out_hw == 0 || p0 < ROM_BUS_BASE || p1 <= p0 {
        return Err(Error::InvalidField {
            what: "spd1_slice_desc",
            value: mode as u64,
        });
    }

    if mode == 0 {
        // In mode 0, `input` starts at `p0`, so `p1_rel = p1 - p0`.
        let p1_rel = (p1 - p0) as usize;
        if p1_rel >= desc_rel {
            return Err(Error::InvalidField {
                what: "spd1_m0_p1_rel",
                value: p1_rel as u64,
            });
        }
        let (out, sp, cp) = decode_stage2_streams(
            &input[..p1_rel],
            &input[p1_rel..desc_rel],
            ctrl_cnt,
            out_hw,
            max_output,
        )?;
        if desc_rel - (p1_rel + cp) > 3 || p1_rel - sp > 3 {
            return Err(Error::InvalidField {
                what: "spd1_m0_slice_slack",
                value: (desc_rel - (p1_rel + cp)) as u64,
            });
        }
        Ok(DecodeOutcome {
            bytes: out,
            consumed: input.len(),
        })
    } else {
        // In mode 1, `p0 + 16 == p1` and `p0_rel` is 4-byte aligned.
        // Locate `p1_rel` by scanning backwards from `desc_rel` (allowing 0..=3 zero pad bytes)
        // for `ctrl_cnt` non-zero bytes, also checking any leading 0x00 run bytes.
        if p0.saturating_add(16) != p1 {
            return Err(Error::InvalidField {
                what: "spd1_m1_p1_offset",
                value: (p1 - p0) as u64,
            });
        }
        for pad in 0..=3usize {
            if desc_rel < pad + ctrl_cnt + 16 {
                continue;
            }
            let ctrl_end = desc_rel - pad;
            if pad > 0 && input[ctrl_end..desc_rel].iter().any(|&b| b != 0) {
                continue;
            }
            // Walk backwards counting `ctrl_cnt` non-zero bytes.
            let mut nz = 0usize;
            let mut scan = ctrl_end;
            while scan > 16 && nz < ctrl_cnt {
                scan -= 1;
                if input[scan] != 0 {
                    nz += 1;
                }
            }
            if nz != ctrl_cnt {
                continue;
            }
            // Allow 0..=16 leading 0x00 bytes (255-halfword literal prefix runs).
            let mut cand = scan;
            while cand >= 16 {
                if cand >= 16 && (cand & 3) == 0 {
                    let p0_rel = cand - 16;
                    if let Some(base_bus) = p0.checked_sub(p0_rel as u32) {
                        if base_bus >= ROM_BUS_BASE {
                            let s1_data = read_u32_le(input, p0_rel).unwrap();
                            let s1_out_hw = read_u16_le(input, p0_rel + 4).unwrap() as usize;
                            let s1_units = read_u16_le(input, p0_rel + 6).unwrap() as usize;
                            let s1_f1 = read_u32_le(input, p0_rel + 8).unwrap();
                            let s1_f2 = read_u32_le(input, p0_rel + 12).unwrap();
                            if s1_data >= base_bus
                                && s1_data < p0
                                && s1_f1 >= base_bus
                                && s1_f1 < p0
                                && s1_f2 >= base_bus
                                && s1_f2 < p0
                                && s1_data.min(s1_f1).min(s1_f2) == base_bus
                            {
                                let d_rel = (s1_data - base_bus) as usize;
                                let f1_rel = (s1_f1 - base_bus) as usize;
                                let f2_rel = (s1_f2 - base_bus) as usize;
                                if let Ok((s1_bytes, _, _, _)) = decode_stage1_at(
                                    input, d_rel, s1_out_hw, s1_units, f1_rel, f2_rel,
                                ) {
                                    if let Ok((out, sp, cp)) = decode_stage2_streams(
                                        &s1_bytes,
                                        &input[cand..desc_rel],
                                        ctrl_cnt,
                                        out_hw,
                                        max_output,
                                    ) {
                                        if sp == s1_bytes.len() && desc_rel - (cand + cp) <= 3 {
                                            return Ok(DecodeOutcome {
                                                bytes: out,
                                                consumed: input.len(),
                                            });
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                if cand == 16 || input[cand - 1] != 0 {
                    break;
                }
                cand -= 1;
            }
        }
        Err(Error::InvalidField {
            what: "spd1_m1_slice_decode",
            value: ctrl_cnt as u64,
        })
    }
}

/// Encode raw even-length data into a valid Stage 2 (`mode == 0`) SPD1/WarioWare stream
/// rooted at synthetic ROM bus address `ROM_BUS_BASE + 0x1000`.
pub fn encode_spd1_rle(raw: &[u8]) -> Result<Vec<u8>> {
    if raw.is_empty() || (raw.len() & 1) != 0 || raw.len() > SPD1_RLE_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "spd1_encode_len",
            value: raw.len() as u64,
        });
    }
    let hw_count = raw.len() / 2;
    let mut lit: Vec<u8> = Vec::new();
    let mut ctrl: Vec<u8> = Vec::new();
    let mut ctrl_cnt: u16 = 0;

    let mut i = 0usize;
    let mut is_lit = true;
    while i < hw_count {
        if is_lit {
            // Collect literal halfwords until we see a repeat run of >= 3 identical halfwords
            // (after at least 1 literal halfword so repeat has a predecessor).
            let start = i;
            i += 1;
            while i < hw_count {
                let prev = &raw[(i - 1) * 2..i * 2];
                let mut rep = 0usize;
                while i + rep < hw_count && &raw[(i + rep) * 2..(i + rep + 1) * 2] == prev {
                    rep += 1;
                }
                if rep >= 3 {
                    break;
                }
                i += 1;
            }
            let mut run = i - start;
            lit.extend_from_slice(&raw[start * 2..i * 2]);
            while run > 255 {
                ctrl.push(0);
                run -= 255;
            }
            ctrl.push(run as u8);
            ctrl_cnt = ctrl_cnt.checked_add(1).ok_or(Error::InvalidField {
                what: "spd1_ctrl_cnt_overflow",
                value: u16::MAX as u64,
            })?;
            is_lit = false;
        } else {
            let prev = &raw[(i - 1) * 2..i * 2];
            let start = i;
            while i < hw_count && &raw[i * 2..(i + 1) * 2] == prev {
                i += 1;
            }
            let mut run = i - start;
            while run > 255 {
                ctrl.push(0);
                run -= 255;
            }
            ctrl.push(run as u8);
            ctrl_cnt = ctrl_cnt.checked_add(1).ok_or(Error::InvalidField {
                what: "spd1_ctrl_cnt_overflow",
                value: u16::MAX as u64,
            })?;
            is_lit = true;
        }
    }

    let base_addr = ROM_BUS_BASE + 0x1000;
    let mut out = Vec::with_capacity(lit.len() + ctrl.len() + 24);
    out.extend_from_slice(&lit);
    while (out.len() & 3) != 0 {
        out.push(0);
    }
    let p1_addr = base_addr + out.len() as u32;
    out.extend_from_slice(&ctrl);
    while (out.len() & 3) != 0 {
        out.push(0);
    }
    out.extend_from_slice(&base_addr.to_le_bytes());
    out.extend_from_slice(&p1_addr.to_le_bytes());
    out.extend_from_slice(&ctrl_cnt.to_le_bytes());
    out.extend_from_slice(&(hw_count as u16).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_spd1_rle_mode0() {
        let mut raw = Vec::new();
        for i in 0..40u16 {
            raw.extend_from_slice(&i.to_le_bytes());
        }
        for _ in 0..300 {
            raw.extend_from_slice(&0x1234u16.to_le_bytes());
        }
        for i in 0..300u16 {
            raw.extend_from_slice(&(0x8000 | i).to_le_bytes());
        }
        let enc = encode_spd1_rle(&raw).unwrap();
        let dec = decode_spd1_rle(&enc, SPD1_RLE_MAX_OUTPUT).unwrap();
        assert_eq!(dec.bytes, raw);
        assert_eq!(dec.consumed, enc.len());
    }

    #[test]
    fn decode_in_rom_mode0() {
        let raw: Vec<u8> = (0..128u16).flat_map(|v| (v / 8).to_le_bytes()).collect();
        let enc = encode_spd1_rle(&raw).unwrap();
        let mut rom = vec![0u8; 0x1000];
        rom.extend_from_slice(&enc);
        let desc_off = 0x1000 + enc.len() - 16;
        let (dec, span) = decode_spd1_rle_in_rom(&rom, desc_off, SPD1_RLE_MAX_OUTPUT).unwrap();
        assert_eq!(dec, raw);
        assert_eq!(span.start, 0x1000);
        assert_eq!(span.end, 0x1000 + enc.len());
        assert_eq!(span.mode, 0);
    }
}
