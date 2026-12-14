//! Canonical compact binary framing primitives (unsigned/signed LEB128 up to
//! JS `MAX_SAFE_INTEGER`, canonical tag+number encoding, strict UTF-8 text, and
//! canonical base64 decoding).

use std::fmt;

pub const MAX_SAFE_INT: u64 = (1u64 << 53) - 1;
const MAX_SAFE_INT_F64: f64 = MAX_SAFE_INT as f64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompactError {
    Integer,
    Signed,
    Number,
    Text,
    List,
    Truncation,
    Overlong,
}

impl CompactError {
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            CompactError::Integer => "compact integer",
            CompactError::Signed => "compact signed",
            CompactError::Number => "compact number",
            CompactError::Text => "compact text",
            CompactError::List => "compact list",
            CompactError::Truncation => "compact truncation",
            CompactError::Overlong => "compact overlong",
        }
    }
}

impl fmt::Display for CompactError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Returns `true` iff `value` is a non-negative JS safe integer and NOT `-0.0`.
#[inline]
pub fn exact_uint(value: f64) -> bool {
    value.is_finite()
        && value >= 0.0
        && !value.is_sign_negative()
        && value <= MAX_SAFE_INT_F64
        && value.fract() == 0.0
}

#[inline]
fn encode_uint_u64(mut value: u64) -> Vec<u8> {
    let mut out = Vec::with_capacity(8);
    loop {
        let digit = (value & 0x7F) as u8;
        value >>= 7;
        out.push(if value != 0 { digit | 0x80 } else { digit });
        if value == 0 {
            break;
        }
    }
    out
}

pub fn encode_uint(value: f64) -> Result<Vec<u8>, CompactError> {
    if !value.is_finite() || value < 0.0 || value > MAX_SAFE_INT_F64 || value.fract() != 0.0 {
        return Err(CompactError::Integer);
    }
    Ok(encode_uint_u64(value as u64))
}

#[inline]
pub fn encode_double(value: f64) -> [u8; 8] {
    value.to_le_bytes()
}

pub fn encode_signed(value: f64) -> Result<Vec<u8>, CompactError> {
    if !value.is_finite()
        || value.fract() != 0.0
        || value.abs() > MAX_SAFE_INT_F64
        || (value == 0.0 && value.is_sign_negative())
    {
        return Err(CompactError::Signed);
    }
    let neg = value < 0.0;
    let magnitude = value.abs() as u64;
    let rest = magnitude >> 6;
    let first = ((magnitude & 0x3F) as u8) * 2
        + if neg { 1 } else { 0 }
        + if rest > 0 { 128 } else { 0 };
    let mut out = Vec::with_capacity(9);
    out.push(first);
    if rest > 0 {
        out.extend_from_slice(&encode_uint_u64(rest));
    }
    Ok(out)
}

pub fn encode_number(value: Option<f64>, nullable: bool) -> Result<Vec<u8>, CompactError> {
    match value {
        None if nullable => Ok(vec![2]),
        None => Err(CompactError::Number),
        Some(v) if !v.is_finite() => Err(CompactError::Number),
        Some(v) if exact_uint(v) => {
            let mut out = Vec::with_capacity(9);
            out.push(0);
            out.extend_from_slice(&encode_uint_u64(v as u64));
            Ok(out)
        }
        Some(v) => {
            let mut out = Vec::with_capacity(9);
            out.push(1);
            out.extend_from_slice(&v.to_le_bytes());
            Ok(out)
        }
    }
}

pub fn encode_text(value: &str) -> Result<Vec<u8>, CompactError> {
    let len = value.len() as u64;
    if len > MAX_SAFE_INT {
        return Err(CompactError::Integer);
    }
    let prefix = encode_uint_u64(len);
    let mut out = Vec::with_capacity(prefix.len() + value.len());
    out.extend_from_slice(&prefix);
    out.extend_from_slice(value.as_bytes());
    Ok(out)
}

pub fn decode_uint(bytes: &[u8], pos: usize) -> Result<(f64, usize), CompactError> {
    let mut at = pos;
    let mut result: u64 = 0;
    let mut shift: u32 = 0;
    let mut count: u32 = 0;
    let mut digit: u8;
    loop {
        if at >= bytes.len() {
            return Err(CompactError::Truncation);
        }
        digit = bytes[at];
        at += 1;
        count += 1;
        if count > 8 {
            return Err(CompactError::Integer);
        }
        result += ((digit & 0x7F) as u64) << shift;
        if result > MAX_SAFE_INT {
            return Err(CompactError::Integer);
        }
        shift += 7;
        if digit < 128 {
            break;
        }
    }
    if count > 1 && digit == 0 {
        return Err(CompactError::Overlong);
    }
    Ok((result as f64, at))
}

pub fn decode_double(bytes: &[u8], pos: usize) -> Result<(f64, usize), CompactError> {
    if bytes.len().saturating_sub(pos) < 8 {
        return Err(CompactError::Truncation);
    }
    let buf: [u8; 8] = bytes[pos..pos + 8]
        .try_into()
        .map_err(|_| CompactError::Truncation)?;
    Ok((f64::from_le_bytes(buf), pos + 8))
}

pub fn decode_signed(bytes: &[u8], pos: usize) -> Result<(f64, usize), CompactError> {
    if pos >= bytes.len() {
        return Err(CompactError::Truncation);
    }
    let digit = bytes[pos];
    let mut at = pos + 1;
    let mut magnitude = ((digit & 0x7F) / 2) as u64;
    if digit >= 128 {
        let (rest_f, next_at) = decode_uint(bytes, at)?;
        let rest = rest_f as u64;
        if rest == 0 {
            return Err(CompactError::Overlong);
        }
        let added = rest.checked_mul(64).ok_or(CompactError::Signed)?;
        magnitude = magnitude.checked_add(added).ok_or(CompactError::Signed)?;
        if magnitude > MAX_SAFE_INT {
            return Err(CompactError::Signed);
        }
        at = next_at;
    }
    if (digit & 1) != 0 && magnitude == 0 {
        return Err(CompactError::Signed);
    }
    let value = if (digit & 1) != 0 {
        -(magnitude as f64)
    } else {
        magnitude as f64
    };
    Ok((value, at))
}

pub fn decode_number(
    bytes: &[u8],
    pos: usize,
    nullable: bool,
) -> Result<(Option<f64>, usize), CompactError> {
    if pos >= bytes.len() {
        return Err(CompactError::Truncation);
    }
    let tag = bytes[pos];
    let at = pos + 1;
    if tag == 0 {
        let (val, next) = decode_uint(bytes, at)?;
        return Ok((Some(val), next));
    }
    if tag == 2 && nullable {
        return Ok((None, at));
    }
    if tag != 1 {
        return Err(CompactError::Number);
    }
    let (val, next) = decode_double(bytes, at)?;
    if !val.is_finite() || exact_uint(val) {
        return Err(CompactError::Number);
    }
    Ok((Some(val), next))
}

pub fn decode_text(bytes: &[u8], pos: usize) -> Result<(String, usize), CompactError> {
    let (len_f, at) = decode_uint(bytes, pos)?;
    let len = len_f as usize;
    if len > bytes.len().saturating_sub(at) {
        return Err(CompactError::Truncation);
    }
    let slice = &bytes[at..at + len];
    let s = std::str::from_utf8(slice).map_err(|_| CompactError::Text)?;
    Ok((s.to_owned(), at + len))
}

#[inline]
fn b64_val(ch: u8) -> Option<u8> {
    match ch {
        b'A'..=b'Z' => Some(ch - b'A'),
        b'a'..=b'z' => Some(ch - b'a' + 26),
        b'0'..=b'9' => Some(ch - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// Decodes canonical base64 of at most `max_bytes` bytes, else `None`.
pub fn from_base64(text: &str, max_bytes: f64) -> Option<Vec<u8>> {
    if !(max_bytes >= 0.0) {
        return None;
    }
    let raw = text.as_bytes();
    if (raw.len() as f64) > (max_bytes / 3.0).ceil() * 4.0 {
        return None;
    }
    if raw.len() % 4 != 0 {
        return None;
    }
    if raw.is_empty() {
        return if 0.0 <= max_bytes {
            Some(Vec::new())
        } else {
            None
        };
    }
    let chunks = raw.len() / 4;
    let mut out = Vec::with_capacity(chunks * 3);
    for (idx, chunk) in raw.chunks_exact(4).enumerate() {
        let is_last = idx + 1 == chunks;
        let v0 = b64_val(chunk[0])?;
        let v1 = b64_val(chunk[1])?;
        if chunk[2] == b'=' {
            if !is_last || chunk[3] != b'=' || (v1 & 0x0F) != 0 {
                return None;
            }
            out.push((v0 << 2) | (v1 >> 4));
        } else {
            let v2 = b64_val(chunk[2])?;
            if chunk[3] == b'=' {
                if !is_last || (v2 & 0x03) != 0 {
                    return None;
                }
                out.push((v0 << 2) | (v1 >> 4));
                out.push(((v1 & 0x0F) << 4) | (v2 >> 2));
            } else {
                let v3 = b64_val(chunk[3])?;
                out.push((v0 << 2) | (v1 >> 4));
                out.push(((v1 & 0x0F) << 4) | (v2 >> 2));
                out.push(((v2 & 0x03) << 6) | v3);
            }
        }
    }
    if (out.len() as f64) <= max_bytes {
        Some(out)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uint_round_trip_and_errors() {
        for &v in &[
            0.0,
            1.0,
            127.0,
            128.0,
            16383.0,
            16384.0,
            1_000_000_000.0,
            MAX_SAFE_INT_F64,
        ] {
            let enc = encode_uint(v).unwrap();
            let (dec, next) = decode_uint(&enc, 0).unwrap();
            assert_eq!(dec, v);
            assert_eq!(next, enc.len());
        }
        assert_eq!(encode_uint(-0.0).unwrap(), vec![0]);
        assert_eq!(encode_uint(-1.0), Err(CompactError::Integer));
        assert_eq!(encode_uint(1.5), Err(CompactError::Integer));
        assert_eq!(encode_uint(f64::NAN), Err(CompactError::Integer));
        assert_eq!(encode_uint(f64::INFINITY), Err(CompactError::Integer));
        assert_eq!(encode_uint(MAX_SAFE_INT_F64 + 1.0), Err(CompactError::Integer));

        // Overlong zero
        assert_eq!(decode_uint(&[0x80, 0x00], 0), Err(CompactError::Overlong));
        // Truncated
        assert_eq!(decode_uint(&[0x80], 0), Err(CompactError::Truncation));
        // 8 bytes all >= 128 -> Truncation on byte 9 EOF
        assert_eq!(decode_uint(&[0x80; 8], 0), Err(CompactError::Truncation));
        // 9 bytes -> Integer
        assert_eq!(decode_uint(&[0x80; 9], 0), Err(CompactError::Integer));
        // > MAX_SAFE_INT on 8th byte
        assert_eq!(
            decode_uint(&[0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x10], 0),
            Err(CompactError::Integer)
        );
    }

    #[test]
    fn signed_round_trip_and_errors() {
        for &v in &[
            0.0,
            1.0,
            -1.0,
            63.0,
            -63.0,
            64.0,
            -64.0,
            123456.0,
            -123456.0,
            MAX_SAFE_INT_F64,
            -MAX_SAFE_INT_F64,
        ] {
            let enc = encode_signed(v).unwrap();
            let (dec, next) = decode_signed(&enc, 0).unwrap();
            assert_eq!(dec, v);
            assert_eq!(next, enc.len());
        }
        assert_eq!(encode_signed(-0.0), Err(CompactError::Signed));
        assert_eq!(encode_signed(1.25), Err(CompactError::Signed));
        // Encoded -0 (digit = 1)
        assert_eq!(decode_signed(&[1], 0), Err(CompactError::Signed));
        // Overlong rest = 0 (digit = 128, rest = 0)
        assert_eq!(decode_signed(&[128, 0], 0), Err(CompactError::Overlong));
        // Overflow > MAX_SAFE_INT
        let mut overflow = vec![128];
        overflow.extend_from_slice(&encode_uint((MAX_SAFE_INT >> 6) as f64 + 1.0).unwrap());
        assert_eq!(decode_signed(&overflow, 0), Err(CompactError::Signed));
    }

    #[test]
    fn number_round_trip_and_canonical_form() {
        // Unsigned safe ints use tag 0
        let enc_u = encode_number(Some(42.0), false).unwrap();
        assert_eq!(enc_u, vec![0, 42]);
        assert_eq!(decode_number(&enc_u, 0, false).unwrap(), (Some(42.0), 2));

        // -0.0, negative, fraction, > MAX_SAFE_INT use tag 1
        for &v in &[-0.0, -1.0, 0.5, MAX_SAFE_INT_F64 + 2.0] {
            let enc = encode_number(Some(v), false).unwrap();
            assert_eq!(enc[0], 1);
            let (dec, next) = decode_number(&enc, 0, false).unwrap();
            assert_eq!(next, 9);
            let out = dec.unwrap();
            assert_eq!(out.to_bits(), v.to_bits());
        }

        // Nullable
        assert_eq!(encode_number(None, true).unwrap(), vec![2]);
        assert_eq!(decode_number(&[2], 0, true).unwrap(), (None, 1));
        assert_eq!(encode_number(None, false), Err(CompactError::Number));
        assert_eq!(decode_number(&[2], 0, false), Err(CompactError::Number));

        // Non-canonical tag 1 for exactUint must fail
        let mut non_canon = vec![1];
        non_canon.extend_from_slice(&42.0_f64.to_le_bytes());
        assert_eq!(decode_number(&non_canon, 0, false), Err(CompactError::Number));

        // NaN / Infinity in double payload must fail
        let mut nan_num = vec![1];
        nan_num.extend_from_slice(&f64::NAN.to_le_bytes());
        assert_eq!(decode_number(&nan_num, 0, false), Err(CompactError::Number));
    }

    #[test]
    fn text_round_trip_and_utf8_validation() {
        for s in ["", "hello", "Giran ⚔️", "привет"] {
            let enc = encode_text(s).unwrap();
            let (dec, next) = decode_text(&enc, 0).unwrap();
            assert_eq!(dec, s);
            assert_eq!(next, enc.len());
        }
        // Invalid UTF-8 bytes
        assert_eq!(decode_text(&[2, 0xFF, 0xFE], 0), Err(CompactError::Text));
        // Truncated text
        assert_eq!(decode_text(&[5, b'a', b'b'], 0), Err(CompactError::Truncation));
    }

    #[test]
    fn base64_canonical_validation() {
        assert_eq!(from_base64("", 0.0), Some(vec![]));
        assert_eq!(from_base64("", -1.0), None);
        assert_eq!(from_base64("", f64::NAN), None);
        assert_eq!(from_base64("AA==", 1.0), Some(vec![0]));
        assert_eq!(from_base64("AA==", 0.0), None);
        // Non-canonical unused padding bits
        assert_eq!(from_base64("AB==", 1.0), None);
        assert_eq!(from_base64("AAA=", 2.0), Some(vec![0, 0]));
        assert_eq!(from_base64("AAE=", 2.0), Some(vec![0, 1]));
        assert_eq!(from_base64("AAC=", 2.0), None);
        assert_eq!(from_base64("AAD=", 2.0), None);
        // Unpadded or bad padding
        assert_eq!(from_base64("AA", 2.0), None);
        assert_eq!(from_base64("AA==AA==", 6.0), None);
        assert_eq!(from_base64("AQID", 3.0), Some(vec![1, 2, 3]));
        assert_eq!(from_base64("AQID", 2.0), None);
    }
}
