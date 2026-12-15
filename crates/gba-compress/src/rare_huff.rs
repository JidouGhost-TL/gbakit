//! Rare GBA Static Huffman (`0x50`, `compress.rare-huff50`) and Adaptive Huffman
//! (`0x60`, `compress.rare-ahuff`) codecs.
//!
//! Recovered clean-room from Rare's GBA engine (e.g. *Donkey Kong Country 2*,
//! *Donkey Kong Country 3*, *Banjo-Pilot*):
//!
//! ## Rare Static Huffman (`0x50`)
//! - `+0x00`: `u8 0x50` tag + `u24 LE` exact uncompressed byte length (`> 0`).
//! - `+0x04`: Run-length-encoded 8-bit frequency table: one or more runs of
//!   `(start_sym: u8, end_sym: u8, weights[end_sym - start_sym + 1]: u8)` with
//!   `start_sym <= end_sym`, terminated by a `0x00` byte after the last run
//!   (`do { ... } while (next_start != 0)`), then advanced by 1+ bytes to 4-byte
//!   alignment (`do { pos += 1; } while ((pos & 3) != 0)`).
//! - Symbol `256` (`0x100`) is assigned weight `1` as the explicit EOF marker.
//! - Tree construction greedily merges the two smallest non-zero weight nodes
//!   (scanning `0..next_free` starting at `next_free = 257`), creating internal
//!   nodes with `(child0 = min1, child1 = min2)`.
//! - Bitstream: 32-bit little-endian words read LSB-first (`bit 0` -> `child0`,
//!   `bit 1` -> `child1`) until `0x100` (EOF).
//!
//! ## Rare Adaptive Huffman (`0x60`)
//! - `+0x00`: `u8 0x60` tag + `u24 LE` exact uncompressed byte length (`> 0`).
//! - `+0x04`: 32-bit little-endian LSB-first bitstream decoded with an adaptive
//!   Huffman tree initialized with 3 nodes:
//!   - node `0`: internal root (`weight = 2`, `parent = -1`, `left = 1`, `right = 2`)
//!   - node `1`: leaf `EOF` (`0x100`, `weight = 1`, `parent = 0`)
//!   - node `2`: leaf `NYT` (`0x101`, `weight = 1`, `parent = 0`)
//! - On `NYT` (`0x101`), 8 raw bits are read LSB-first from the bitstream and
//!   bit-reversed to form the new literal byte, which is inserted by splitting
//!   the NYT node.
//! - After each decoded byte, `update_model(sym)` increments weights up to the
//!   root while maintaining the descending-weight sibling property; when the
//!   root weight reaches `0x8000`, `rebuild_tree()` halves all leaf weights
//!   (`(w + 1) >> 1`) and reconstructs the tree in weight order.

#![forbid(unsafe_code)]

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

/// Tag byte for Rare Static Huffman (`compress.rare-huff50`).
pub const RARE_HUFF50_TAG: u8 = 0x50;

/// Tag byte for Rare Adaptive Huffman (`compress.rare-ahuff`).
pub const RARE_AHUFF_TAG: u8 = 0x60;

/// Header length in bytes (`tag: u8` + `unpacked_len: u24 LE`).
pub const RARE_HUFF_HEADER_LEN: usize = 4;

/// Default maximum decoded output length (256 KiB).
pub const RARE_HUFF_MAX_OUTPUT: usize = 256 * 1024;

/// Explicit EOF symbol shared by both Rare Huffman codecs.
const SYM_EOF: usize = 0x100;

/// Explicit NYT (Not Yet Transmitted) symbol for Rare Adaptive Huffman.
const SYM_NYT: usize = 0x101;

/// Leaf flag in the 16-bit `child_or_sym` field of Rare Adaptive Huffman nodes.
const LEAF_FLAG: u16 = 0x8000;

/// Weight threshold at which Rare Adaptive Huffman rescales and rebuilds the tree.
const REBUILD_WEIGHT: u32 = 0x8000;

/// Nibble bit-reversal lookup table matching Rare's ARM decoder at `0x080141c4`.
const REV4: [u8; 16] = [
    0x0, 0x8, 0x4, 0xC, 0x2, 0xA, 0x6, 0xE, 0x1, 0x9, 0x5, 0xD, 0x3, 0xB, 0x7, 0xF,
];

#[inline]
const fn rev8(b: u8) -> u8 {
    (REV4[(b & 0x0F) as usize] << 4) | REV4[(b >> 4) as usize]
}

/// Exact 16-byte ARM loop fingerprint for Rare Static Huffman (`0x50`).
pub const RARE_HUFF50_ARM_FINGERPRINT: [u8; 16] = [
    0x07, 0x80, 0xA0, 0xE1, 0xEC, 0xC0, 0xB0, 0xE1, 0x04, 0xA0, 0x9B, 0x44, 0xAA, 0xA0, 0xB0, 0xE1,
];

/// Exact 16-byte ARM loop fingerprint for Rare Adaptive Huffman (`0x60`).
pub const RARE_AHUFF_ARM_FINGERPRINT: [u8; 16] = [
    0x00, 0x30, 0xA0, 0xE3, 0x83, 0xE1, 0x89, 0xE0, 0xB6, 0x30, 0xDE, 0xE1, 0x02, 0x09, 0x13, 0xE3,
];

/// Decode a Rare Static Huffman (`0x50`) stream starting at `input[0]`.
pub fn decode_rare_huff50(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    if input.len() < RARE_HUFF_HEADER_LEN + 8 {
        return Err(Error::Truncated {
            offset: 0,
            needed: RARE_HUFF_HEADER_LEN + 8,
            available: input.len(),
        });
    }
    if input[0] != RARE_HUFF50_TAG {
        return Err(Error::InvalidField {
            what: "Rare Huff50 tag",
            value: u64::from(input[0]),
        });
    }
    let unpacked_len =
        usize::from(input[1]) | (usize::from(input[2]) << 8) | (usize::from(input[3]) << 16);
    if unpacked_len == 0 || unpacked_len > max_output {
        return Err(Error::InvalidField {
            what: "Rare Huff50 unpacked_len",
            value: unpacked_len as u64,
        });
    }

    let mut counts = [0u32; 514];
    let mut pos = RARE_HUFF_HEADER_LEN;
    let mut runs = 0usize;
    let mut nonzero_syms = 0usize;
    loop {
        if pos + 2 > input.len() {
            return Err(Error::Truncated {
            offset: 0,
                needed: pos + 2,
                available: input.len(),
            });
        }
        let start = usize::from(input[pos]);
        let end = usize::from(input[pos + 1]);
        pos += 2;
        if start > end {
            return Err(Error::InvalidField {
                what: "Rare Huff50 frequency run start > end",
                value: ((start as u64) << 8) | (end as u64),
            });
        }
        let span = end - start + 1;
        if pos + span >= input.len() {
            return Err(Error::Truncated {
            offset: 0,
                needed: pos + span + 1,
                available: input.len(),
            });
        }
        for slot in &mut counts[start..=end] {
            let w = u32::from(input[pos]);
            pos += 1;
            if w != 0 {
                if *slot == 0 {
                    nonzero_syms += 1;
                }
                *slot = w;
            }
        }
        runs += 1;
        if runs > 256 {
            return Err(Error::InvalidField {
                what: "Rare Huff50 excessive frequency runs",
                value: runs as u64,
            });
        }
        if input[pos] == 0 {
            break;
        }
    }

    if nonzero_syms == 0 {
        return Err(Error::InvalidField {
            what: "Rare Huff50 empty frequency table",
            value: 0,
        });
    }

    // Advance past the `0x00` terminator and pad to 4-byte alignment (matching `do { pos++; } while (pos & 3)`).
    pos += 1;
    while (pos & 3) != 0 {
        pos += 1;
    }
    if pos + 4 > input.len() {
        return Err(Error::Truncated {
            offset: 0,
            needed: pos + 4,
            available: input.len(),
        });
    }

    counts[SYM_EOF] = 1;
    counts[513] = 0xFFFF;
    let mut child0 = [0u16; 514];
    let mut child1 = [0u16; 514];
    let mut next_free = 257usize;

    loop {
        let mut min1 = 513usize;
        let mut min2 = 513usize;
        for (i, &c) in counts.iter().enumerate().take(next_free) {
            if c != 0 {
                if c < counts[min1] {
                    min2 = min1;
                    min1 = i;
                } else if c < counts[min2] {
                    min2 = i;
                }
            }
        }
        if min2 == 513 {
            break;
        }
        if next_free >= 513 {
            return Err(Error::InvalidField {
                what: "Rare Huff50 tree overflow",
                value: next_free as u64,
            });
        }
        counts[next_free] = counts[min1] + counts[min2];
        counts[min1] = 0;
        counts[min2] = 0;
        child0[next_free] = min1 as u16;
        child1[next_free] = min2 as u16;
        next_free += 1;
    }

    let root = (next_free - 1) as u16;
    let mut out = Vec::with_capacity(unpacked_len.min(65_536));
    let mut word = 0u32;
    let mut bits_left = 0u32;

    loop {
        let mut node = root;
        while usize::from(node) > SYM_EOF {
            if bits_left == 0 {
                if pos + 4 > input.len() {
                    return Err(Error::Truncated {
            offset: 0,
                        needed: pos + 4,
                        available: input.len(),
                    });
                }
                word = u32::from_le_bytes([
                    input[pos],
                    input[pos + 1],
                    input[pos + 2],
                    input[pos + 3],
                ]);
                pos += 4;
                bits_left = 32;
            }
            let bit = word & 1;
            word >>= 1;
            bits_left -= 1;
            node = if bit != 0 {
                child1[usize::from(node)]
            } else {
                child0[usize::from(node)]
            };
        }
        if usize::from(node) == SYM_EOF {
            break;
        }
        if out.len() >= unpacked_len {
            return Err(Error::InvalidField {
                what: "Rare Huff50 output overshoot",
                value: out.len() as u64,
            });
        }
        out.push(node as u8);
    }

    if out.len() != unpacked_len {
        return Err(Error::InvalidField {
            what: "Rare Huff50 decoded length mismatch",
            value: out.len() as u64,
        });
    }

    Ok(DecodeOutcome {
        bytes: out,
        consumed: pos,
    })
}

/// Encode `input` into a Rare Static Huffman (`0x50`) stream.
pub fn encode_rare_huff50(input: &[u8]) -> Result<Vec<u8>> {
    if input.is_empty() || input.len() > 0x00FF_FFFF {
        return Err(Error::InvalidField {
            what: "Rare Huff50 input length",
            value: input.len() as u64,
        });
    }

    let mut raw_freq = [0u32; 256];
    for &b in input {
        raw_freq[usize::from(b)] += 1;
    }
    let max_freq = raw_freq.iter().copied().max().unwrap_or(1);
    let mut scaled = [0u8; 256];
    for i in 0..256 {
        if raw_freq[i] > 0 {
            let s = ((u64::from(raw_freq[i]) * 255) / u64::from(max_freq)).max(1);
            scaled[i] = s.min(255) as u8;
        }
    }

    let mut out = Vec::with_capacity(input.len() + 64);
    let hdr = u32::from(RARE_HUFF50_TAG) | ((input.len() as u32) << 8);
    out.extend_from_slice(&hdr.to_le_bytes());

    // Emit contiguous non-zero runs of `(start, end, weights...)`.
    let mut i = 0usize;
    while i < 256 {
        if scaled[i] == 0 {
            i += 1;
            continue;
        }
        let start = i;
        while i + 1 < 256 && scaled[i + 1] != 0 {
            i += 1;
        }
        let end = i;
        out.push(start as u8);
        out.push(end as u8);
        out.extend_from_slice(&scaled[start..=end]);
        i += 1;
    }
    // Terminator `0x00` + pad to 4-byte alignment.
    out.push(0);
    while (out.len() & 3) != 0 {
        out.push(0);
    }

    // Build exact same tree as decoder to derive codes.
    let mut counts = [0u32; 514];
    for (sym, &w) in scaled.iter().enumerate() {
        counts[sym] = u32::from(w);
    }
    counts[SYM_EOF] = 1;
    counts[513] = 0xFFFF;
    let mut parent = [0u16; 514];
    let mut is_right = [false; 514];
    let mut next_free = 257usize;
    loop {
        let mut min1 = 513usize;
        let mut min2 = 513usize;
        for (idx, &c) in counts.iter().enumerate().take(next_free) {
            if c != 0 {
                if c < counts[min1] {
                    min2 = min1;
                    min1 = idx;
                } else if c < counts[min2] {
                    min2 = idx;
                }
            }
        }
        if min2 == 513 {
            break;
        }
        counts[next_free] = counts[min1] + counts[min2];
        counts[min1] = 0;
        counts[min2] = 0;
        parent[min1] = next_free as u16;
        is_right[min1] = false;
        parent[min2] = next_free as u16;
        is_right[min2] = true;
        next_free += 1;
    }
    let root = (next_free - 1) as u16;

    let mut word = 0u32;
    let mut bit_idx = 0u32;
    let mut path = Vec::with_capacity(64);
    let mut write_sym = |sym: usize, dst: &mut Vec<u8>| {
        path.clear();
        let mut cur = sym as u16;
        while cur != root {
            path.push(is_right[usize::from(cur)]);
            cur = parent[usize::from(cur)];
        }
        for &bit in path.iter().rev() {
            if bit {
                word |= 1u32 << bit_idx;
            }
            bit_idx += 1;
            if bit_idx == 32 {
                dst.extend_from_slice(&word.to_le_bytes());
                word = 0;
                bit_idx = 0;
            }
        }
    };

    for &b in input {
        write_sym(usize::from(b), &mut out);
    }
    write_sym(SYM_EOF, &mut out);
    if bit_idx > 0 {
        out.extend_from_slice(&word.to_le_bytes());
    }

    Ok(out)
}

/// Adaptive Huffman tree state matching Rare's `0x60` ARM implementation.
struct RareAhuffModel {
    weight: [u32; 515],
    parent: [i16; 515],
    child: [u16; 515],
    sym_to_node: [i16; 258],
    next_free: usize,
}

impl RareAhuffModel {
    fn new() -> Self {
        let mut m = Self {
            weight: [0; 515],
            parent: [-1; 515],
            child: [0; 515],
            sym_to_node: [-1; 258],
            next_free: 3,
        };
        m.weight[0] = 2;
        m.parent[0] = -1;
        m.child[0] = 1;

        m.weight[1] = 1;
        m.parent[1] = 0;
        m.child[1] = LEAF_FLAG | (SYM_EOF as u16);
        m.sym_to_node[SYM_EOF] = 1;

        m.weight[2] = 1;
        m.parent[2] = 0;
        m.child[2] = LEAF_FLAG | (SYM_NYT as u16);
        m.sym_to_node[SYM_NYT] = 2;
        m
    }

    fn swap_nodes(&mut self, i: usize, j: usize) {
        let ci = self.child[i];
        let cj = self.child[j];
        if (ci & LEAF_FLAG) != 0 {
            self.sym_to_node[usize::from(ci & 0x7FFF)] = j as i16;
        } else {
            let c = usize::from(ci);
            self.parent[c] = j as i16;
            self.parent[c + 1] = j as i16;
        }
        if (cj & LEAF_FLAG) != 0 {
            self.sym_to_node[usize::from(cj & 0x7FFF)] = i as i16;
        } else {
            let c = usize::from(cj);
            self.parent[c] = i as i16;
            self.parent[c + 1] = i as i16;
        }
        self.child[i] = cj;
        self.child[j] = ci;
        self.weight.swap(i, j);
    }

    fn rebuild_tree(&mut self) {
        let nf = self.next_free;
        let mut j = nf as isize - 1;
        for i in (0..nf).rev() {
            if (self.child[i] & LEAF_FLAG) != 0 {
                let ju = j as usize;
                self.weight[ju] = (self.weight[i] + 1) >> 1;
                self.child[ju] = self.child[i];
                j -= 1;
            }
        }
        let mut k = nf;
        while j >= 0 {
            k -= 2;
            let w = self.weight[k] + self.weight[k + 1];
            let ju = j as usize;
            let mut m = ju + 1;
            while m < nf && w < self.weight[m] {
                m += 1;
            }
            m -= 1;
            for p in ju..m {
                self.weight[p] = self.weight[p + 1];
                self.child[p] = self.child[p + 1];
            }
            self.weight[m] = w;
            self.child[m] = k as u16;
            j -= 1;
        }
        self.parent[0] = -1;
        for i in 0..nf {
            let c = self.child[i];
            if (c & LEAF_FLAG) != 0 {
                self.sym_to_node[usize::from(c & 0x7FFF)] = i as i16;
            } else {
                let cu = usize::from(c);
                self.parent[cu] = i as i16;
                self.parent[cu + 1] = i as i16;
            }
        }
    }

    fn add_new_symbol(&mut self, sym: usize) -> Result<()> {
        let r2 = self.next_free;
        if r2 + 2 > self.weight.len() {
            return Err(Error::InvalidField {
                what: "Rare Ahuff tree overflow",
                value: r2 as u64,
            });
        }
        self.next_free = r2 + 2;
        let r3 = r2 + 1;
        let r4 = r2 - 1;

        self.sym_to_node[sym] = r3 as i16;
        self.child[r3] = LEAF_FLAG | (sym as u16);
        self.parent[r3] = r4 as i16;
        self.weight[r3] = 0;

        self.weight[r2] = self.weight[r4];
        self.child[r2] = self.child[r4];
        self.parent[r2] = r4 as i16;

        self.child[r4] = r2 as u16;
        let moved_sym = usize::from(self.child[r2] & 0x7FFF);
        if moved_sym < self.sym_to_node.len() {
            self.sym_to_node[moved_sym] = r2 as i16;
        }
        Ok(())
    }

    fn update_model(&mut self, sym: usize) {
        if self.weight[0] >= REBUILD_WEIGHT {
            self.rebuild_tree();
        }
        let mut node = self.sym_to_node[sym];
        while node >= 0 {
            let nu = node as usize;
            self.weight[nu] += 1;
            let w = self.weight[nu];
            let mut r1 = nu as isize - 1;
            while r1 >= 0 && self.weight[r1 as usize] < w {
                r1 -= 1;
            }
            let target = (r1 + 1) as usize;
            if target != nu {
                self.swap_nodes(nu, target);
            }
            node = self.parent[target];
        }
    }
}

/// Decode a Rare Adaptive Huffman (`0x60`) stream starting at `input[0]`.
pub fn decode_rare_ahuff(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    if input.len() < RARE_HUFF_HEADER_LEN + 4 {
        return Err(Error::Truncated {
            offset: 0,
            needed: RARE_HUFF_HEADER_LEN + 4,
            available: input.len(),
        });
    }
    if input[0] != RARE_AHUFF_TAG {
        return Err(Error::InvalidField {
            what: "Rare Ahuff tag",
            value: u64::from(input[0]),
        });
    }
    let unpacked_len =
        usize::from(input[1]) | (usize::from(input[2]) << 8) | (usize::from(input[3]) << 16);
    if unpacked_len == 0 || unpacked_len > max_output {
        return Err(Error::InvalidField {
            what: "Rare Ahuff unpacked_len",
            value: unpacked_len as u64,
        });
    }
    // For any non-empty stream, the very first bit MUST be `1` (NYT), since bit `0` is EOF.
    if (input[4] & 1) == 0 {
        return Err(Error::InvalidField {
            what: "Rare Ahuff immediate EOF",
            value: u64::from(input[4]),
        });
    }

    let mut model = RareAhuffModel::new();
    let mut pos = RARE_HUFF_HEADER_LEN;
    let mut bit_pos = 0usize;
    let mut word = 0u32;
    let mut out = Vec::with_capacity(unpacked_len.min(65_536));

    loop {
        let mut node = 0usize;
        let sym = loop {
            let c = model.child[node];
            if (c & LEAF_FLAG) != 0 {
                break usize::from(c & 0x7FFF);
            }
            if (bit_pos & 31) == 0 {
                if pos + 4 > input.len() {
                    return Err(Error::Truncated {
            offset: 0,
                        needed: pos + 4,
                        available: input.len(),
                    });
                }
                word = u32::from_le_bytes([
                    input[pos],
                    input[pos + 1],
                    input[pos + 2],
                    input[pos + 3],
                ]);
                pos += 4;
            }
            bit_pos += 1;
            let bit = (word & 1) as usize;
            word >>= 1;
            node = usize::from(c) + bit;
        };

        if sym == SYM_EOF {
            break;
        }

        let byte_sym = if sym == SYM_NYT {
            let rem = bit_pos & 31;
            bit_pos += 8;
            if rem == 0 {
                if pos + 4 > input.len() {
                    return Err(Error::Truncated {
            offset: 0,
                        needed: pos + 4,
                        available: input.len(),
                    });
                }
                word = u32::from_le_bytes([
                    input[pos],
                    input[pos + 1],
                    input[pos + 2],
                    input[pos + 3],
                ]);
                pos += 4;
            }
            let raw = if rem <= 24 {
                let r = (word & 0xFF) as u8;
                word >>= 8;
                r
            } else {
                let lo = word & 0xFF;
                if pos + 4 > input.len() {
                    return Err(Error::Truncated {
            offset: 0,
                        needed: pos + 4,
                        available: input.len(),
                    });
                }
                word = u32::from_le_bytes([
                    input[pos],
                    input[pos + 1],
                    input[pos + 2],
                    input[pos + 3],
                ]);
                pos += 4;
                let shift = 32 - rem;
                let r = ((lo | (word << shift)) & 0xFF) as u8;
                word >>= 8 - shift;
                r
            };
            let decoded = usize::from(rev8(raw));
            if model.sym_to_node[decoded] >= 0 {
                return Err(Error::InvalidField {
                    what: "Rare Ahuff duplicate NYT symbol",
                    value: decoded as u64,
                });
            }
            model.add_new_symbol(decoded)?;
            decoded
        } else {
            sym
        };

        if out.len() >= unpacked_len {
            return Err(Error::InvalidField {
                what: "Rare Ahuff output overshoot",
                value: out.len() as u64,
            });
        }
        out.push(byte_sym as u8);
        model.update_model(byte_sym);
    }

    if out.len() != unpacked_len {
        return Err(Error::InvalidField {
            what: "Rare Ahuff decoded length mismatch",
            value: out.len() as u64,
        });
    }

    Ok(DecodeOutcome {
        bytes: out,
        consumed: pos,
    })
}

/// Encode `input` into a Rare Adaptive Huffman (`0x60`) stream.
pub fn encode_rare_ahuff(input: &[u8]) -> Result<Vec<u8>> {
    if input.is_empty() || input.len() > 0x00FF_FFFF {
        return Err(Error::InvalidField {
            what: "Rare Ahuff input length",
            value: input.len() as u64,
        });
    }

    let mut out = Vec::with_capacity(input.len() + 32);
    let hdr = u32::from(RARE_AHUFF_TAG) | ((input.len() as u32) << 8);
    out.extend_from_slice(&hdr.to_le_bytes());

    let mut model = RareAhuffModel::new();
    let mut word = 0u32;
    let mut bit_idx = 0u32;
    let mut path = Vec::with_capacity(64);

    let mut push_bit = |bit: bool, dst: &mut Vec<u8>| {
        if bit {
            word |= 1u32 << bit_idx;
        }
        bit_idx += 1;
        if bit_idx == 32 {
            dst.extend_from_slice(&word.to_le_bytes());
            word = 0;
            bit_idx = 0;
        }
    };

    let emit_node_path = |m: &RareAhuffModel, node_idx: usize, p: &mut Vec<bool>| {
        p.clear();
        let mut cur = node_idx;
        while cur != 0 {
            let par = m.parent[cur] as usize;
            let left = usize::from(m.child[par]);
            p.push(cur != left);
            cur = par;
        }
    };

    for &b in input {
        let sym = usize::from(b);
        let existing = model.sym_to_node[sym];
        if existing >= 0 {
            emit_node_path(&model, existing as usize, &mut path);
            for &bit in path.iter().rev() {
                push_bit(bit, &mut out);
            }
        } else {
            let nyt_node = model.sym_to_node[SYM_NYT] as usize;
            emit_node_path(&model, nyt_node, &mut path);
            for &bit in path.iter().rev() {
                push_bit(bit, &mut out);
            }
            let raw = rev8(b);
            for shift in 0..8 {
                push_bit(((raw >> shift) & 1) != 0, &mut out);
            }
            model.add_new_symbol(sym)?;
        }
        model.update_model(sym);
    }

    let eof_node = model.sym_to_node[SYM_EOF] as usize;
    emit_node_path(&model, eof_node, &mut path);
    for &bit in path.iter().rev() {
        push_bit(bit, &mut out);
    }
    if bit_idx > 0 {
        out.extend_from_slice(&word.to_le_bytes());
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rare_huff50_roundtrip_short_and_long() {
        let mut payload = Vec::new();
        for i in 0..600usize {
            payload.push(((i * 7 + (i / 13)) & 0x3F) as u8);
        }
        let enc = encode_rare_huff50(&payload).expect("encode huff50");
        assert_eq!(enc[0], RARE_HUFF50_TAG);
        let dec = decode_rare_huff50(&enc, RARE_HUFF_MAX_OUTPUT).expect("decode huff50");
        assert_eq!(dec.bytes, payload);
        assert_eq!(dec.consumed, enc.len());
    }

    #[test]
    fn rare_ahuff_roundtrip_and_rebuild_trigger() {
        // 40,000 bytes exercises `rebuild_tree()` at root weight 0x8000.
        let mut payload = Vec::with_capacity(40_000);
        for i in 0..40_000usize {
            let b = if i % 5 == 0 {
                (i & 0xFF) as u8
            } else {
                ((i / 3) & 0x0F) as u8
            };
            payload.push(b);
        }
        let enc = encode_rare_ahuff(&payload).expect("encode ahuff");
        assert_eq!(enc[0], RARE_AHUFF_TAG);
        let dec = decode_rare_ahuff(&enc, RARE_HUFF_MAX_OUTPUT).expect("decode ahuff");
        assert_eq!(dec.bytes, payload);
        assert_eq!(dec.consumed, enc.len());
    }
}
