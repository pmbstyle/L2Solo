//! C4 clan rules: member limits, clan name normalization and validation.

/// Maximum members permitted at a given clan level (C4 rules).
///
/// Mirrors `ClanRules.memberLimit`:
/// - `<= 0` -> 10
/// - `1` -> 15
/// - `2` -> 20
/// - `3` -> 30
/// - `>= 4` (or non-matching / NaN) -> 40
#[inline]
pub fn member_limit(level: f64) -> u32 {
    if level <= 0.0 {
        10
    } else if level == 1.0 {
        15
    } else if level == 2.0 {
        20
    } else if level == 3.0 {
        30
    } else {
        40
    }
}

/// Trims leading/trailing whitespace matching JS `String.prototype.trim()` (including BOM `\u{FEFF}`).
#[inline]
pub fn normalize_name(name: &str) -> &str {
    name.trim_matches(|c: char| c.is_whitespace() || c == '\u{FEFF}')
}

/// Validates a clan name against C4 rules (`2..=16` ASCII alphanumeric chars).
pub fn validate_clan_name(name: &str) -> Result<String, &'static str> {
    let value = normalize_name(name);
    let utf16_len = value.encode_utf16().count();
    if utf16_len < 2 {
        return Err("name_too_short");
    }
    if utf16_len > 16 {
        return Err("name_too_long");
    }
    if !value.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err("name_invalid");
    }
    Ok(value.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn member_limits_match_c4() {
        assert_eq!(member_limit(-1.0), 10);
        assert_eq!(member_limit(0.0), 10);
        assert_eq!(member_limit(1.0), 15);
        assert_eq!(member_limit(2.0), 20);
        assert_eq!(member_limit(3.0), 30);
        assert_eq!(member_limit(4.0), 40);
        assert_eq!(member_limit(5.0), 40);
        assert_eq!(member_limit(f64::NAN), 40);
    }

    #[test]
    fn clan_name_validation() {
        assert_eq!(validate_clan_name(" a "), Err("name_too_short"));
        assert_eq!(
            validate_clan_name("abcdefghijklmnopq"),
            Err("name_too_long")
        );
        assert_eq!(validate_clan_name("Clan_1"), Err("name_invalid"));
        assert_eq!(validate_clan_name("  Alpha01  "), Ok("Alpha01".to_string()));
    }
}
