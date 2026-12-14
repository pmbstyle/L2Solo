//! 32-bit FNV-1a helpers matching JS `src/GameServer/Bot/Fnv1a.js` (`charCodeAt` / UTF-16).

pub const FNV1A_OFFSET_BASIS: u32 = 0x811c_9dc5;
pub const FNV1A_PRIME: u32 = 0x0100_0193;

/// Computes 32-bit FNV-1a over a UTF-8 string using UTF-16 code units,
/// matching JS `text.charCodeAt(i)` bit-for-bit.
pub fn fnv1a32(text: &str) -> u32 {
    let mut hash = FNV1A_OFFSET_BASIS;
    for code_unit in text.encode_utf16() {
        hash ^= code_unit as u32;
        hash = hash.wrapping_mul(FNV1A_PRIME);
    }
    hash
}

/// Appends a JSON-escaped string (matching `JSON.stringify(str)` for BMP/UTF-16) into `out`.
pub fn push_json_str(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\x08' => out.push_str("\\b"),
            '\x0c' => out.push_str("\\f"),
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

/// Formats a finite `f64` number the way `JSON.stringify` does for integer/finite JS numbers.
pub fn push_json_num(out: &mut String, n: f64) {
    use std::fmt::Write;
    if !n.is_finite() {
        out.push_str("null");
        return;
    }
    if n == 0.0 {
        out.push('0');
        return;
    }
    if n.fract() == 0.0 && n.abs() < 9_007_199_254_740_992.0 {
        let _ = write!(out, "{}", n as i64);
    } else {
        let _ = write!(out, "{n}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fnv1a32_matches_js_reference() {
        assert_eq!(fnv1a32(""), 2_166_136_261);
        assert_eq!(fnv1a32("57"), 2_330_020_773);
        assert_eq!(fnv1a32("Giran"), 486_222_094);
    }
}
