//! Bridge between [`SaveDefinition`] and `formatkit-schema` (`formatkit.schema/1`).
//!
//! Provides:
//! - [`GbaDigestProvider`]: [`formatkit_core::DigestProvider`] implementing all
//!   GBA-specific checksum algorithms and masked-exclusion variants under the
//!   `gba.*` digest namespace.
//! - [`GbaSchemaHooks`]: [`formatkit_schema::SchemaHooks`] combining
//!   [`GbaDigestProvider`] with reversible GBA save transform hooks
//!   (`"gba.xor_key_mask_from_offset"` and `"gba.dynamic_byte_rotate"`).
//! - [`SaveDefinition::to_schema_doc`]: high-fidelity conversion of any validated
//!   [`SaveDefinition`] into a [`formatkit_schema::SchemaDoc`] (note: `formatkit.schema/1`
//!   IR omits `Bitmask` mask bits and `AsciiCharset` constraints).
//! - [`verify_save_via_schema`], [`decode_save_via_schema`], and
//!   [`patch_save_via_schema`]: convenience wrappers executing `formatkit-schema`
//!   with [`GbaSchemaHooks`].

use std::collections::{BTreeMap, HashMap};

use formatkit_core::{DigestProvider, Endian, Error, Result};
use formatkit_schema::{
    self, BodySpec, Bounds, ByteRange, ChecksumAlgorithm as SchemaChecksumAlgorithm,
    ChecksumSpec as SchemaChecksumSpec, CoverageMode, DecodedDoc,
    FieldCondition as SchemaFieldCondition, FieldEdit, FieldSpec as SchemaFieldSpec,
    FieldType as SchemaFieldType, FieldUiMeta, GuardSpec, ScalarWidth, SchemaDoc, SchemaError,
    SchemaHooks, SchemaMetadata, SlotSpec, TextEncoding, TransformSpec, Value as SchemaValue,
    VerificationReport as SchemaVerificationReport,
};

use crate::{
    ChecksumAlgorithm, ChecksumSpec, ConditionOp, FieldConfidence, FieldConstraint, FieldSpec,
    FieldType, SaveDefinition, SaveTransform,
};

/// Transform hook name matching [`SaveTransform::XorKeyMask`].
pub const TRANSFORM_XOR_KEY_MASK: &str = "gba.xor_key_mask_from_offset";

/// Transform hook name matching [`SaveTransform::DynamicRotate`].
pub const TRANSFORM_DYNAMIC_ROTATE: &str = "gba.dynamic_byte_rotate";

/// Validator hook name rejecting blank all-`0x00` or all-`0xFF` save images.
pub const VALIDATOR_NON_BLANK: &str = "gba.non_blank";

/// Canonical lowercase identifier for every [`ChecksumAlgorithm`] variant.
pub const fn checksum_algorithm_name(algo: ChecksumAlgorithm) -> &'static str {
    match algo {
        ChecksumAlgorithm::Sum8 => "sum8",
        ChecksumAlgorithm::Sum8Inv => "sum8_inv",
        ChecksumAlgorithm::Sum8Neg => "sum8_neg",
        ChecksumAlgorithm::Sum16Le => "sum16_le",
        ChecksumAlgorithm::Sum16Be => "sum16_be",
        ChecksumAlgorithm::Sum16LeInv => "sum16_le_inv",
        ChecksumAlgorithm::Sum16LeWords => "sum16_le_words",
        ChecksumAlgorithm::Sum16BeWords => "sum16_be_words",
        ChecksumAlgorithm::Sum16LeNeg => "sum16_le_neg",
        ChecksumAlgorithm::Sum16BeNeg => "sum16_be_neg",
        ChecksumAlgorithm::Sum16BeInv => "sum16_be_inv",
        ChecksumAlgorithm::Sum32Le => "sum32_le",
        ChecksumAlgorithm::Sum32Be => "sum32_be",
        ChecksumAlgorithm::Sum32LeWords => "sum32_le_words",
        ChecksumAlgorithm::Sum32LeNeg => "sum32_le_neg",
        ChecksumAlgorithm::Xor8 => "xor8",
        ChecksumAlgorithm::Xor16Le => "xor16_le",
        ChecksumAlgorithm::Xor32Le => "xor32_le",
        ChecksumAlgorithm::SumXor16Le => "sum_xor16_le",
        ChecksumAlgorithm::Rol32AddLe => "rol32_add_le",
        ChecksumAlgorithm::Crc16Arc => "crc16_arc",
        ChecksumAlgorithm::Crc16Kermit => "crc16_kermit",
        ChecksumAlgorithm::Crc16X25 => "crc16_x25",
        ChecksumAlgorithm::Crc16Buypass => "crc16_buypass",
        ChecksumAlgorithm::Crc16Xmodem => "crc16_xmodem",
        ChecksumAlgorithm::Crc16NesGba => "crc16_nes_gba",
        ChecksumAlgorithm::Crc16NesGbaV1 => "crc16_nes_gba_v1",
        ChecksumAlgorithm::Sum16OnesCompLe => "sum16_ones_comp_le",
        ChecksumAlgorithm::Crc16XmodemSwap16 => "crc16_xmodem_swap16",
        ChecksumAlgorithm::Crc32Ieee => "crc32_ieee",
        ChecksumAlgorithm::Sum32LeStride4Bytes => "sum32_le_stride4_bytes",
        ChecksumAlgorithm::Sum32LeOfU16Le => "sum32_le_of_u16_le",
        ChecksumAlgorithm::Sum16LeWordsMask15 => "sum16_le_words_mask15",
        ChecksumAlgorithm::Sum16Xor16Le => "sum16_xor16_le",
        ChecksumAlgorithm::Sum8PosXor => "sum8_pos_xor",
        ChecksumAlgorithm::Fletcher32Inc1Le => "fletcher32_inc1_le",
        ChecksumAlgorithm::Sum8DescWeightedBytes => "sum8_desc_weighted_bytes",
        ChecksumAlgorithm::Sum16DescWeightedBytes => "sum16_desc_weighted_bytes",
        ChecksumAlgorithm::Sum16OddWordDoubled => "sum16_odd_word_doubled",
        ChecksumAlgorithm::Sum8Stride16 => "sum8_stride16",
        ChecksumAlgorithm::WeightedSum32LeWords => "weighted_sum32_le_words",
        ChecksumAlgorithm::Crc32Bzip2 => "crc32_bzip2",
        ChecksumAlgorithm::Crc16MsbA001 => "crc16_msb_a001",
        ChecksumAlgorithm::Crc32IeeeSwap16 => "crc32_ieee_swap16",
        ChecksumAlgorithm::Adler32Le => "adler32_le",
        ChecksumAlgorithm::Sum16LeHeader8U8Body => "sum16_le_header8_u8_body",
        ChecksumAlgorithm::Sum32LeXorKey => "sum32_le_xor_key",
        ChecksumAlgorithm::Crc16CcittNoFeedbackInv => "crc16_ccitt_no_feedback_inv",
        ChecksumAlgorithm::Rol3Xor32Le => "rol3_xor32_le",
        ChecksumAlgorithm::OptionsXorByte8 => "options_xor_byte8",
        ChecksumAlgorithm::CountNonZeroU32Le => "count_nonzero_u32_le",
        ChecksumAlgorithm::Sum16LeShiftMod4 => "sum16_le_shift_mod4",
        ChecksumAlgorithm::Xor8DescRolMod8 => "xor8_desc_rol_mod8",
        ChecksumAlgorithm::Crc32Msb488781edSwap16 => "crc32_msb_488781ed_swap16",
        ChecksumAlgorithm::Sum16LeWordsInvStep => "sum16_le_words_inv_step",
    }
}

/// Look up a [`ChecksumAlgorithm`] from its canonical snake_case identifier.
pub fn checksum_algorithm_from_name(name: &str) -> Option<ChecksumAlgorithm> {
    Some(match name {
        "sum8" => ChecksumAlgorithm::Sum8,
        "sum8_inv" => ChecksumAlgorithm::Sum8Inv,
        "sum8_neg" => ChecksumAlgorithm::Sum8Neg,
        "sum16_le" => ChecksumAlgorithm::Sum16Le,
        "sum16_be" => ChecksumAlgorithm::Sum16Be,
        "sum16_le_inv" => ChecksumAlgorithm::Sum16LeInv,
        "sum16_le_words" => ChecksumAlgorithm::Sum16LeWords,
        "sum16_be_words" => ChecksumAlgorithm::Sum16BeWords,
        "sum16_le_neg" => ChecksumAlgorithm::Sum16LeNeg,
        "sum16_be_neg" => ChecksumAlgorithm::Sum16BeNeg,
        "sum16_be_inv" => ChecksumAlgorithm::Sum16BeInv,
        "sum32_le" => ChecksumAlgorithm::Sum32Le,
        "sum32_be" => ChecksumAlgorithm::Sum32Be,
        "sum32_le_words" => ChecksumAlgorithm::Sum32LeWords,
        "sum32_le_neg" => ChecksumAlgorithm::Sum32LeNeg,
        "xor8" => ChecksumAlgorithm::Xor8,
        "xor16_le" => ChecksumAlgorithm::Xor16Le,
        "xor32_le" => ChecksumAlgorithm::Xor32Le,
        "sum_xor16_le" => ChecksumAlgorithm::SumXor16Le,
        "rol32_add_le" => ChecksumAlgorithm::Rol32AddLe,
        "crc16_arc" => ChecksumAlgorithm::Crc16Arc,
        "crc16_kermit" => ChecksumAlgorithm::Crc16Kermit,
        "crc16_x25" => ChecksumAlgorithm::Crc16X25,
        "crc16_buypass" => ChecksumAlgorithm::Crc16Buypass,
        "crc16_xmodem" => ChecksumAlgorithm::Crc16Xmodem,
        "crc16_nes_gba" => ChecksumAlgorithm::Crc16NesGba,
        "crc16_nes_gba_v1" => ChecksumAlgorithm::Crc16NesGbaV1,
        "sum16_ones_comp_le" => ChecksumAlgorithm::Sum16OnesCompLe,
        "crc16_xmodem_swap16" => ChecksumAlgorithm::Crc16XmodemSwap16,
        "crc32_ieee" => ChecksumAlgorithm::Crc32Ieee,
        "sum32_le_stride4_bytes" => ChecksumAlgorithm::Sum32LeStride4Bytes,
        "sum32_le_of_u16_le" => ChecksumAlgorithm::Sum32LeOfU16Le,
        "sum16_le_words_mask15" => ChecksumAlgorithm::Sum16LeWordsMask15,
        "sum16_xor16_le" => ChecksumAlgorithm::Sum16Xor16Le,
        "sum8_pos_xor" => ChecksumAlgorithm::Sum8PosXor,
        "fletcher32_inc1_le" => ChecksumAlgorithm::Fletcher32Inc1Le,
        "sum8_desc_weighted_bytes" => ChecksumAlgorithm::Sum8DescWeightedBytes,
        "sum16_desc_weighted_bytes" => ChecksumAlgorithm::Sum16DescWeightedBytes,
        "sum16_odd_word_doubled" => ChecksumAlgorithm::Sum16OddWordDoubled,
        "sum8_stride16" => ChecksumAlgorithm::Sum8Stride16,
        "weighted_sum32_le_words" => ChecksumAlgorithm::WeightedSum32LeWords,
        "crc32_bzip2" => ChecksumAlgorithm::Crc32Bzip2,
        "crc16_msb_a001" => ChecksumAlgorithm::Crc16MsbA001,
        "crc32_ieee_swap16" => ChecksumAlgorithm::Crc32IeeeSwap16,
        "adler32_le" => ChecksumAlgorithm::Adler32Le,
        "sum16_le_header8_u8_body" => ChecksumAlgorithm::Sum16LeHeader8U8Body,
        "sum32_le_xor_key" => ChecksumAlgorithm::Sum32LeXorKey,
        "crc16_ccitt_no_feedback_inv" => ChecksumAlgorithm::Crc16CcittNoFeedbackInv,
        "rol3_xor32_le" => ChecksumAlgorithm::Rol3Xor32Le,
        "options_xor_byte8" => ChecksumAlgorithm::OptionsXorByte8,
        "count_nonzero_u32_le" | "count_non_zero_u32_le" => ChecksumAlgorithm::CountNonZeroU32Le,
        "sum16_le_shift_mod4" => ChecksumAlgorithm::Sum16LeShiftMod4,
        "xor8_desc_rol_mod8" => ChecksumAlgorithm::Xor8DescRolMod8,
        "crc32_msb_488781ed_swap16" | "crc32_msb488781ed_swap16" => {
            ChecksumAlgorithm::Crc32Msb488781edSwap16
        }
        "sum16_le_words_inv_step" => ChecksumAlgorithm::Sum16LeWordsInvStep,
        _ => return None,
    })
}

/// [`DigestProvider`] implementing all GBA save checksum algorithms under the
/// `gba.<algorithm>[?seed=..&xor_out=..&zero=s..e,...]` identifier scheme.
#[derive(Debug, Default, Clone, Copy)]
pub struct GbaDigestProvider;

impl GbaDigestProvider {
    fn compute_digest(
        algorithm: &str,
        key: Option<&[u8]>,
        data: &[u8],
    ) -> Result<Vec<u8>> {
        let rest = algorithm.strip_prefix("gba.").ok_or_else(|| {
            Error::Unsupported(format!("unsupported GBA digest algorithm `{algorithm}`"))
        })?;
        let (algo_name, query) = match rest.split_once('?') {
            Some((name, q)) => (name, Some(q)),
            None => (rest, None),
        };
        let algo = checksum_algorithm_from_name(algo_name).ok_or_else(|| {
            Error::Unsupported(format!("unknown GBA checksum algorithm `{algo_name}`"))
        })?;

        let mut seed: Option<u32> = None;
        let mut xor_out: Option<u32> = None;
        let mut zero_ranges: Vec<(usize, usize)> = Vec::new();
        let mut gap_ranges: Vec<(usize, usize)> = Vec::new();

        if let Some(q) = query {
            for pair in q.split('&').filter(|p| !p.is_empty()) {
                let (k, v) = pair.split_once('=').ok_or_else(|| {
                    Error::Malformed(format!("malformed GBA digest parameter `{pair}`"))
                })?;
                match k {
                    "seed" => {
                        if seed.is_some() {
                            return Err(Error::Malformed(
                                "duplicate GBA digest parameter `seed`".into(),
                            ));
                        }
                        seed = Some(parse_u32_param(v, "seed")?);
                    }
                    "xor_out" => {
                        if xor_out.is_some() {
                            return Err(Error::Malformed(
                                "duplicate GBA digest parameter `xor_out`".into(),
                            ));
                        }
                        xor_out = Some(parse_u32_param(v, "xor_out")?);
                    }
                    "zero" => {
                        if v.is_empty() {
                            return Err(Error::Malformed(
                                "empty GBA digest `zero` parameter".into(),
                            ));
                        }
                        for span in v.split(',') {
                            if span.is_empty() {
                                return Err(Error::Malformed(format!(
                                    "empty zero range segment in `{v}`"
                                )));
                            }
                            let (s_str, e_str) = span.split_once("..").ok_or_else(|| {
                                Error::Malformed(format!("malformed zero range `{span}`"))
                            })?;
                            let start = s_str.parse::<usize>().map_err(|_| {
                                Error::Malformed(format!("invalid zero range start `{s_str}`"))
                            })?;
                            let end = e_str.parse::<usize>().map_err(|_| {
                                Error::Malformed(format!("invalid zero range end `{e_str}`"))
                            })?;
                            if start > end || end > data.len() {
                                return Err(Error::InvalidField {
                                    what: "digest_zero_range",
                                    value: end as u64,
                                });
                            }
                            zero_ranges.push((start, end));
                        }
                    }
                    "gap" => {
                        if v.is_empty() {
                            return Err(Error::Malformed(
                                "empty GBA digest `gap` parameter".into(),
                            ));
                        }
                        for span in v.split(',') {
                            if span.is_empty() {
                                return Err(Error::Malformed(format!(
                                    "empty gap range segment in `{v}`"
                                )));
                            }
                            let (s_str, e_str) = span.split_once("..").ok_or_else(|| {
                                Error::Malformed(format!("malformed gap range `{span}`"))
                            })?;
                            let start = s_str.parse::<usize>().map_err(|_| {
                                Error::Malformed(format!("invalid gap range start `{s_str}`"))
                            })?;
                            let end = e_str.parse::<usize>().map_err(|_| {
                                Error::Malformed(format!("invalid gap range end `{e_str}`"))
                            })?;
                            if start >= end {
                                return Err(Error::InvalidField {
                                    what: "digest_gap_range",
                                    value: end as u64,
                                });
                            }
                            gap_ranges.push((start, end));
                        }
                    }
                    other => {
                        return Err(Error::Malformed(format!(
                            "unknown GBA digest parameter `{other}`"
                        )));
                    }
                }
            }
        }

        let value = if gap_ranges.is_empty() && zero_ranges.is_empty() {
            algo.compute_with_key(data, seed, xor_out, key)
        } else if !gap_ranges.is_empty() {
            gap_ranges.sort_unstable();
            let mut total_gap = 0usize;
            let mut prev_end = 0usize;
            for &(gs, ge) in &gap_ranges {
                if gs < prev_end {
                    return Err(Error::Malformed(
                        "overlapping GBA digest `gap` ranges".into(),
                    ));
                }
                total_gap = total_gap
                    .checked_add(ge - gs)
                    .ok_or(Error::InvalidField {
                        what: "digest_gap_len",
                        value: ge as u64,
                    })?;
                prev_end = ge;
            }
            let full_len = data
                .len()
                .checked_add(total_gap)
                .ok_or(Error::InvalidField {
                    what: "digest_gap_total_len",
                    value: total_gap as u64,
                })?;
            if full_len > crate::MAX_SAVE_SIZE || prev_end > full_len {
                return Err(Error::InvalidField {
                    what: "digest_gap_range",
                    value: prev_end as u64,
                });
            }
            let mut full = vec![0u8; full_len];
            let mut src_pos = 0usize;
            let mut dst_pos = 0usize;
            for &(gs, ge) in &gap_ranges {
                let copy_len = gs - dst_pos;
                full[dst_pos..gs].copy_from_slice(&data[src_pos..src_pos + copy_len]);
                src_pos += copy_len;
                dst_pos = ge;
            }
            let tail_len = full_len - dst_pos;
            full[dst_pos..full_len].copy_from_slice(&data[src_pos..src_pos + tail_len]);
            for (s, e) in zero_ranges {
                if e > full.len() {
                    return Err(Error::InvalidField {
                        what: "digest_zero_range",
                        value: e as u64,
                    });
                }
                full[s..e].fill(0);
            }
            algo.compute_with_key(&full, seed, xor_out, key)
        } else {
            let mut masked = data.to_vec();
            for (s, e) in zero_ranges {
                masked[s..e].fill(0);
            }
            algo.compute_with_key(&masked, seed, xor_out, key)
        };

        let mut out = vec![0u8; algo.width()];
        algo.write_stored(&mut out, 0, value)?;
        Ok(out)
    }
}

impl DigestProvider for GbaDigestProvider {
    fn digest(&self, algorithm: &str, data: &[u8]) -> Result<Vec<u8>> {
        Self::compute_digest(algorithm, None, data)
    }

    fn keyed_digest(&self, algorithm: &str, key: &[u8], data: &[u8]) -> Result<Vec<u8>> {
        Self::compute_digest(algorithm, Some(key), data)
    }
}

/// [`SchemaHooks`] implementation for GBA save schemas.
///
/// Supplies [`GbaDigestProvider`] plus the reversible GBA save transform hooks:
/// - [`TRANSFORM_XOR_KEY_MASK`] (`"gba.xor_key_mask_from_offset"`)
/// - [`TRANSFORM_DYNAMIC_ROTATE`] (`"gba.dynamic_byte_rotate"`)
#[derive(Debug, Default, Clone, Copy)]
pub struct GbaSchemaHooks {
    digest: GbaDigestProvider,
}

impl GbaSchemaHooks {
    /// Create a new [`GbaSchemaHooks`] instance.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            digest: GbaDigestProvider,
        }
    }
}

fn parse_u32_param(raw: &str, name: &str) -> Result<u32> {
    let parsed = if let Some(hex) = raw.strip_prefix("0x").or_else(|| raw.strip_prefix("0X")) {
        u32::from_str_radix(hex, 16)
    } else {
        raw.parse::<u32>()
    };
    parsed.map_err(|_| Error::Malformed(format!("invalid u32 parameter `{name}` = `{raw}`")))
}

fn parse_usize_hook_param(
    hook: &str,
    params: &BTreeMap<String, String>,
    key: &str,
) -> std::result::Result<usize, SchemaError> {
    let raw = params.get(key).ok_or_else(|| SchemaError::HookFailed {
        kind: "transform",
        name: hook.to_owned(),
        detail: format!("missing required parameter `{key}`"),
    })?;
    let parsed = if let Some(hex) = raw.strip_prefix("0x").or_else(|| raw.strip_prefix("0X")) {
        usize::from_str_radix(hex, 16)
    } else {
        raw.parse::<usize>()
    };
    parsed.map_err(|_| SchemaError::HookFailed {
        kind: "transform",
        name: hook.to_owned(),
        detail: format!("invalid usize parameter `{key}` = `{raw}`"),
    })
}

fn parse_u32_hook_param(
    hook: &str,
    params: &BTreeMap<String, String>,
    key: &str,
) -> std::result::Result<u32, SchemaError> {
    let raw = params.get(key).ok_or_else(|| SchemaError::HookFailed {
        kind: "transform",
        name: hook.to_owned(),
        detail: format!("missing required parameter `{key}`"),
    })?;
    parse_u32_param(raw, key).map_err(|e| SchemaError::HookFailed {
        kind: "transform",
        name: hook.to_owned(),
        detail: e.to_string(),
    })
}

fn parse_bool_hook_param(
    hook: &str,
    params: &BTreeMap<String, String>,
    key: &str,
    default: bool,
) -> std::result::Result<bool, SchemaError> {
    let Some(raw) = params.get(key) else {
        return Ok(default);
    };
    match raw.as_str() {
        "true" | "1" => Ok(true),
        "false" | "0" => Ok(false),
        _ => Err(SchemaError::HookFailed {
            kind: "transform",
            name: hook.to_owned(),
            detail: format!("invalid bool parameter `{key}` = `{raw}`"),
        }),
    }
}

fn parse_and_validate_xor_key_mask(
    params: &BTreeMap<String, String>,
    buf_len: usize,
) -> std::result::Result<SaveTransform, SchemaError> {
    let hook = TRANSFORM_XOR_KEY_MASK;
    let key_offset = parse_usize_hook_param(hook, params, "key_offset")?;
    let key_width = parse_usize_hook_param(hook, params, "key_width")?;
    let range_start = parse_usize_hook_param(hook, params, "range_start")?;
    let range_end = parse_usize_hook_param(hook, params, "range_end")?;
    let skip_key = parse_bool_hook_param(hook, params, "skip_key", false)?;

    if key_width == 0 {
        return Err(SchemaError::HookFailed {
            kind: "transform",
            name: hook.to_owned(),
            detail: "key_width must be non-zero".into(),
        });
    }
    let key_end = key_offset
        .checked_add(key_width)
        .ok_or_else(|| SchemaError::HookFailed {
            kind: "transform",
            name: hook.to_owned(),
            detail: "key_offset + key_width overflow".into(),
        })?;
    if key_end > buf_len {
        return Err(SchemaError::HookFailed {
            kind: "transform",
            name: hook.to_owned(),
            detail: format!("key range {key_offset}..{key_end} exceeds buffer length {buf_len}"),
        });
    }
    if range_start >= range_end || range_end > buf_len {
        return Err(SchemaError::HookFailed {
            kind: "transform",
            name: hook.to_owned(),
            detail: format!(
                "transform range {range_start}..{range_end} must be non-empty and within {buf_len}"
            ),
        });
    }
    if !skip_key && key_offset < range_end && key_end > range_start {
        return Err(SchemaError::HookFailed {
            kind: "transform",
            name: hook.to_owned(),
            detail: "non-invertible xor_key_mask: skip_key=false with key range overlapping masked range"
                .into(),
        });
    }
    Ok(SaveTransform::XorKeyMask {
        key_offset,
        key_width,
        range_start,
        range_end,
        skip_key,
    })
}

fn parse_and_validate_dynamic_rotate(
    params: &BTreeMap<String, String>,
    buf_len: usize,
) -> std::result::Result<SaveTransform, SchemaError> {
    let hook = TRANSFORM_DYNAMIC_ROTATE;
    let shift_offset = parse_usize_hook_param(hook, params, "shift_offset")?;
    let shift_mask = parse_u32_hook_param(hook, params, "shift_mask")?;
    let range_start = parse_usize_hook_param(hook, params, "range_start")?;
    let range_end = parse_usize_hook_param(hook, params, "range_end")?;

    let shift_end = shift_offset
        .checked_add(4)
        .ok_or_else(|| SchemaError::HookFailed {
            kind: "transform",
            name: hook.to_owned(),
            detail: "shift_offset + 4 overflow".into(),
        })?;
    if shift_end > buf_len {
        return Err(SchemaError::HookFailed {
            kind: "transform",
            name: hook.to_owned(),
            detail: format!(
                "shift range {shift_offset}..{shift_end} exceeds buffer length {buf_len}"
            ),
        });
    }
    if range_start >= range_end || range_end > buf_len {
        return Err(SchemaError::HookFailed {
            kind: "transform",
            name: hook.to_owned(),
            detail: format!(
                "transform range {range_start}..{range_end} must be non-empty and within {buf_len}"
            ),
        });
    }
    if shift_offset < range_end && shift_end > range_start {
        return Err(SchemaError::HookFailed {
            kind: "transform",
            name: hook.to_owned(),
            detail: "non-invertible dynamic_rotate: shift word overlaps rotated range".into(),
        });
    }
    Ok(SaveTransform::DynamicRotate {
        shift_offset,
        shift_mask,
        range_start,
        range_end,
    })
}

impl SchemaHooks for GbaSchemaHooks {
    fn digest_provider(&self) -> Option<&dyn DigestProvider> {
        Some(&self.digest)
    }

    fn transform_forward(
        &self,
        name: &str,
        bytes: &[u8],
        params: &BTreeMap<String, String>,
    ) -> std::result::Result<Vec<u8>, SchemaError> {
        let transform = match name {
            TRANSFORM_XOR_KEY_MASK => parse_and_validate_xor_key_mask(params, bytes.len())?,
            TRANSFORM_DYNAMIC_ROTATE => parse_and_validate_dynamic_rotate(params, bytes.len())?,
            _ => {
                return Err(SchemaError::HookMissing {
                    kind: "transform",
                    name: name.to_owned(),
                });
            }
        };
        let mut out = bytes.to_vec();
        transform.decode(&mut out);
        Ok(out)
    }

    fn transform_reverse(
        &self,
        name: &str,
        bytes: &[u8],
        params: &BTreeMap<String, String>,
    ) -> std::result::Result<Vec<u8>, SchemaError> {
        let transform = match name {
            TRANSFORM_XOR_KEY_MASK => parse_and_validate_xor_key_mask(params, bytes.len())?,
            TRANSFORM_DYNAMIC_ROTATE => parse_and_validate_dynamic_rotate(params, bytes.len())?,
            _ => {
                return Err(SchemaError::HookMissing {
                    kind: "transform",
                    name: name.to_owned(),
                });
            }
        };
        let mut out = bytes.to_vec();
        transform.encode(&mut out);
        Ok(out)
    }

    fn validate(&self, name: &str, doc: &DecodedDoc) -> std::result::Result<(), SchemaError> {
        if name != VALIDATOR_NON_BLANK {
            return Err(SchemaError::HookMissing {
                kind: "validator",
                name: name.to_owned(),
            });
        }

        fn scan_val(v: &SchemaValue, has_non_zero: &mut bool, has_non_ff: &mut bool) {
            match v {
                SchemaValue::UInt(u) => {
                    if *u != 0 {
                        *has_non_zero = true;
                    }
                    if !matches!(*u, 0xFF | 0xFFFF | 0xFFFF_FFFF | u64::MAX) {
                        *has_non_ff = true;
                    }
                }
                SchemaValue::Int(i) => {
                    if *i != 0 {
                        *has_non_zero = true;
                    }
                    if *i != -1 {
                        *has_non_ff = true;
                    }
                }
                SchemaValue::Bytes(bs) => {
                    for &b in bs {
                        if b != 0 {
                            *has_non_zero = true;
                        }
                        if b != 0xFF {
                            *has_non_ff = true;
                        }
                    }
                }
                SchemaValue::String(s) => {
                    if s.chars().any(|c| c != '\0') {
                        *has_non_zero = true;
                    }
                    if s.chars().any(|c| c != '\0' && c != '\u{FFFD}') {
                        *has_non_ff = true;
                    }
                }
                SchemaValue::Array(arr) => {
                    for item in arr {
                        scan_val(item, has_non_zero, has_non_ff);
                    }
                }
                SchemaValue::Object(map) => {
                    for item in map.values() {
                        scan_val(item, has_non_zero, has_non_ff);
                    }
                }
                _ => {}
            }
        }

        let mut has_non_zero = false;
        let mut has_non_ff = false;
        scan_val(&doc.value, &mut has_non_zero, &mut has_non_ff);
        for gap in &doc.unclaimed_gaps {
            for &b in &gap.bytes {
                if b != 0 {
                    has_non_zero = true;
                }
                if b != 0xFF {
                    has_non_ff = true;
                }
            }
        }
        for cs in &doc.checksum_results {
            for &b in &cs.actual {
                if b != 0 {
                    has_non_zero = true;
                }
                if b != 0xFF {
                    has_non_ff = true;
                }
            }
        }
        if !has_non_zero {
            return Err(SchemaError::HookFailed {
                kind: "validator",
                name: name.to_owned(),
                detail: "blank all-0x00 save image rejected".into(),
            });
        }
        if !has_non_ff {
            return Err(SchemaError::HookFailed {
                kind: "validator",
                name: name.to_owned(),
                detail: "blank all-0xFF save image rejected".into(),
            });
        }
        Ok(())
    }
}

fn parse_label_key_i64(raw: &str) -> Option<i64> {
    if let Some(hex) = raw.strip_prefix("0x").or_else(|| raw.strip_prefix("0X")) {
        i64::from_str_radix(hex, 16).ok()
    } else {
        raw.parse::<i64>().ok()
    }
}

fn parse_label_key_u8(raw: &str) -> Option<u8> {
    if let Some(hex) = raw.strip_prefix("0x").or_else(|| raw.strip_prefix("0X")) {
        u8::from_str_radix(hex, 16).ok()
    } else {
        raw.parse::<u8>().ok()
    }
}

fn convert_field(field: &FieldSpec, editable: bool) -> Result<SchemaFieldSpec> {
    let mut bounds: Option<Bounds> = None;
    let mut allowed_values: Option<Vec<i64>> = None;
    let mut enum_labels: Option<BTreeMap<i64, String>> = None;
    let mut bitflag_labels: BTreeMap<u8, String> = BTreeMap::new();
    let mut packed_bcd_exact = false;

    if let Some(constraint) = &field.constraint {
        match constraint {
            FieldConstraint::UnsignedRange { minimum, maximum } => {
                bounds = Some(Bounds {
                    min: Some(*minimum as f64),
                    max: Some(*maximum as f64),
                });
            }
            FieldConstraint::SignedRange { minimum, maximum } => {
                bounds = Some(Bounds {
                    min: Some(*minimum as f64),
                    max: Some(*maximum as f64),
                });
            }
            FieldConstraint::Enum { values, labels } => {
                let vals: Vec<i64> = values
                    .iter()
                    .filter_map(|&v| i64::try_from(v).ok())
                    .collect();
                if !vals.is_empty() {
                    allowed_values = Some(vals);
                }
                let parsed_labels: BTreeMap<i64, String> = labels
                    .iter()
                    .filter_map(|(k, v)| parse_label_key_i64(k).map(|ik| (ik, v.clone())))
                    .collect();
                if !parsed_labels.is_empty() {
                    enum_labels = Some(parsed_labels);
                }
            }
            FieldConstraint::Bitmask { flag_labels, .. } => {
                for (k, v) in flag_labels {
                    if let Some(bit_idx) = parse_label_key_u8(k) {
                        if usize::from(bit_idx) < field.size * 8 {
                            bitflag_labels.insert(bit_idx, v.clone());
                        }
                    }
                }
            }
            FieldConstraint::PackedBcd {
                digits,
                minimum,
                maximum,
            } => {
                if field.field_type == FieldType::Bytes && usize::from(*digits) == field.size * 2 {
                    packed_bcd_exact = true;
                }
                if minimum.is_some() || maximum.is_some() {
                    bounds = Some(Bounds {
                        min: minimum.map(|m| m as f64),
                        max: maximum.map(|m| m as f64),
                    });
                }
            }
            FieldConstraint::AsciiCharset { .. } => {}
        }
    }

    let field_type = match field.field_type {
        FieldType::U8 => SchemaFieldType::U8,
        FieldType::U16Le => SchemaFieldType::U16,
        FieldType::U32Le => SchemaFieldType::U32,
        FieldType::I16Le => SchemaFieldType::I16,
        FieldType::Bitflags => {
            let width = match field.size {
                1 => ScalarWidth::U8,
                2 => ScalarWidth::U16,
                4 => ScalarWidth::U32,
                8 => ScalarWidth::U64,
                other => {
                    return Err(Error::InvalidField {
                        what: "bitflags_size",
                        value: other as u64,
                    });
                }
            };
            SchemaFieldType::Bitflags {
                width,
                flags: bitflag_labels,
            }
        }
        FieldType::Ascii => SchemaFieldType::FixedString {
            len: field.size,
            encoding: TextEncoding::Ascii,
            pad: 0,
            trim: true,
            on_error: formatkit_schema::TextErrorPolicy::Replace,
        },
        FieldType::Bytes => {
            if packed_bcd_exact {
                SchemaFieldType::PackedBcd {
                    bytes: field.size,
                    digits: None,
                }
            } else {
                SchemaFieldType::Bytes { len: field.size }
            }
        }
        FieldType::BitfieldArray => {
            let (count, bits_per_entry) = match &field.bitfield_array {
                Some(ba) => (ba.count, ba.bit_width as u8),
                None => (field.size * 8, 1),
            };
            SchemaFieldType::BitfieldArray {
                count,
                bits_per_entry,
            }
        }
    };

    let condition = field.condition.as_ref().and_then(|cond| {
        let as_i64 = || {
            cond.value
                .as_i64()
                .or_else(|| cond.value.as_u64().and_then(|u| i64::try_from(u).ok()))
                .or_else(|| cond.value.as_bool().map(|b| if b { 1 } else { 0 }))
        };
        let as_u64 = || {
            cond.value
                .as_u64()
                .or_else(|| cond.value.as_i64().and_then(|i| u64::try_from(i).ok()))
                .or_else(|| cond.value.as_bool().map(|b| if b { 1 } else { 0 }))
        };
        match cond.op {
            ConditionOp::Eq => as_i64().map(|value| SchemaFieldCondition::Equals {
                field: cond.field.clone(),
                value,
            }),
            ConditionOp::Ne => as_i64().map(|value| SchemaFieldCondition::NotEquals {
                field: cond.field.clone(),
                value,
            }),
            ConditionOp::Gt => as_i64().map(|value| SchemaFieldCondition::GreaterThan {
                field: cond.field.clone(),
                value,
            }),
            ConditionOp::Gte => as_i64().map(|value| {
                SchemaFieldCondition::any(vec![
                    SchemaFieldCondition::GreaterThan {
                        field: cond.field.clone(),
                        value,
                    },
                    SchemaFieldCondition::Equals {
                        field: cond.field.clone(),
                        value,
                    },
                ])
            }),
            ConditionOp::Lt => as_i64().map(|value| SchemaFieldCondition::LessThan {
                field: cond.field.clone(),
                value,
            }),
            ConditionOp::Lte => as_i64().map(|value| {
                SchemaFieldCondition::any(vec![
                    SchemaFieldCondition::LessThan {
                        field: cond.field.clone(),
                        value,
                    },
                    SchemaFieldCondition::Equals {
                        field: cond.field.clone(),
                        value,
                    },
                ])
            }),
            ConditionOp::BitSet => as_u64().map(|mask| SchemaFieldCondition::BitSet {
                field: cond.field.clone(),
                mask,
            }),
            ConditionOp::BitClear => as_u64().map(|mask| SchemaFieldCondition::BitClear {
                field: cond.field.clone(),
                mask,
            }),
        }
    });

    let confidence_str = field.confidence.map(|c| {
        match c {
            FieldConfidence::Confirmed => "confirmed",
            FieldConfidence::Likely => "likely",
            FieldConfidence::Guessed => "guessed",
            FieldConfidence::Unknown => "unknown",
        }
        .to_owned()
    });

    let ui = if !editable
        || field.description.is_some()
        || confidence_str.is_some()
        || field.evidence.is_some()
    {
        Some(FieldUiMeta {
            label: field.description.clone(),
            editable,
            confidence: confidence_str,
            evidence: field.evidence.clone(),
            display: None,
        })
    } else {
        None
    };

    Ok(SchemaFieldSpec {
        name: field.name.clone(),
        offset: field.offset,
        field_type,
        endian: None,
        bounds,
        allowed_values,
        enum_labels,
        foreign_key: None,
        condition,
        ui,
    })
}

fn build_digest_spec(
    cs: &ChecksumSpec,
    covered_ranges: Vec<ByteRange>,
    relative_gap_ranges: &[(usize, usize)],
    relative_zero_ranges: &[(usize, usize)],
) -> SchemaChecksumSpec {
    let mut algo_id = format!("gba.{}", checksum_algorithm_name(cs.algorithm));
    let mut q_parts: Vec<String> = Vec::new();
    if let Some(seed) = cs.seed {
        q_parts.push(format!("seed={seed}"));
    }
    if let Some(xor_out) = cs.xor_out {
        q_parts.push(format!("xor_out={xor_out}"));
    }
    if !relative_gap_ranges.is_empty() {
        let joined = relative_gap_ranges
            .iter()
            .map(|(s, e)| format!("{s}..{e}"))
            .collect::<Vec<_>>()
            .join(",");
        q_parts.push(format!("gap={joined}"));
    }
    if !relative_zero_ranges.is_empty() {
        let joined = relative_zero_ranges
            .iter()
            .map(|(s, e)| format!("{s}..{e}"))
            .collect::<Vec<_>>()
            .join(",");
        q_parts.push(format!("zero={joined}"));
    }
    if !q_parts.is_empty() {
        algo_id.push('?');
        algo_id.push_str(&q_parts.join("&"));
    }

    SchemaChecksumSpec {
        name: cs.name.clone(),
        algorithm: SchemaChecksumAlgorithm::Digest {
            algorithm: algo_id,
            salt: None,
            salt_suffix: None,
            key: cs.xor_key.clone(),
        },
        covered_ranges,
        stored_offset: cs.stored_offset,
        stored_width: cs.algorithm.width(),
        endian: None,
        zero_stored_field: true,
        seed: None,
        xor_out: None,
        condition: None,
    }
}

fn convert_checksum(cs: &ChecksumSpec) -> SchemaChecksumSpec {
    let mut covered_ranges = Vec::with_capacity(1 + cs.extra_ranges.len());
    covered_ranges.push(ByteRange::new(cs.covered_start, cs.covered_end));
    for &(s, e) in &cs.extra_ranges {
        covered_ranges.push(ByteRange::new(s, e));
    }

    let total_covered_len: usize = covered_ranges.iter().map(|r| r.end - r.start).sum();

    // Map any exclude_ranges that overlap the concatenated covered_ranges into
    // merged relative byte spans, and subtract them from covered_ranges so
    // formatkit-schema's checksum DAG does not report false cycles between
    // mutually-excluding sibling checksums.
    let mut relative_zero_ranges: Vec<(usize, usize)> = Vec::new();
    let mut effective_covered_ranges: Vec<ByteRange> = Vec::with_capacity(covered_ranges.len());
    if !cs.exclude_ranges.is_empty() {
        let mut sorted_ex: Vec<(usize, usize)> = cs
            .exclude_ranges
            .iter()
            .copied()
            .filter(|&(s, e)| s < e)
            .collect();
        sorted_ex.sort_unstable();
        let mut merged_ex: Vec<(usize, usize)> = Vec::with_capacity(sorted_ex.len());
        for (s, e) in sorted_ex {
            if let Some(last) = merged_ex.last_mut() {
                if s <= last.1 {
                    last.1 = last.1.max(e);
                    continue;
                }
            }
            merged_ex.push((s, e));
        }

        let mut cursor = 0usize;
        for r in &covered_ranges {
            let mut seg_pos = r.start;
            for &(ex_s, ex_e) in &merged_ex {
                let ov_s = r.start.max(ex_s);
                let ov_e = r.end.min(ex_e);
                if ov_s < ov_e {
                    if seg_pos < ov_s {
                        effective_covered_ranges.push(ByteRange::new(seg_pos, ov_s));
                    }
                    relative_zero_ranges.push((cursor + (ov_s - r.start), cursor + (ov_e - r.start)));
                    seg_pos = ov_e;
                }
            }
            if seg_pos < r.end {
                effective_covered_ranges.push(ByteRange::new(seg_pos, r.end));
            }
            cursor += r.end - r.start;
        }
    }

    // If any exclude_ranges overlap covered bytes or a repeating xor_key is present,
    // use the GBA digest hook so masked bytes are zeroed (not omitted) bit-identically.
    if !relative_zero_ranges.is_empty() {
        if !effective_covered_ranges.is_empty() {
            return build_digest_spec(cs, effective_covered_ranges, &relative_zero_ranges, &[]);
        }
        return build_digest_spec(cs, covered_ranges, &[], &relative_zero_ranges);
    }
    if cs.xor_key.is_some() {
        return build_digest_spec(cs, covered_ranges, &[], &[]);
    }

    struct NativeChecksumMapping {
        algorithm: SchemaChecksumAlgorithm,
        endian: Option<Endian>,
        seed: Option<u64>,
        xor_out: Option<u64>,
    }
    let map_native = |algorithm: SchemaChecksumAlgorithm,
                      endian: Option<Endian>,
                      seed: Option<u64>,
                      xor_out: Option<u64>| NativeChecksumMapping {
        algorithm,
        endian,
        seed,
        xor_out,
    };

    let native: Option<NativeChecksumMapping> =
        match cs.algorithm {
            ChecksumAlgorithm::Sum8 => Some(map_native(
                SchemaChecksumAlgorithm::Sum8,
                None,
                cs.seed.map(u64::from),
                cs.xor_out.map(u64::from),
            )),
            ChecksumAlgorithm::Sum8Neg => Some(map_native(
                SchemaChecksumAlgorithm::TwosComplement8,
                None,
                cs.seed.map(u64::from),
                cs.xor_out.map(u64::from),
            )),
            ChecksumAlgorithm::Sum16Le => Some(map_native(
                SchemaChecksumAlgorithm::Sum16,
                Some(Endian::Little),
                cs.seed.map(u64::from),
                cs.xor_out.map(u64::from),
            )),
            ChecksumAlgorithm::Sum16Be => Some(map_native(
                SchemaChecksumAlgorithm::Sum16,
                Some(Endian::Big),
                cs.seed.map(u64::from),
                cs.xor_out.map(u64::from),
            )),
            ChecksumAlgorithm::Sum32Le => Some(map_native(
                SchemaChecksumAlgorithm::Sum32,
                Some(Endian::Little),
                cs.seed.map(u64::from),
                cs.xor_out.map(u64::from),
            )),
            ChecksumAlgorithm::Sum32Be => Some(map_native(
                SchemaChecksumAlgorithm::Sum32,
                Some(Endian::Big),
                cs.seed.map(u64::from),
                cs.xor_out.map(u64::from),
            )),
            ChecksumAlgorithm::Sum16LeWords if total_covered_len.is_multiple_of(2) => Some(map_native(
                SchemaChecksumAlgorithm::SumU16Words,
                Some(Endian::Little),
                cs.seed.map(u64::from),
                cs.xor_out.map(u64::from),
            )),
            ChecksumAlgorithm::Sum16BeWords if total_covered_len.is_multiple_of(2) => Some(map_native(
                SchemaChecksumAlgorithm::SumU16Words,
                Some(Endian::Big),
                cs.seed.map(u64::from),
                cs.xor_out.map(u64::from),
            )),
            ChecksumAlgorithm::Sum32LeWords if total_covered_len.is_multiple_of(4) => Some(map_native(
                SchemaChecksumAlgorithm::SumU32Words,
                Some(Endian::Little),
                cs.seed.map(u64::from),
                cs.xor_out.map(u64::from),
            )),
            ChecksumAlgorithm::Xor8 => Some(map_native(
                SchemaChecksumAlgorithm::Xor8,
                None,
                cs.seed.map(u64::from),
                cs.xor_out.map(u64::from),
            )),
            ChecksumAlgorithm::Xor16Le if total_covered_len.is_multiple_of(2) => Some(map_native(
                SchemaChecksumAlgorithm::Xor16,
                Some(Endian::Little),
                cs.seed.map(u64::from),
                cs.xor_out.map(u64::from),
            )),
            ChecksumAlgorithm::Xor32Le if total_covered_len.is_multiple_of(4) => Some(map_native(
                SchemaChecksumAlgorithm::Xor32,
                Some(Endian::Little),
                cs.seed.map(u64::from),
                cs.xor_out.map(u64::from),
            )),
            ChecksumAlgorithm::Crc16Arc => Some(map_native(
                SchemaChecksumAlgorithm::Crc16Arc,
                Some(Endian::Little),
                cs.seed.map(u64::from),
                cs.xor_out.map(u64::from),
            )),
            ChecksumAlgorithm::Crc16Kermit => Some(map_native(
                SchemaChecksumAlgorithm::Crc16Kermit,
                Some(Endian::Little),
                cs.seed.map(u64::from),
                cs.xor_out.map(u64::from),
            )),
            ChecksumAlgorithm::Crc16X25 => Some(map_native(
                SchemaChecksumAlgorithm::Crc16X25,
                Some(Endian::Little),
                cs.seed.map(u64::from),
                cs.xor_out.map(u64::from),
            )),
            ChecksumAlgorithm::Crc16Buypass => Some(map_native(
                SchemaChecksumAlgorithm::Crc16Buypass,
                Some(Endian::Little),
                cs.seed.map(u64::from),
                cs.xor_out.map(u64::from),
            )),
            ChecksumAlgorithm::Crc16Xmodem => Some(map_native(
                SchemaChecksumAlgorithm::Crc16Xmodem,
                Some(Endian::Little),
                cs.seed.map(u64::from),
                cs.xor_out.map(u64::from),
            )),
            ChecksumAlgorithm::Crc16MsbA001 => Some(map_native(
                SchemaChecksumAlgorithm::Crc16Custom {
                    polynomial: 0xA001,
                    reflected: false,
                    swap_bytes: false,
                },
                Some(Endian::Little),
                cs.seed.map(u64::from),
                cs.xor_out.map(u64::from),
            )),
            ChecksumAlgorithm::Crc32Ieee => Some(map_native(
                SchemaChecksumAlgorithm::Crc32IsoHdlc,
                Some(Endian::Little),
                cs.seed.map(u64::from),
                cs.xor_out.map(u64::from),
            )),
            ChecksumAlgorithm::Crc32Bzip2 => Some(map_native(
                SchemaChecksumAlgorithm::Crc32Bzip2,
                Some(Endian::Little),
                cs.seed.map(u64::from),
                cs.xor_out.map(u64::from),
            )),
            ChecksumAlgorithm::Sum16OnesCompLe if cs.seed.unwrap_or(0) == 0 => Some(map_native(
                SchemaChecksumAlgorithm::OnesComplement16,
                Some(Endian::Little),
                None,
                cs.xor_out.map(u64::from),
            )),
            ChecksumAlgorithm::Adler32Le if cs.seed.unwrap_or(0) == 0 => Some(map_native(
                SchemaChecksumAlgorithm::Adler32,
                Some(Endian::Little),
                None,
                cs.xor_out.map(u64::from),
            )),
            _ => None,
        };

    match native {
        Some(NativeChecksumMapping {
            algorithm,
            endian,
            seed,
            xor_out,
        }) => SchemaChecksumSpec {
            name: cs.name.clone(),
            algorithm,
            covered_ranges,
            stored_offset: cs.stored_offset,
            stored_width: cs.algorithm.width(),
            endian,
            zero_stored_field: true,
            seed,
            xor_out,
            condition: None,
        },
        None => build_digest_spec(cs, covered_ranges, &[], &relative_zero_ranges),
    }
}

impl SaveDefinition {
    /// Convert this [`SaveDefinition`] into a portable [`formatkit_schema::SchemaDoc`]
    /// (`formatkit.schema/1`).
    pub fn to_schema_doc(&self) -> Result<SchemaDoc> {
        self.validate()?;

        let outer_guards = vec![GuardSpec::ExactSize {
            bytes: self.size_bytes,
        }];

        let mut transforms = Vec::with_capacity(
            usize::from(self.eeprom_rev8) + self.transforms.len(),
        );
        if self.eeprom_rev8 {
            transforms.push(TransformSpec::EepromRev8 {
                offset: 0,
                length: None,
            });
        }
        for transform in &self.transforms {
            match *transform {
                SaveTransform::XorKeyMask {
                    key_offset,
                    key_width,
                    range_start,
                    range_end,
                    skip_key,
                } => {
                    let mut params = BTreeMap::new();
                    params.insert("key_offset".into(), key_offset.to_string());
                    params.insert("key_width".into(), key_width.to_string());
                    params.insert("range_start".into(), range_start.to_string());
                    params.insert("range_end".into(), range_end.to_string());
                    params.insert("skip_key".into(), skip_key.to_string());
                    transforms.push(TransformSpec::Hook {
                        name: TRANSFORM_XOR_KEY_MASK.into(),
                        params,
                    });
                }
                SaveTransform::DynamicRotate {
                    shift_offset,
                    shift_mask,
                    range_start,
                    range_end,
                } => {
                    let mut params = BTreeMap::new();
                    params.insert("shift_offset".into(), shift_offset.to_string());
                    params.insert("shift_mask".into(), format!("0x{shift_mask:X}"));
                    params.insert("range_start".into(), range_start.to_string());
                    params.insert("range_end".into(), range_end.to_string());
                    transforms.push(TransformSpec::Hook {
                        name: TRANSFORM_DYNAMIC_ROTATE.into(),
                        params,
                    });
                }
            }
        }

        let inner_guards = self
            .magic_signatures
            .iter()
            .map(|sig| GuardSpec::Magic {
                offset: sig.offset,
                bytes: sig.bytes.clone(),
            })
            .collect();

        let field_map: HashMap<&str, &FieldSpec> =
            self.fields.iter().map(|f| (f.name.as_str(), f)).collect();
        let mut slots = Vec::new();
        for group in &self.copy_groups {
            for fname in &group.fields {
                if let Some(f) = field_map.get(fname.as_str()) {
                    slots.push(SlotSpec {
                        name: f.name.clone(),
                        offset: f.offset,
                        length: f.size,
                        copy_group: Some(group.name.clone()),
                    });
                }
            }
        }

        let mut protected_ranges: Vec<(usize, usize)> =
            Vec::with_capacity(self.magic_signatures.len() + self.checksums.len());
        for sig in &self.magic_signatures {
            protected_ranges.push((sig.offset, sig.offset.saturating_add(sig.bytes.len())));
        }
        for cs in &self.checksums {
            protected_ranges.push((
                cs.stored_offset,
                cs.stored_offset.saturating_add(cs.algorithm.width()),
            ));
        }

        let mut schema_fields = Vec::with_capacity(self.fields.len());
        for field in &self.fields {
            let f_start = field.offset;
            let f_end = field.offset.saturating_add(field.size);
            let overlaps_protected = protected_ranges
                .iter()
                .any(|&(ps, pe)| f_start < pe && f_end > ps);
            schema_fields.push(convert_field(field, !overlaps_protected)?);
        }

        let checksums = self.checksums.iter().map(convert_checksum).collect();

        let mut doc = SchemaDoc::new(
            self.id.clone(),
            Endian::Little,
            BodySpec::SparseFields {
                fields: schema_fields,
            },
        );
        doc.coverage = CoverageMode::Sparse;
        doc.outer_guards = outer_guards;
        doc.transforms = transforms;
        doc.inner_guards = inner_guards;
        doc.slots = slots;
        doc.checksums = checksums;
        doc.metadata = SchemaMetadata {
            description: Some(format!(
                "{} ({}, {} bytes)",
                self.title, self.media, self.size_bytes
            )),
            provenance: None,
            confidence: None,
            tags: vec![
                "gba".into(),
                "save".into(),
                self.game_code.clone(),
                self.media.as_str().into(),
            ],
            validator_hook: Some(VALIDATOR_NON_BLANK.into()),
        };

        Ok(doc)
    }
}

/// Verify raw save bytes against `def` via `formatkit-schema` using [`GbaSchemaHooks`].
pub fn verify_save_via_schema(
    def: &SaveDefinition,
    bytes: &[u8],
) -> Result<SchemaVerificationReport> {
    if bytes.len() > crate::MAX_SAVE_SIZE {
        return Err(Error::InvalidField {
            what: "save_size_bytes",
            value: bytes.len() as u64,
        });
    }
    let schema = def.to_schema_doc()?;
    let hooks = GbaSchemaHooks::new();
    Ok(formatkit_schema::verify(&schema, bytes, &hooks))
}

/// Decode raw save bytes against `def` via `formatkit-schema` using [`GbaSchemaHooks`].
pub fn decode_save_via_schema(
    def: &SaveDefinition,
    bytes: &[u8],
) -> std::result::Result<DecodedDoc, SchemaError> {
    if bytes.len() > crate::MAX_SAVE_SIZE {
        return Err(Error::InvalidField {
            what: "save_size_bytes",
            value: bytes.len() as u64,
        }
        .into());
    }
    let schema = def.to_schema_doc()?;
    let hooks = GbaSchemaHooks::new();
    formatkit_schema::decode(&schema, bytes, &hooks)
}

/// Patch raw save bytes against `def` via `formatkit-schema` using [`GbaSchemaHooks`],
/// enforcing sparse byte conservation, mirror copy-group synchronization, and
/// checksum re-signing.
pub fn patch_save_via_schema(
    def: &SaveDefinition,
    bytes: &[u8],
    edits: &[FieldEdit],
) -> std::result::Result<Vec<u8>, SchemaError> {
    if bytes.len() > crate::MAX_SAVE_SIZE {
        return Err(Error::InvalidField {
            what: "save_size_bytes",
            value: bytes.len() as u64,
        }
        .into());
    }
    let schema = def.to_schema_doc()?;
    let hooks = GbaSchemaHooks::new();
    formatkit_schema::patch(&schema, bytes, edits, &hooks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digest_provider_rejects_malformed_and_oob_query_params() {
        let provider = GbaDigestProvider;
        let data = [1u8, 2, 3, 4, 5, 6, 7, 8];

        // Non-gba prefix & unknown algorithm
        assert!(provider.digest("sha256", &data).is_err());
        assert!(provider.digest("gba.not_real", &data).is_err());

        // Malformed query syntax, duplicate params, overflow, and empty zero spans
        for bad in [
            "gba.sum8?seed",
            "gba.sum8?seed=0x100000000",
            "gba.sum8?seed=1&seed=2",
            "gba.sum8?xor_out=1&xor_out=2",
            "gba.sum8?unknown=1",
            "gba.sum8?zero=",
            "gba.sum8?zero=0..2,",
            "gba.sum8?zero=0..2,,3..4",
            "gba.sum8?zero=4..2",
            "gba.sum8?zero=0..9",
            "gba.sum8?zero=0..999999999999999999999999",
            "gba.sum8?zero=abc..4",
        ] {
            assert!(
                provider.digest(bad, &data).is_err(),
                "expected `{bad}` to be rejected"
            );
        }

        // Valid zero-range and seed/xor_out query
        let expected_masked = [1u8, 2, 0, 0, 5, 6, 7, 8];
        let direct = provider
            .digest("gba.sum8?seed=0x10&xor_out=0xFF", &expected_masked)
            .unwrap();
        let masked = provider
            .digest("gba.sum8?seed=0x10&xor_out=0xFF&zero=2..4", &data)
            .unwrap();
        assert_eq!(direct, masked);
    }

    #[test]
    fn transform_hooks_roundtrip_and_reject_overflow() {
        let hooks = GbaSchemaHooks::new();
        let raw: Vec<u8> = (0u8..32).map(|i| i.wrapping_mul(7).wrapping_add(3)).collect();

        // XorKeyMask round-trip parity with SaveTransform
        let mut xor_params = BTreeMap::new();
        xor_params.insert("key_offset".into(), "4".into());
        xor_params.insert("key_width".into(), "4".into());
        xor_params.insert("range_start".into(), "0".into());
        xor_params.insert("range_end".into(), "32".into());
        xor_params.insert("skip_key".into(), "true".into());

        let fwd = hooks
            .transform_forward(TRANSFORM_XOR_KEY_MASK, &raw, &xor_params)
            .unwrap();
        let rev = hooks
            .transform_reverse(TRANSFORM_XOR_KEY_MASK, &fwd, &xor_params)
            .unwrap();
        assert_eq!(rev, raw);

        // DynamicRotate round-trip parity with SaveTransform
        let mut rot_params = BTreeMap::new();
        rot_params.insert("shift_offset".into(), "0".into());
        rot_params.insert("shift_mask".into(), "0x0F".into());
        rot_params.insert("range_start".into(), "4".into());
        rot_params.insert("range_end".into(), "32".into());

        let rot_fwd = hooks
            .transform_forward(TRANSFORM_DYNAMIC_ROTATE, &raw, &rot_params)
            .unwrap();
        let rot_rev = hooks
            .transform_reverse(TRANSFORM_DYNAMIC_ROTATE, &rot_fwd, &rot_params)
            .unwrap();
        assert_eq!(rot_rev, raw);

        // Overflow checks
        let mut ovf_xor = xor_params.clone();
        ovf_xor.insert("key_offset".into(), usize::MAX.to_string());
        assert!(hooks
            .transform_forward(TRANSFORM_XOR_KEY_MASK, &raw, &ovf_xor)
            .is_err());

        let mut ovf_rot = rot_params.clone();
        ovf_rot.insert("shift_offset".into(), usize::MAX.to_string());
        assert!(hooks
            .transform_forward(TRANSFORM_DYNAMIC_ROTATE, &raw, &ovf_rot)
            .is_err());

        // Left-side partial overlap: key [2..6) overlaps masked range [4..16) with skip_key=false
        let mut left_overlap = BTreeMap::new();
        left_overlap.insert("key_offset".into(), "2".into());
        left_overlap.insert("key_width".into(), "4".into());
        left_overlap.insert("range_start".into(), "4".into());
        left_overlap.insert("range_end".into(), "16".into());
        left_overlap.insert("skip_key".into(), "false".into());
        assert!(hooks
            .transform_forward(TRANSFORM_XOR_KEY_MASK, &raw, &left_overlap)
            .is_err());
        assert!(hooks
            .transform_reverse(TRANSFORM_XOR_KEY_MASK, &raw, &left_overlap)
            .is_err());
    }

    #[test]
    fn all_condition_ops_preserved_in_schema_doc_and_evaluated() {
        let def_json = serde_json::json!({
            "id": "tst1",
            "schema_version": 1,
            "game_code": "TST1",
            "title": "Condition Test",
            "media": "sram",
            "size_bytes": 32,
            "fields": [
                { "name": "mode", "offset": 0, "size": 1, "type": "u8" },
                { "name": "f_eq", "offset": 1, "size": 1, "type": "u8",
                  "condition": { "field": "mode", "op": "eq", "value": 5 } },
                { "name": "f_ne", "offset": 2, "size": 1, "type": "u8",
                  "condition": { "field": "mode", "op": "ne", "value": 5 } },
                { "name": "f_gt", "offset": 3, "size": 1, "type": "u8",
                  "condition": { "field": "mode", "op": "gt", "value": 5 } },
                { "name": "f_gte", "offset": 4, "size": 1, "type": "u8",
                  "condition": { "field": "mode", "op": "gte", "value": 5 } },
                { "name": "f_lt", "offset": 5, "size": 1, "type": "u8",
                  "condition": { "field": "mode", "op": "lt", "value": 5 } },
                { "name": "f_lte", "offset": 6, "size": 1, "type": "u8",
                  "condition": { "field": "mode", "op": "lte", "value": 5 } },
                { "name": "f_bitset", "offset": 7, "size": 1, "type": "u8",
                  "condition": { "field": "mode", "op": "bit_set", "value": 4 } },
                { "name": "f_bitclear", "offset": 8, "size": 1, "type": "u8",
                  "condition": { "field": "mode", "op": "bit_clear", "value": 4 } }
            ]
        });
        let def: SaveDefinition = serde_json::from_value(def_json).unwrap();
        let doc = def.to_schema_doc().unwrap();

        // None of the 8 conditional fields may have their condition discarded.
        let BodySpec::SparseFields { fields } = &doc.body else {
            panic!("expected sparse fields body");
        };
        assert_eq!(fields.len(), 9);
        for f in &fields[1..] {
            assert!(
                f.condition.is_some(),
                "condition for field `{}` was discarded",
                f.name
            );
        }

        // Check decode parity with crate::evaluate_condition across representative mode values.
        for mode in [0u8, 4, 5, 6, 8] {
            let mut buf = vec![0x11u8; 32];
            buf[0] = mode;
            for (i, slot) in buf.iter_mut().enumerate().take(9).skip(1) {
                *slot = 10 + i as u8;
            }
            let decoded = decode_save_via_schema(&def, &buf).unwrap();
            let SchemaValue::Object(map) = &decoded.value else {
                panic!("expected object decoded value");
            };
            for field in &def.fields[1..] {
                let cond = field.condition.as_ref().unwrap();
                let expected_active = crate::evaluate_condition(cond, &def, &buf);
                let schema_present = map.contains_key(&field.name);
                assert_eq!(
                    schema_present, expected_active,
                    "mismatch for {} when mode={}",
                    field.name, mode
                );
            }
        }

        // Patching an inactive conditional field (e.g. f_gt when mode=5) must fail,
        // while patching an active one (f_gte when mode=5) must succeed.
        let mut buf = vec![0x11u8; 32];
        buf[0] = 5;
        assert!(patch_save_via_schema(
            &def,
            &buf,
            &[FieldEdit {
                path: "f_gt".into(),
                value: SchemaValue::UInt(99),
            }],
        )
        .is_err());
        let patched = patch_save_via_schema(
            &def,
            &buf,
            &[FieldEdit {
                path: "f_gte".into(),
                value: SchemaValue::UInt(99),
            }],
        )
        .unwrap();
        assert_eq!(patched[4], 99);
    }
}
