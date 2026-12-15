//! Small UTC calendar helpers (no `unsafe`, no external time crate).
//!
//! The JS dialogs format wall-clock instants with `toISOString()` (`<UTC>`) and
//! `toLocaleString()` (`<LOCAL_DATETIME>`). The wire-suite canonicalizer
//! normalizes both forms, so UTC-based formatting is sufficient and stable.

pub(super) const DAY_MS: i64 = 86_400_000;
pub(super) const HOUR_MS: i64 = 3_600_000;
pub(super) const MINUTE_MS: i64 = 60_000;

fn floor_div(a: i64, b: i64) -> i64 {
    let q = a / b;
    if (a % b != 0) && ((a < 0) != (b < 0)) {
        q - 1
    } else {
        q
    }
}

/// Days since 1970-01-01 for a UTC timestamp in milliseconds.
pub(super) fn utc_day(ms: i64) -> i64 {
    floor_div(ms, DAY_MS)
}

/// JS `Date.prototype.getDay()` convention: 0 = Sunday .. 6 = Saturday.
pub(super) fn day_of_week(ms: i64) -> i64 {
    (utc_day(ms) + 4).rem_euclid(7)
}

/// (year, month 1..12, day 1..31) from days since epoch.
pub(super) fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = if m <= 2 { y + 1 } else { y };
    (y, m, d)
}

/// `(year, month, day, hour, minute, second)` in UTC.
pub(super) fn utc_parts(ms: i64) -> (i64, u32, u32, u32, u32, u32) {
    let day = utc_day(ms);
    let (y, mo, d) = civil_from_days(day);
    let rem = ms.rem_euclid(DAY_MS);
    let h = (rem / HOUR_MS) as u32;
    let mi = ((rem % HOUR_MS) / MINUTE_MS) as u32;
    let s = ((rem % MINUTE_MS) / 1000) as u32;
    (y, mo, d, h, mi, s)
}

/// JS `Date#toISOString().replace('T',' ').slice(0,16) + ' UTC'`.
pub(super) fn format_utc_minute(ms: i64) -> String {
    let (y, mo, d, h, mi, _) = utc_parts(ms);
    format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02} UTC")
}

/// JS `new Date(ms).toLocaleString('en-US')` shape: `M/D/YYYY, h:mm:ss AM/PM`.
pub(super) fn format_local_datetime(ms: i64) -> String {
    let (y, mo, d, h, mi, s) = utc_parts(ms);
    let (h12, suffix) = match h {
        0 => (12, "AM"),
        1..=11 => (h, "AM"),
        12 => (12, "PM"),
        _ => (h - 12, "PM"),
    };
    format!("{mo}/{d}/{y}, {h12}:{mi:02}:{s:02} {suffix}")
}

/// Days since 1970-01-01 for a proleptic Gregorian civil date.
pub(super) fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Parses `YYYY-MM-DDTHH:MM:SS[.fff]Z` (or a space separator) into UTC milliseconds.
pub(super) fn parse_iso_utc(input: &str) -> Option<i64> {
    let text = input.trim();
    if text.len() < 19 {
        return None;
    }
    let y: i64 = text.get(0..4)?.parse().ok()?;
    let mo: i64 = text.get(5..7)?.parse().ok()?;
    let d: i64 = text.get(8..10)?.parse().ok()?;
    let h: i64 = text.get(11..13)?.parse().ok()?;
    let mi: i64 = text.get(14..16)?.parse().ok()?;
    let s: i64 = text.get(17..19)?.parse().ok()?;
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || s > 60 {
        return None;
    }
    let day = days_from_civil(y, mo, d);
    Some(day * DAY_MS + h * HOUR_MS + mi * MINUTE_MS + s * 1000)
}
