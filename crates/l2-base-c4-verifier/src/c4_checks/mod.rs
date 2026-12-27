#![forbid(unsafe_code)]
//! Native safe-Rust ports of the C4 verification & data-audit checks
//! (depth matrix, economy no-arbitrage, D2 item/inventory integrity,
//! D2-11 reconciliation, cross-cutting catalog, reference status guard,
//! and runtime target matrix).

use std::collections::HashSet;
use std::fs;
use std::path::Path;

pub mod catalog_dump;
pub mod crosscutting_catalog;
pub mod crosscutting_data;
pub mod d2_reconciliation;
pub mod depth_matrix;
pub mod economy_no_arbitrage;
pub mod eval_formulas;
pub mod item_inventory;
pub mod reference_status;
pub mod runtime_target_matrix;
pub mod runtime_target_patterns;
pub mod runtime_target_selftest;
pub mod true_c4_audit;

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

/// Computes the lowercase hex SHA-256 digest of `data` (FIPS 180-4).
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
    let mut padded = Vec::with_capacity(data.len() + 72);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    let mut w = [0u32; 64];
    for chunk in padded.chunks_exact(64) {
        for (i, slot) in w.iter_mut().take(16).enumerate() {
            let off = i * 4;
            *slot = u32::from_be_bytes([chunk[off], chunk[off + 1], chunk[off + 2], chunk[off + 3]]);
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
        use std::fmt::Write;
        let _ = write!(&mut out, "{word:08x}");
    }
    out
}

pub fn sha256_file_hex(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    Ok(sha256_hex(&bytes))
}

// ---------------------------------------------------------------------------
// Ordered JSON AST (preserves object insertion order for byte-exact parity
// with JS `JSON.stringify(value, null, 2) + "\n"` without extra Cargo deps).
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

    pub fn arr() -> Self {
        Self::Arr(Vec::new())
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

    /// Inserts or replaces key `k` preserving original position if already present.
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

    pub fn remove_key(&mut self, k: &str) -> Option<OVal> {
        if let Self::Obj(entries) = self {
            if let Some(pos) = entries.iter().position(|(ek, _)| ek == k) {
                return Some(entries.remove(pos).1);
            }
        }
        None
    }

    pub fn get(&self, k: &str) -> Option<&OVal> {
        match self {
            Self::Obj(entries) => entries.iter().find(|(ek, _)| ek == k).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn get_mut(&mut self, k: &str) -> Option<&mut OVal> {
        match self {
            Self::Obj(entries) => entries.iter_mut().find(|(ek, _)| ek == k).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn has_key(&self, k: &str) -> bool {
        self.get(k).is_some()
    }

    pub fn is_null(&self) -> bool {
        matches!(self, Self::Null)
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

    pub fn as_arr_mut(&mut self) -> Option<&mut Vec<OVal>> {
        match self {
            Self::Arr(a) => Some(a),
            _ => None,
        }
    }

    pub fn as_obj(&self) -> Option<&[(String, OVal)]> {
        match self {
            Self::Obj(m) => Some(m.as_slice()),
            _ => None,
        }
    }

    pub fn as_obj_mut(&mut self) -> Option<&mut Vec<(String, OVal)>> {
        match self {
            Self::Obj(m) => Some(m),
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
            Self::Float(n) => f64_to_i64_exact(*n),
            _ => None,
        }
    }

    pub fn as_u64(&self) -> Option<u64> {
        match self {
            Self::UInt(n) => Some(*n),
            Self::Int(n) => u64::try_from(*n).ok(),
            Self::Float(n) => f64_to_u64_exact(*n),
            _ => None,
        }
    }

    pub fn is_obj(&self) -> bool {
        matches!(self, Self::Obj(_))
    }

    pub fn is_arr(&self) -> bool {
        matches!(self, Self::Arr(_))
    }

    /// JavaScript `Boolean(value)` truthiness for JSON values.
    pub fn js_truthy(&self) -> bool {
        match self {
            Self::Null => false,
            Self::Bool(b) => *b,
            Self::Int(n) => *n != 0,
            Self::UInt(n) => *n != 0,
            Self::Float(n) => *n != 0.0 && !n.is_nan(),
            Self::Str(s) => !s.is_empty(),
            Self::Arr(_) | Self::Obj(_) => true,
        }
    }

    /// JavaScript `String(value)` coercion for primitives used in messages/markdown.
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
    if abs >= 1e21 || abs < 1e-6 {
        let s = format!("{n:e}");
        if let Some((mant, exp)) = s.split_once('e') {
            let exp_val: i32 = exp.parse().unwrap_or(0);
            let sign = if exp_val >= 0 { "+" } else { "" };
            return format!("{mant}e{sign}{exp_val}");
        }
        return s;
    }
    if n.fract() == 0.0 && abs < 9_007_199_254_740_992.0 {
        return format!("{:.0}", n);
    }
    format!("{n}")
}

/// Quotes and escapes a string matching ECMAScript `JSON.stringify`.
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
                use std::fmt::Write;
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
            use std::fmt::Write;
            let _ = write!(out, "{n}");
        }
        OVal::UInt(n) => {
            use std::fmt::Write;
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

/// Key-sorted JSON serialization matching `stableStringify` in runtime-target checker.
pub fn format_js_json_stable(val: &OVal) -> String {
    let mut out = String::new();
    write_js_json_stable(val, &mut out);
    out
}

fn write_js_json_stable(val: &OVal, out: &mut String) {
    match val {
        OVal::Arr(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_js_json_stable(item, out);
            }
            out.push(']');
        }
        OVal::Obj(entries) => {
            let mut sorted: Vec<(&str, &OVal)> = entries.iter().map(|(k, v)| (k.as_str(), v)).collect();
            sorted.sort_by(|a, b| a.0.cmp(b.0));
            out.push('{');
            for (i, (k, v)) in sorted.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                format_js_string(k, out);
                out.push(':');
                write_js_json_stable(v, out);
            }
            out.push('}');
        }
        other => write_js_json(other, out, 0, 0),
    }
}

/// Strict recursive-descent JSON parser preserving object key insertion order
/// and matching JavaScript duplicate-key semantics (last value wins, keeping first key position).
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
            Err(format!("expected {} at offset {}", String::from_utf8_lossy(lit), self.pos))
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
        self.pos += 1; // opening '"'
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
        self.pos += 1; // '['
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
        self.pos += 1; // '{'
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
            // Preserve JS duplicate-key behavior (last value wins, original key slot).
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
            if raw == "-0" {
                return Ok(OVal::Float(-0.0));
            }
            if let Ok(u) = raw.parse::<u64>() {
                return Ok(OVal::UInt(u));
            }
            if let Ok(i) = raw.parse::<i64>() {
                return Ok(OVal::Int(i));
            }
        }
        let f = raw
            .parse::<f64>()
            .map_err(|e| format!("invalid number '{raw}': {e}"))?;
        if !f.is_finite() {
            return Err(format!("non-finite number '{raw}'"));
        }
        Ok(OVal::Float(f))
    }
}

/// Converts an exact finite integral `f64` in `[i64::MIN, 2^63)` to `i64`.
#[allow(clippy::cast_possible_truncation)]
pub fn f64_to_i64_exact(n: f64) -> Option<i64> {
    const I64_MIN_F64: f64 = f64::from_bits(0xc3e0_0000_0000_0000); // -2^63
    const I64_MAX_EXCL_F64: f64 = f64::from_bits(0x43e0_0000_0000_0000); // +2^63
    if n.is_finite() && n.fract() == 0.0 && (I64_MIN_F64..I64_MAX_EXCL_F64).contains(&n) {
        Some(n as i64)
    } else {
        None
    }
}

/// Converts an exact finite integral `f64` in `[0, 2^64)` to `u64`.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub fn f64_to_u64_exact(n: f64) -> Option<u64> {
    const U64_MAX_EXCL_F64: f64 = f64::from_bits(0x43f0_0000_0000_0000); // +2^64
    if n.is_finite() && n.fract() == 0.0 && (0.0..U64_MAX_EXCL_F64).contains(&n) {
        Some(n as u64)
    } else {
        None
    }
}

/// Checks equality between two `OVal`s using JavaScript `Object.is` semantics for numbers.
pub fn oval_object_is(a: &OVal, b: &OVal) -> bool {
    match (a, b) {
        (OVal::Null, OVal::Null) => true,
        (OVal::Bool(x), OVal::Bool(y)) => x == y,
        (OVal::Str(x), OVal::Str(y)) => x == y,
        (OVal::Int(x), OVal::Int(y)) => x == y,
        (OVal::UInt(x), OVal::UInt(y)) => x == y,
        (OVal::Float(x), OVal::Float(y)) => {
            if x.is_nan() && y.is_nan() {
                true
            } else {
                x.to_bits() == y.to_bits()
            }
        }
        (OVal::Int(x), OVal::UInt(y)) => u64::try_from(*x).ok() == Some(*y),
        (OVal::UInt(x), OVal::Int(y)) => u64::try_from(*y).ok() == Some(*x),
        (OVal::Arr(xs), OVal::Arr(ys)) => {
            xs.len() == ys.len() && xs.iter().zip(ys.iter()).all(|(x, y)| oval_object_is(x, y))
        }
        (OVal::Obj(xs), OVal::Obj(ys)) => {
            xs.len() == ys.len()
                && xs
                    .iter()
                    .all(|(kx, vx)| ys.iter().find(|(ky, _)| ky == kx).is_some_and(|(_, vy)| oval_object_is(vx, vy)))
        }
        (x, y) => match (x.as_f64(), y.as_f64()) {
            (Some(fx), Some(fy)) => {
                if fx == 0.0 && fy == 0.0 {
                    fx.to_bits() == fy.to_bits()
                } else {
                    fx == fy
                }
            }
            _ => false,
        },
    }
}

/// Zero-allocation deep structural equality ignoring object key order (matching `stableEqual`).
pub fn oval_stable_equal(a: &OVal, b: &OVal) -> bool {
    match (a, b) {
        (OVal::Null, OVal::Null) => true,
        (OVal::Bool(x), OVal::Bool(y)) => x == y,
        (OVal::Str(x), OVal::Str(y)) => x == y,
        (OVal::Arr(xs), OVal::Arr(ys)) => {
            xs.len() == ys.len() && xs.iter().zip(ys.iter()).all(|(x, y)| oval_stable_equal(x, y))
        }
        (OVal::Obj(xs), OVal::Obj(ys)) => {
            if xs.len() != ys.len() {
                return false;
            }
            // Fast path: keys in identical order (99.9% of cases when comparing generated vs committed).
            if xs.iter().zip(ys.iter()).all(|((kx, vx), (ky, vy))| kx == ky && oval_stable_equal(vx, vy)) {
                return true;
            }
            xs.iter().all(|(kx, vx)| {
                ys.iter()
                    .find(|(ky, _)| ky == kx)
                    .is_some_and(|(_, vy)| oval_stable_equal(vx, vy))
            })
        }
        (OVal::Int(x), OVal::Int(y)) => x == y,
        (OVal::UInt(x), OVal::UInt(y)) => x == y,
        (OVal::Int(x), OVal::UInt(y)) => u64::try_from(*x).ok() == Some(*y),
        (OVal::UInt(x), OVal::Int(y)) => u64::try_from(*y).ok() == Some(*x),
        (x, y) => match (x.as_f64(), y.as_f64()) {
            (Some(fx), Some(fy)) => format_js_f64(fx) == format_js_f64(fy),
            _ => false,
        },
    }
}

/// Returns the first structural difference between `a` and `b`, or `None`.
pub fn first_diff(a: &OVal, b: &OVal, where_path: &str) -> Option<String> {
    match (a, b) {
        (OVal::Arr(xs), OVal::Arr(ys)) => {
            if xs.len() != ys.len() {
                return Some(format!("{where_path}: length {} vs {}", xs.len(), ys.len()));
            }
            for (i, (x, y)) in xs.iter().zip(ys.iter()).enumerate() {
                if let Some(d) = first_diff(x, y, &format!("{where_path}[{i}]")) {
                    return Some(d);
                }
            }
            None
        }
        (OVal::Arr(_), _) | (_, OVal::Arr(_)) => {
            Some(format!("{where_path}: type/array mismatch"))
        }
        (OVal::Obj(xs), OVal::Obj(ys)) => {
            let mut keys: Vec<&str> = Vec::new();
            let mut seen: HashSet<&str> = HashSet::new();
            for (k, _) in xs.iter().chain(ys.iter()) {
                if seen.insert(k.as_str()) {
                    keys.push(k.as_str());
                }
            }
            keys.sort();
            for k in keys {
                let va = xs.iter().find(|(ek, _)| ek == k).map(|(_, v)| v);
                let vb = ys.iter().find(|(ek, _)| ek == k).map(|(_, v)| v);
                match (va, vb) {
                    (Some(x), Some(y)) => {
                        if let Some(d) = first_diff(x, y, &format!("{where_path}.{k}")) {
                            return Some(d);
                        }
                    }
                    (Some(x), None) => {
                        return Some(format!(
                            "{where_path}.{k}: {} vs undefined",
                            format_js_json_compact(x)
                        ));
                    }
                    (None, Some(y)) => {
                        return Some(format!(
                            "{where_path}.{k}: undefined vs {}",
                            format_js_json_compact(y)
                        ));
                    }
                    (None, None) => {}
                }
            }
            None
        }
        _ => {
            let eq = match (a.as_f64(), b.as_f64()) {
                (Some(fx), Some(fy)) => fx == fy,
                _ => a == b,
            };
            if eq {
                None
            } else {
                Some(format!(
                    "{where_path}: {} vs {}",
                    format_js_json_compact(a),
                    format_js_json_compact(b)
                ))
            }
        }
    }
}

pub fn read_text(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|e| format!("failed to read {}: {e}", path.display()))
}

pub fn read_ordered_json(path: &Path) -> Result<OVal, String> {
    let text = read_text(path)?;
    parse_ordered_json(&text).map_err(|e| format!("cannot parse JSON in {} ({e})", path.display()))
}

pub fn write_text(path: &Path, content: &str) -> Result<(), String> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
    }
    fs::write(path, content).map_err(|e| format!("failed to write {}: {e}", path.display()))
}

/// Escapes markdown table pipe characters and newlines.
pub fn escape_md(s: &str) -> String {
    s.replace('|', "\\|").replace('\n', " ")
}

/// Splits text on `\r\n` or `\n` matching JS `.split(/\r?\n/)`.
pub fn split_crlf_lines(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\r' && i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
            out.push(&s[start..i]);
            i += 2;
            start = i;
        } else if bytes[i] == b'\n' {
            out.push(&s[start..i]);
            i += 1;
            start = i;
        } else {
            i += 1;
        }
    }
    out.push(&s[start..]);
    out
}

/// Returns true for ASCII regex `\w` characters (`[A-Za-z0-9_]`).
pub fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Case-insensitive word-bounded substring search matching JS `/\bneedle\b/i`.
/// Zero-allocation case-sensitive word-bounded search (caller passes already-lowercased strings for CI).
pub fn contains_word_low(low_h: &str, low_n: &str) -> bool {
    contains_word(low_h, low_n)
}

pub fn contains_word_ci(haystack: &str, needle: &str) -> bool {
    let hb = haystack.as_bytes();
    let nb = needle.as_bytes();
    if nb.is_empty() || nb.len() > hb.len() {
        return false;
    }
    let low_h = haystack.to_ascii_lowercase();
    let low_n = needle.to_ascii_lowercase();
    contains_word(&low_h, &low_n)
}

/// Case-sensitive word-bounded substring search matching JS `/\bneedle\b/`.
pub fn contains_word(haystack: &str, needle: &str) -> bool {
    let hb = haystack.as_bytes();
    let nb = needle.as_bytes();
    if nb.is_empty() || nb.len() > hb.len() {
        return false;
    }
    let mut start = 0usize;
    while let Some(rel) = haystack[start..].find(needle) {
        let i = start + rel;
        let end = i + nb.len();
        let left_ok = i == 0 || !is_word_byte(hb[i - 1]);
        let right_ok = end == hb.len() || !is_word_byte(hb[end]);
        if left_ok && right_ok {
            return true;
        }
        start = i + 1;
        while start < hb.len() && !haystack.is_char_boundary(start) {
            start += 1;
        }
    }
    false
}

/// Matches a `^https://github.com/TON14/L2Solo/issues/[0-9]+$` URL.
pub fn is_issue_url(s: &str) -> bool {
    let prefix = "https://github.com/TON14/L2Solo/issues/";
    if let Some(rest) = s.strip_prefix(prefix) {
        !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit())
    } else {
        false
    }
}

/// Matches `^DEC-[0-9]+$`.
pub fn is_dec_id(s: &str) -> bool {
    if let Some(rest) = s.strip_prefix("DEC-") {
        !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit())
    } else {
        false
    }
}

/// Simple temp directory helper using monotonic counter + pid for selftests.
pub fn create_temp_dir(prefix: &str) -> Result<std::path::PathBuf, String> {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("{prefix}-{pid}-{nanos}-{n}"));
    fs::create_dir_all(&dir).map_err(|e| format!("failed to create temp dir {}: {e}", dir.display()))?;
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_nist_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn ordered_json_preserves_insertion_order_and_js_formatting() {
        let raw = r#"{"z":1,"a":[true,null,-0,1.0,2.5,"hi\n"]}"#;
        let parsed = parse_ordered_json(raw).expect("parse ok");
        let compact = format_js_json_compact(&parsed);
        assert_eq!(compact, r#"{"z":1,"a":[true,null,0,1,2.5,"hi\n"]}"#);
        let dup = parse_ordered_json(r#"{"a":1,"b":2,"a":3}"#).expect("dup ok");
        assert_eq!(format_js_json_compact(&dup), r#"{"a":3,"b":2}"#);
    }

    #[test]
    fn word_boundary_and_issue_url_helpers() {
        assert!(contains_word_ci("Goal v15 runtime", "goal v15"));
        assert!(!contains_word_ci("Goal v150 runtime", "goal v15"));
        assert!(is_issue_url("https://github.com/TON14/L2Solo/issues/492"));
        assert!(!is_issue_url("https://github.com/TON14/L2Solo/issues/abc"));
        assert!(is_dec_id("DEC-29"));
        assert!(!is_dec_id("DEC-"));
    }
}
