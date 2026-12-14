#![forbid(unsafe_code)]
//! Zero-dependency, panic-free RFC 8259 JSON parser for `l2-server`.
//!
//! Enforces a strict recursion depth bound (`MAX_JSON_DEPTH`) and validates
//! UTF-16 surrogate pairs in `\uXXXX` escapes without allocating on invalid input.

use std::collections::BTreeMap;
use std::fmt;

/// Maximum nesting depth permitted for arrays and objects.
pub const MAX_JSON_DEPTH: usize = 64;

/// Dynamic JSON value representation.
#[derive(Debug, Clone, PartialEq)]
pub enum JsonValue {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<JsonValue>),
    Object(BTreeMap<String, JsonValue>),
}

/// Error returned when parsing invalid or overly nested JSON text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsonError {
    pub offset: usize,
    pub message: String,
}

impl JsonError {
    fn new(offset: usize, message: impl Into<String>) -> Self {
        Self {
            offset,
            message: message.into(),
        }
    }
}

impl fmt::Display for JsonError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "JSON parse error at byte {}: {}", self.offset, self.message)
    }
}

impl std::error::Error for JsonError {}

impl JsonValue {
    /// Parse an RFC 8259 JSON document from `input`.
    pub fn parse(input: &str) -> Result<Self, JsonError> {
        parse_json(input)
    }

    /// Return `true` if this value is `JsonValue::Null`.
    #[inline]
    pub fn is_null(&self) -> bool {
        matches!(self, Self::Null)
    }

    /// Borrow as an object map if this value is `JsonValue::Object`.
    #[inline]
    pub fn as_object(&self) -> Option<&BTreeMap<String, JsonValue>> {
        match self {
            Self::Object(map) => Some(map),
            _ => None,
        }
    }

    /// Borrow as a slice if this value is `JsonValue::Array`.
    #[inline]
    pub fn as_array(&self) -> Option<&[JsonValue]> {
        match self {
            Self::Array(arr) => Some(arr.as_slice()),
            _ => None,
        }
    }

    /// Borrow as a string slice if this value is `JsonValue::String`.
    #[inline]
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) => Some(s.as_str()),
            _ => None,
        }
    }

    /// Extract finite `f64` if this value is `JsonValue::Number`.
    #[inline]
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Number(n) if n.is_finite() => Some(*n),
            _ => None,
        }
    }

    /// Extract exact integer `i64` if this value is a finite integral `JsonValue::Number`
    /// within `i64` bounds.
    #[inline]
    pub fn as_i64(&self) -> Option<i64> {
        let n = self.as_f64()?;
        // `i64::MIN as f64` (-2^63) is exact; `2^63` is the exclusive upper bound.
        if n.fract() == 0.0 && n >= (i64::MIN as f64) && n < 9_223_372_036_854_775_808.0 {
            Some(n as i64)
        } else {
            None
        }
    }

    /// Extract exact unsigned 32-bit integer if this value is a finite integral
    /// `JsonValue::Number` in `0..=u32::MAX`.
    #[inline]
    pub fn as_u32(&self) -> Option<u32> {
        let n = self.as_f64()?;
        if n.fract() == 0.0 && n >= 0.0 && n <= (u32::MAX as f64) {
            Some(n as u32)
        } else {
            None
        }
    }

    /// Extract `bool` if this value is `JsonValue::Bool`.
    #[inline]
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }

    /// Look up `key` if this value is `JsonValue::Object`.
    #[inline]
    pub fn get(&self, key: &str) -> Option<&JsonValue> {
        self.as_object().and_then(|map| map.get(key))
    }
}

/// Parse an RFC 8259 JSON document from `input`.
pub fn parse_json(input: &str) -> Result<JsonValue, JsonError> {
    let mut parser = Parser {
        src: input,
        bytes: input.as_bytes(),
        pos: 0,
    };
    parser.skip_ws();
    let value = parser.parse_value(0)?;
    parser.skip_ws();
    if parser.pos < parser.bytes.len() {
        return Err(JsonError::new(
            parser.pos,
            "trailing non-whitespace characters after JSON root value",
        ));
    }
    Ok(value)
}

struct Parser<'a> {
    src: &'a str,
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    #[inline]
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    #[inline]
    fn skip_ws(&mut self) {
        while let Some(b) = self.peek() {
            if matches!(b, b' ' | b'\t' | b'\n' | b'\r') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn parse_value(&mut self, depth: usize) -> Result<JsonValue, JsonError> {
        self.skip_ws();
        let start = self.pos;
        let Some(b) = self.peek() else {
            return Err(JsonError::new(start, "unexpected end of input"));
        };
        match b {
            b'n' => self.parse_literal(b"null", JsonValue::Null),
            b't' => self.parse_literal(b"true", JsonValue::Bool(true)),
            b'f' => self.parse_literal(b"false", JsonValue::Bool(false)),
            b'"' => self.parse_string().map(JsonValue::String),
            b'[' => self.parse_array(depth),
            b'{' => self.parse_object(depth),
            b'-' | b'0'..=b'9' => self.parse_number().map(JsonValue::Number),
            _ => Err(JsonError::new(start, format!("unexpected byte 0x{b:02x}"))),
        }
    }

    fn parse_literal(&mut self, expected: &[u8], value: JsonValue) -> Result<JsonValue, JsonError> {
        let start = self.pos;
        if self.bytes.get(start..start + expected.len()) == Some(expected) {
            self.pos += expected.len();
            Ok(value)
        } else {
            Err(JsonError::new(start, "invalid literal"))
        }
    }

    fn parse_array(&mut self, depth: usize) -> Result<JsonValue, JsonError> {
        let open_pos = self.pos;
        let next_depth = depth + 1;
        if next_depth > MAX_JSON_DEPTH {
            return Err(JsonError::new(open_pos, "maximum JSON nesting depth exceeded"));
        }
        self.pos += 1; // '['
        self.skip_ws();
        let mut items = Vec::new();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(JsonValue::Array(items));
        }
        loop {
            items.push(self.parse_value(next_depth)?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b']') => {
                    self.pos += 1;
                    return Ok(JsonValue::Array(items));
                }
                Some(_) => {
                    return Err(JsonError::new(self.pos, "expected ',' or ']' in array"));
                }
                None => {
                    return Err(JsonError::new(self.pos, "unterminated array"));
                }
            }
        }
    }

    fn parse_object(&mut self, depth: usize) -> Result<JsonValue, JsonError> {
        let open_pos = self.pos;
        let next_depth = depth + 1;
        if next_depth > MAX_JSON_DEPTH {
            return Err(JsonError::new(open_pos, "maximum JSON nesting depth exceeded"));
        }
        self.pos += 1; // '{'
        self.skip_ws();
        let mut map = BTreeMap::new();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(JsonValue::Object(map));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return Err(JsonError::new(self.pos, "expected object string key"));
            }
            let key = self.parse_string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(JsonError::new(self.pos, "expected ':' after object key"));
            }
            self.pos += 1;
            let val = self.parse_value(next_depth)?;
            map.insert(key, val);
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(JsonValue::Object(map));
                }
                Some(_) => {
                    return Err(JsonError::new(self.pos, "expected ',' or '}' in object"));
                }
                None => {
                    return Err(JsonError::new(self.pos, "unterminated object"));
                }
            }
        }
    }

    fn parse_string(&mut self) -> Result<String, JsonError> {
        let quote_pos = self.pos;
        if self.peek() != Some(b'"') {
            return Err(JsonError::new(quote_pos, "expected '\"'"));
        }
        self.pos += 1;
        let mut out = String::new();
        let mut chunk_start = self.pos;

        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b == b'"' {
                out.push_str(&self.src[chunk_start..self.pos]);
                self.pos += 1;
                return Ok(out);
            }
            if b == b'\\' {
                out.push_str(&self.src[chunk_start..self.pos]);
                self.pos += 1;
                let esc_pos = self.pos;
                let Some(esc) = self.peek() else {
                    return Err(JsonError::new(esc_pos, "unterminated escape sequence"));
                };
                self.pos += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\u{0008}'),
                    b'f' => out.push('\u{000C}'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let code = self.parse_hex4(esc_pos)?;
                        if (0xD800..=0xDBFF).contains(&code) {
                            if self.bytes.get(self.pos..self.pos + 2) != Some(b"\\u") {
                                return Err(JsonError::new(
                                    self.pos,
                                    "high UTF-16 surrogate without trailing low surrogate",
                                ));
                            }
                            let low_pos = self.pos + 1;
                            self.pos += 2;
                            let low = self.parse_hex4(low_pos)?;
                            if !(0xDC00..=0xDFFF).contains(&low) {
                                return Err(JsonError::new(
                                    low_pos,
                                    "invalid low UTF-16 surrogate after high surrogate",
                                ));
                            }
                            let combined =
                                0x1_0000 + (((code as u32 - 0xD800) << 10) | (low as u32 - 0xDC00));
                            let Some(ch) = char::from_u32(combined) else {
                                return Err(JsonError::new(
                                    esc_pos,
                                    "invalid Unicode scalar value",
                                ));
                            };
                            out.push(ch);
                        } else if (0xDC00..=0xDFFF).contains(&code) {
                            return Err(JsonError::new(esc_pos, "unpaired low UTF-16 surrogate"));
                        } else {
                            let Some(ch) = char::from_u32(code as u32) else {
                                return Err(JsonError::new(
                                    esc_pos,
                                    "invalid Unicode scalar value",
                                ));
                            };
                            out.push(ch);
                        }
                    }
                    _ => {
                        return Err(JsonError::new(
                            esc_pos,
                            format!("invalid escape character 0x{esc:02x}"),
                        ));
                    }
                }
                chunk_start = self.pos;
                continue;
            }
            if b < 0x20 {
                return Err(JsonError::new(
                    self.pos,
                    "unescaped control character inside string",
                ));
            }
            // Advance by full UTF-8 character width so `chunk_start..self.pos` stays on char boundaries.
            let ch_len = if b < 0x80 {
                1
            } else {
                self.src[self.pos..]
                    .chars()
                    .next()
                    .map(char::len_utf8)
                    .unwrap_or(1)
            };
            self.pos += ch_len;
        }

        Err(JsonError::new(quote_pos, "unterminated string"))
    }

    fn parse_hex4(&mut self, err_pos: usize) -> Result<u16, JsonError> {
        let Some(slice) = self.bytes.get(self.pos..self.pos + 4) else {
            return Err(JsonError::new(err_pos, "truncated \\uXXXX escape"));
        };
        let mut acc: u16 = 0;
        for &b in slice {
            let nibble = match b {
                b'0'..=b'9' => (b - b'0') as u16,
                b'a'..=b'f' => (b - b'a' + 10) as u16,
                b'A'..=b'F' => (b - b'A' + 10) as u16,
                _ => return Err(JsonError::new(self.pos, "invalid hex digit in \\uXXXX")),
            };
            acc = (acc << 4) | nibble;
        }
        self.pos += 4;
        Ok(acc)
    }

    fn parse_number(&mut self) -> Result<f64, JsonError> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => {
                self.pos += 1;
                if matches!(self.peek(), Some(b'0'..=b'9')) {
                    return Err(JsonError::new(
                        self.pos,
                        "leading zeros are not allowed in JSON numbers",
                    ));
                }
            }
            Some(b'1'..=b'9') => {
                self.pos += 1;
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return Err(JsonError::new(start, "invalid number literal")),
        }

        if self.peek() == Some(b'.') {
            self.pos += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(JsonError::new(
                    self.pos,
                    "expected digit after decimal point",
                ));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }

        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(JsonError::new(self.pos, "expected digit in exponent"));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }

        let slice = &self.src[start..self.pos];
        let parsed = slice
            .parse::<f64>()
            .map_err(|_| JsonError::new(start, "failed to parse f64 number"))?;
        if !parsed.is_finite() {
            return Err(JsonError::new(start, "number out of finite IEEE-754 range"));
        }
        Ok(parsed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_objects_arrays_and_primitives() {
        let doc = r#"
        {
            "nullVal": null,
            "flag": true,
            "off": false,
            "count": 42,
            "neg": -17,
            "num": 12.345,
            "sci": -2.5e3,
            "items": [1, "two", {"nested": [true, null]}]
        }
        "#;
        let val = parse_json(doc).expect("valid JSON");
        assert!(val.get("nullVal").expect("nullVal").is_null());
        assert_eq!(val.get("flag").and_then(JsonValue::as_bool), Some(true));
        assert_eq!(val.get("off").and_then(JsonValue::as_bool), Some(false));
        assert_eq!(val.get("count").and_then(JsonValue::as_u32), Some(42));
        assert_eq!(val.get("neg").and_then(JsonValue::as_i64), Some(-17));
        assert_eq!(val.get("neg").and_then(JsonValue::as_u32), None);
        assert!((val.get("num").and_then(JsonValue::as_f64).unwrap_or(0.0) - 12.345).abs() < 1e-12);
        assert_eq!(val.get("sci").and_then(JsonValue::as_f64), Some(-2500.0));
        let items = val
            .get("items")
            .and_then(JsonValue::as_array)
            .expect("items array");
        assert_eq!(items.len(), 3);
        assert_eq!(items[1].as_str(), Some("two"));
        assert_eq!(
            items[2]
                .get("nested")
                .and_then(JsonValue::as_array)
                .map(|a| a.len()),
            Some(2)
        );
    }

    #[test]
    fn parses_escapes_and_utf16_surrogate_pairs() {
        let doc = r#"{"esc":"a\"b\\c\/d\b\f\n\r\t","bmp":"\u0041\u03A9","emoji":"\uD83D\uDE00","utf8":"Привет"}"#;
        let val = parse_json(doc).expect("escaped JSON");
        assert_eq!(
            val.get("esc").and_then(JsonValue::as_str),
            Some("a\"b\\c/d\u{0008}\u{000C}\n\r\t")
        );
        assert_eq!(val.get("bmp").and_then(JsonValue::as_str), Some("AΩ"));
        assert_eq!(val.get("emoji").and_then(JsonValue::as_str), Some("😀"));
        assert_eq!(val.get("utf8").and_then(JsonValue::as_str), Some("Привет"));
    }

    #[test]
    fn rejects_malformed_and_truncated_inputs() {
        let bad_cases = [
            "",
            "   ",
            "{",
            "[1, 2,]",
            "{\"a\": 1,}",
            "{\"a\" 1}",
            "01",
            "-01",
            "+1",
            ".5",
            "1.",
            "1e",
            "\"unterminated",
            "\"bad\ncontrol\"",
            "\"\\x\"",
            "\"\\u123\"",
            "\"\\uD83D\"",
            "\"\\uD83D\\u0041\"",
            "\"\\uDE00\"",
            "true false",
            "tru",
        ];
        for case in bad_cases {
            assert!(
                parse_json(case).is_err(),
                "expected parse error for input {case:?}"
            );
        }
    }

    #[test]
    fn enforces_max_json_depth() {
        let at_limit = "[".repeat(MAX_JSON_DEPTH) + &"]".repeat(MAX_JSON_DEPTH);
        assert!(parse_json(&at_limit).is_ok());

        let too_deep = "[".repeat(MAX_JSON_DEPTH + 1) + &"]".repeat(MAX_JSON_DEPTH + 1);
        let err = parse_json(&too_deep).expect_err("depth overflow should fail");
        assert!(err.message.contains("depth"));

        let obj_too_deep = "{\"a\":".repeat(MAX_JSON_DEPTH + 1) + "1" + &"}".repeat(MAX_JSON_DEPTH + 1);
        assert!(parse_json(&obj_too_deep).is_err());
    }
}
