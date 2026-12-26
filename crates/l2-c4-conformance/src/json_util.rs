#![forbid(unsafe_code)]
//! Ordered JSON AST, ECMAScript-compatible formatting, and FIPS 180-4 SHA-256
//! utilities for byte-exact conformance artifact generation without extra deps.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

// ---------------------------------------------------------------------------
// Pure-Rust FIPS 180-4 SHA-256
// ---------------------------------------------------------------------------

const SHA256_K: [u32; 64] = [
    0x428a_2f98, 0x7137_4491, 0xb5c0_fbcf, 0xe9b5_dba5, 0x3956_c25b, 0x59f1_11f1, 0x923f_82a4,
    0xab1c_5ed5, 0xd807_aa98, 0x1283_5b01, 0x2431_85be, 0x550c_7dc3, 0x72be_5d74, 0x80de_b1fe,
    0x9bdc_06a7, 0xc19b_f174, 0xe49b_69c1, 0xefbe_4786, 0x0fc1_9dc6, 0x240c_a1cc, 0x2de9_2c6f,
    0x4a74_84aa, 0x5cb0_a9dc, 0x76f9_88da, 0x983e_5152, 0xa831_c66d, 0xb003_27c8, 0xbf59_7fc7,
    0xc6e0_0bf3, 0xd5a7_9147, 0x06ca_6351, 0x1429_2967, 0x27b7_0a85, 0x2e1b_2138, 0x4d2c_6dfc,
    0x5338_0d13, 0x650a_7354, 0x766a_0abb, 0x81c2_c92e, 0x9272_2c85, 0xa2bf_e8a1, 0xa81a_664b,
    0xc24b_8b70, 0xc76c_51a3, 0xd192_e819, 0xd699_0624, 0xf40e_3585, 0x106a_a070, 0x19a4_c116,
    0x1e37_6c08, 0x2748_774c, 0x34b0_bcb5, 0x391c_0cb3, 0x4ed8_aa4a, 0x5b9c_ca4f, 0x682e_6ff3,
    0x748f_82ee, 0x78a5_636f, 0x84c8_7814, 0x8cc7_0208, 0x90be_fffa, 0xa450_6ceb, 0xbef9_a3f7,
    0xc671_78f2,
];

/// Computes lowercase hex SHA-256 digest of `data` (FIPS 180-4).
pub fn sha256_hex(data: &[u8]) -> String {
    let mut h: [u32; 8] = [
        0x6a09_e667,
        0xbb67_ae85,
        0x3c6e_f372,
        0xa54f_f53a,
        0x510e_527f,
        0x9b05_688c,
        0x1f83_d9ab,
        0x5be0_cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = Vec::with_capacity(data.len() + 72);
    msg.extend_from_slice(data);
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    let mut w = [0u32; 64];
    for chunk in msg.chunks_exact(64) {
        for (i, slot) in w[..16].iter_mut().enumerate() {
            let b = &chunk[i * 4..i * 4 + 4];
            *slot = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = String::with_capacity(64);
    for word in h {
        let _ = write!(&mut out, "{word:08x}");
    }
    out
}

// ---------------------------------------------------------------------------
// Ordered JSON AST
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub enum OVal {
    Null,
    Bool(bool),
    Int(i64),
    UInt(u64),
    Float(f64),
    Str(String),
    Arr(Vec<OVal>),
    Obj(Vec<(String, OVal)>),
}

impl OVal {
    pub fn obj() -> Self {
        Self::Obj(Vec::new())
    }

    pub fn obj_from(entries: Vec<(impl Into<String>, OVal)>) -> Self {
        Self::Obj(entries.into_iter().map(|(k, v)| (k.into(), v)).collect())
    }

    pub fn str(s: impl Into<String>) -> Self {
        Self::Str(s.into())
    }

    pub fn opt_str(s: Option<&str>) -> Self {
        match s {
            Some(v) => Self::Str(v.to_string()),
            None => Self::Null,
        }
    }

    pub fn opt_string(s: Option<String>) -> Self {
        match s {
            Some(v) => Self::Str(v),
            None => Self::Null,
        }
    }

    pub fn set(&mut self, k: impl Into<String>, v: OVal) {
        let key = k.into();
        if let Self::Obj(entries) = self {
            if let Some((_, slot)) = entries.iter_mut().find(|(ek, _)| ek == &key) {
                *slot = v;
            } else {
                entries.push((key, v));
            }
        }
    }

    pub fn is_null(&self) -> bool {
        matches!(self, Self::Null)
    }

    pub fn get_or_null(&self, k: &str) -> &OVal {
        self.get(k).unwrap_or(&OVal::Null)
    }

    pub fn get(&self, k: &str) -> Option<&OVal> {
        match self {
            Self::Obj(entries) => entries.iter().find(|(ek, _)| ek == k).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn as_arr(&self) -> Option<&[OVal]> {
        match self {
            Self::Arr(a) => Some(a.as_slice()),
            _ => None,
        }
    }

    pub fn as_obj(&self) -> Option<&[(String, OVal)]> {
        match self {
            Self::Obj(m) => Some(m.as_slice()),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Int(n) => Some(*n as f64),
            Self::UInt(n) => Some(*n as f64),
            Self::Float(n) => Some(*n),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Int(n) => Some(*n),
            Self::UInt(n) => i64::try_from(*n).ok(),
            Self::Float(n) if n.is_finite() && n.fract() == 0.0 && *n >= i64::MIN as f64 && *n < ((1u64 << 63) as f64) => {
                Some(*n as i64)
            }
            _ => None,
        }
    }

    pub fn as_u64(&self) -> Option<u64> {
        match self {
            Self::UInt(n) => Some(*n),
            Self::Int(n) => u64::try_from(*n).ok(),
            Self::Float(n) if n.is_finite() && n.fract() == 0.0 && *n >= 0.0 && *n < (2.0 * ((1u64 << 63) as f64)) => {
                Some(*n as u64)
            }
            _ => None,
        }
    }

    pub fn is_non_negative_int(&self) -> bool {
        match self {
            Self::Int(n) => *n >= 0,
            Self::UInt(_) => true,
            Self::Float(n) => n.is_finite() && *n >= 0.0 && n.fract() == 0.0,
            _ => false,
        }
    }

    pub fn js_num_or_zero(&self) -> f64 {
        self.as_f64().filter(|n| n.is_finite()).unwrap_or(0.0)
    }

    pub fn js_to_string(&self) -> String {
        match self {
            Self::Null => "null".to_string(),
            Self::Bool(b) => if *b { "true" } else { "false" }.to_string(),
            Self::Int(n) => n.to_string(),
            Self::UInt(n) => n.to_string(),
            Self::Float(n) => format_js_f64(*n),
            Self::Str(s) => s.clone(),
            Self::Arr(items) => items.iter().map(Self::js_to_string).collect::<Vec<_>>().join(","),
            Self::Obj(_) => "[object Object]".to_string(),
        }
    }
}

/// Formats an `f64` matching ECMAScript `Number.prototype.toString()` for JSON.
pub fn format_js_f64(n: f64) -> String {
    if !n.is_finite() {
        return "null".to_string();
    }
    if n == 0.0 {
        return "0".to_string();
    }
    let abs = n.abs();
    if !(1e-6..1e21).contains(&abs) {
        let s = format!("{n:e}");
        if let Some((mant, exp)) = s.split_once('e') {
            let exp_val: i32 = exp.parse().unwrap_or(0);
            let sign = if exp_val >= 0 { "+" } else { "" };
            return format!("{mant}e{sign}{exp_val}");
        }
        return s;
    }
    if n.fract() == 0.0 && abs < 9_007_199_254_740_992.0 {
        return format!("{n:.0}");
    }
    format!("{n}")
}

/// JS `Math.round(x)` (ties toward +infinity).
pub fn js_round(x: f64) -> f64 {
    (x + 0.5).floor()
}

/// Percentage rounded to two decimals matching `Math.round((part / total) * 10000) / 100`.
pub fn pct_2dp(part: u64, total: u64) -> OVal {
    if total == 0 {
        return OVal::Int(0);
    }
    let val = js_round((part as f64 / total as f64) * 10000.0) / 100.0;
    if val.fract() == 0.0 && (0.0..=100.0).contains(&val) {
        OVal::Int(val as i64)
    } else {
        OVal::Float(val)
    }
}

pub fn format_js_string(s: &str, out: &mut String) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn write_js_json(val: &OVal, out: &mut String, indent: usize, depth: usize) {
    match val {
        OVal::Null => out.push_str("null"),
        OVal::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        OVal::Int(n) => {
            let _ = write!(out, "{n}");
        }
        OVal::UInt(n) => {
            let _ = write!(out, "{n}");
        }
        OVal::Float(n) => out.push_str(&format_js_f64(*n)),
        OVal::Str(s) => format_js_string(s, out),
        OVal::Arr(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push('[');
            if indent > 0 {
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    out.push('\n');
                    for _ in 0..((depth + 1) * indent) {
                        out.push(' ');
                    }
                    write_js_json(item, out, indent, depth + 1);
                }
                out.push('\n');
                for _ in 0..(depth * indent) {
                    out.push(' ');
                }
            } else {
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    write_js_json(item, out, 0, 0);
                }
            }
            out.push(']');
        }
        OVal::Obj(entries) => {
            if entries.is_empty() {
                out.push_str("{}");
                return;
            }
            out.push('{');
            if indent > 0 {
                for (i, (k, v)) in entries.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    out.push('\n');
                    for _ in 0..((depth + 1) * indent) {
                        out.push(' ');
                    }
                    format_js_string(k, out);
                    out.push_str(": ");
                    write_js_json(v, out, indent, depth + 1);
                }
                out.push('\n');
                for _ in 0..(depth * indent) {
                    out.push(' ');
                }
            } else {
                for (i, (k, v)) in entries.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    format_js_string(k, out);
                    out.push(':');
                    write_js_json(v, out, 0, 0);
                }
            }
            out.push('}');
        }
    }
}

/// Serializes `val` identically to `JSON.stringify(val, null, 2)`.
pub fn format_js_json(val: &OVal) -> String {
    let mut out = String::new();
    write_js_json(val, &mut out, 2, 0);
    out
}

/// Serializes `val` identically to `JSON.stringify(val)`.
pub fn format_js_json_compact(val: &OVal) -> String {
    let mut out = String::new();
    write_js_json(val, &mut out, 0, 0);
    out
}

/// Parses JSON preserving object key insertion order and JS duplicate-key semantics.
pub fn parse_ordered_json(input: &str) -> Result<OVal, String> {
    let src = input.strip_prefix('\u{feff}').unwrap_or(input);
    let mut p = JsonParser {
        bytes: src.as_bytes(),
        pos: 0,
    };
    p.skip_ws();
    let val = p.parse_value(0)?;
    p.skip_ws();
    if p.pos != p.bytes.len() {
        return Err(format!("trailing bytes at offset {}", p.pos));
    }
    Ok(val)
}

pub fn read_ordered_json(path: &Path) -> Result<(Vec<u8>, OVal), String> {
    let raw = fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let text = std::str::from_utf8(&raw)
        .map_err(|e| format!("invalid UTF-8 in {}: {e}", path.display()))?;
    let val = parse_ordered_json(text)
        .map_err(|e| format!("cannot parse {}: {e}", path.display()))?;
    Ok((raw, val))
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() {
            match self.bytes[self.pos] {
                b' ' | b'\t' | b'\r' | b'\n' => self.pos += 1,
                _ => break,
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn expect_bytes(&mut self, lit: &[u8]) -> Result<(), String> {
        if self.bytes[self.pos..].starts_with(lit) {
            self.pos += lit.len();
            Ok(())
        } else {
            Err(format!(
                "expected {} at offset {}",
                String::from_utf8_lossy(lit),
                self.pos
            ))
        }
    }

    fn parse_value(&mut self, depth: usize) -> Result<OVal, String> {
        if depth > 256 {
            return Err("JSON nesting too deep".to_string());
        }
        self.skip_ws();
        match self.peek() {
            Some(b'n') => {
                self.expect_bytes(b"null")?;
                Ok(OVal::Null)
            }
            Some(b't') => {
                self.expect_bytes(b"true")?;
                Ok(OVal::Bool(true))
            }
            Some(b'f') => {
                self.expect_bytes(b"false")?;
                Ok(OVal::Bool(false))
            }
            Some(b'"') => Ok(OVal::Str(self.parse_string()?)),
            Some(b'[') => self.parse_array(depth + 1),
            Some(b'{') => self.parse_object(depth + 1),
            Some(b'-' | b'0'..=b'9') => self.parse_number(),
            Some(b) => Err(format!("unexpected byte 0x{b:02x} at offset {}", self.pos)),
            None => Err("unexpected EOF".to_string()),
        }
    }

    fn parse_hex4(&mut self) -> Result<u16, String> {
        if self.pos + 4 > self.bytes.len() {
            return Err(format!("truncated unicode escape at offset {}", self.pos));
        }
        let s = std::str::from_utf8(&self.bytes[self.pos..self.pos + 4])
            .map_err(|_| format!("invalid unicode escape at offset {}", self.pos))?;
        self.pos += 4;
        u16::from_str_radix(s, 16)
            .map_err(|_| format!("invalid hex escape '\\u{s}' at offset {}", self.pos - 4))
    }

    fn parse_string(&mut self) -> Result<String, String> {
        self.pos += 1;
        let mut out = String::new();
        let mut chunk_start = self.pos;
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b == b'"' {
                let tail = std::str::from_utf8(&self.bytes[chunk_start..self.pos])
                    .map_err(|_| "invalid UTF-8 in JSON string".to_string())?;
                out.push_str(tail);
                self.pos += 1;
                return Ok(out);
            }
            if b == b'\\' {
                let seg = std::str::from_utf8(&self.bytes[chunk_start..self.pos])
                    .map_err(|_| "invalid UTF-8 in JSON string".to_string())?;
                out.push_str(seg);
                self.pos += 1;
                let esc = *self
                    .bytes
                    .get(self.pos)
                    .ok_or_else(|| "unterminated escape sequence".to_string())?;
                self.pos += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\u{08}'),
                    b'f' => out.push('\u{0c}'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let code = self.parse_hex4()?;
                        if (0xD800..=0xDBFF).contains(&code) {
                            self.expect_bytes(b"\\u")?;
                            let low = self.parse_hex4()?;
                            if !(0xDC00..=0xDFFF).contains(&low) {
                                return Err("invalid low surrogate".to_string());
                            }
                            let cp = 0x10000
                                + (((code as u32 - 0xD800) << 10) | (low as u32 - 0xDC00));
                            let ch = char::from_u32(cp)
                                .ok_or_else(|| "invalid unicode scalar value".to_string())?;
                            out.push(ch);
                        } else if (0xDC00..=0xDFFF).contains(&code) {
                            return Err("unexpected low surrogate".to_string());
                        } else {
                            let ch = char::from_u32(code as u32)
                                .ok_or_else(|| "invalid unicode scalar value".to_string())?;
                            out.push(ch);
                        }
                    }
                    other => {
                        return Err(format!(
                            "invalid escape '\\{}' at offset {}",
                            other as char,
                            self.pos - 1
                        ));
                    }
                }
                chunk_start = self.pos;
            } else if b < 0x20 {
                return Err(format!("unescaped control char 0x{b:02x} at offset {}", self.pos));
            } else {
                self.pos += 1;
            }
        }
        Err("unterminated JSON string".to_string())
    }

    fn parse_array(&mut self, depth: usize) -> Result<OVal, String> {
        self.pos += 1;
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(OVal::Arr(items));
        }
        loop {
            items.push(self.parse_value(depth)?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                    self.skip_ws();
                }
                Some(b']') => {
                    self.pos += 1;
                    return Ok(OVal::Arr(items));
                }
                _ => return Err(format!("expected ',' or ']' at offset {}", self.pos)),
            }
        }
    }

    fn parse_object(&mut self, depth: usize) -> Result<OVal, String> {
        self.pos += 1;
        let mut entries: Vec<(String, OVal)> = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(OVal::Obj(entries));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return Err(format!("expected object key string at offset {}", self.pos));
            }
            let key = self.parse_string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(format!("expected ':' at offset {}", self.pos));
            }
            self.pos += 1;
            let val = self.parse_value(depth)?;
            if let Some((_, slot)) = entries.iter_mut().find(|(ek, _)| ek == &key) {
                *slot = val;
            } else {
                entries.push((key, val));
            }
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                    self.skip_ws();
                }
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(OVal::Obj(entries));
                }
                _ => return Err(format!("expected ',' or '}}' at offset {}", self.pos)),
            }
        }
    }

    fn parse_number(&mut self) -> Result<OVal, String> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => self.pos += 1,
            Some(b'1'..=b'9') => {
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return Err(format!("invalid number at offset {start}")),
        }
        let mut is_float = false;
        if self.peek() == Some(b'.') {
            is_float = true;
            self.pos += 1;
            let dstart = self.pos;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
            if self.pos == dstart {
                return Err(format!("invalid fraction at offset {start}"));
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            is_float = true;
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            let estart = self.pos;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
            if self.pos == estart {
                return Err(format!("invalid exponent at offset {start}"));
            }
        }
        let raw = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| "invalid UTF-8 in number".to_string())?;
        if !is_float {
            if let Ok(i) = raw.parse::<i64>() {
                return Ok(OVal::Int(i));
            }
            if let Ok(u) = raw.parse::<u64>() {
                return Ok(OVal::UInt(u));
            }
        }
        let f: f64 = raw
            .parse()
            .map_err(|_| format!("invalid float '{raw}' at offset {start}"))?;
        if f.is_finite() && f.fract() == 0.0 && f.abs() < 9_007_199_254_740_992.0 && !is_float {
            return Ok(OVal::Int(f as i64));
        }
        Ok(OVal::Float(f))
    }
}

/// Formats an unsigned integer with comma thousands separators (`1,234`).
pub fn fmt_num(value: u64) -> String {
    let s = value.to_string();
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len + len / 3);
    for (i, &b) in bytes.iter().enumerate() {
        if i > 0 && (len - i) % 3 == 0 {
            out.push(',');
        }
        out.push(b as char);
    }
    out
}

/// Compares two strings in UTF-16 code-unit order (matching JS `<` / `>`).
pub fn cmp_js_str(a: &str, b: &str) -> std::cmp::Ordering {
    let mut ia = a.encode_utf16();
    let mut ib = b.encode_utf16();
    loop {
        match (ia.next(), ib.next()) {
            (Some(x), Some(y)) => {
                if x != y {
                    return x.cmp(&y);
                }
            }
            (None, Some(_)) => return std::cmp::Ordering::Less,
            (Some(_), None) => return std::cmp::Ordering::Greater,
            (None, None) => return std::cmp::Ordering::Equal,
        }
    }
}

/// Finds the first differing 1-indexed line between `expected` and `actual`.
pub fn first_diff(expected: &str, actual: &str) -> (usize, String, String) {
    let e: Vec<&str> = expected.split('\n').collect();
    let a: Vec<&str> = actual.split('\n').collect();
    let n = e.len().max(a.len());
    for i in 0..n {
        let ev = e.get(i).copied();
        let av = a.get(i).copied();
        if ev != av {
            return (
                i + 1,
                ev.unwrap_or("<EOF>").to_string(),
                av.unwrap_or("<EOF>").to_string(),
            );
        }
    }
    (0, String::new(), String::new())
}

/// Escapes markdown table cell delimiters and flattens line breaks.
pub fn md_cell(value: &str) -> String {
    value
        .replace('|', "\\|")
        .replace("\r\n", " ")
        .replace('\n', " ")
        .replace('\r', " ")
}

/// Truncates a string to `max` chars with ASCII `...`, matching JS `truncate`.
pub fn truncate_chars(value: &str, max: usize) -> String {
    let count = value.chars().count();
    if count <= max {
        return value.to_string();
    }
    let keep = max.saturating_sub(1);
    let mut out: String = value.chars().take(keep).collect();
    out.push_str("...");
    out
}

/// Returns repo-relative forward-slash display path when inside `repo_root`.
pub fn rel_display(repo_root: &Path, path: &Path) -> String {
    match path.strip_prefix(repo_root) {
        Ok(rel) if !rel.as_os_str().is_empty() => rel.to_string_lossy().replace('\\', "/"),
        _ => path.to_string_lossy().replace('\\', "/"),
    }
}

/// Resolves the repository root from the current directory (or walks upward to `Cargo.toml` + `verification/c4`).
pub fn resolve_repo_root() -> Result<std::path::PathBuf, String> {
    let cwd = std::env::current_dir().map_err(|e| format!("cannot get cwd: {e}"))?;
    let mut cur = cwd.as_path();
    loop {
        if cur.join("Cargo.toml").is_file() && cur.join("verification/c4").is_dir() {
            return Ok(cur.to_path_buf());
        }
        match cur.parent() {
            Some(parent) => cur = parent,
            None => return Ok(cwd),
        }
    }
}
