//! Local wall-clock day/night helpers mirroring C4 `GameTime.isNight()`.
//!
//! The game clock runs a 4-hour real day with 10-second game minutes; night is
//! the first 60 game minutes (local 00:00-01:00 of each 4-hour cycle). The
//! local UTC offset is read from `TZ` (when set) before `/etc/localtime` (TZif), with UTC as fallback,
//! so no unsafe libc calls or external time crates are needed.

use std::path::Path;
use std::sync::OnceLock;

const GAME_DAY_MS: i64 = 86_400_000;
const GAME_CYCLE_MS: i64 = 4 * 60 * 60 * 1000;
const GAME_MINUTE_MS: i64 = 10_000;
/// Zaken's door (`Devil_006`, ID `21240006`) open window at the start of night:
/// 120 real seconds (12 game minutes, `00:00..00:12` in each 4-hour cycle).
pub(super) const ZAKEN_DOOR_OPEN_WINDOW_MS: i64 = 120_000;

/// JS `GameTime.isNight(Date.now())` at the given epoch milliseconds.
pub(super) fn is_game_night(unix_ms: i64) -> bool {
    game_is_night(unix_ms, local_utc_offset_seconds(unix_ms / 1000))
}

/// `GameTime.isNight` for an explicit UTC offset in seconds.
pub(super) fn game_is_night(unix_ms: i64, offset_secs: i32) -> bool {
    let (_, _, is_night) = game_clock_hm_and_night_with_offset(unix_ms, offset_secs);
    is_night
}

/// Returns `true` when Zaken's door (`Devil_006`, ID `21240006`) is within its
/// canonical C4 open window (the first 2 real minutes / 12 game minutes after
/// game midnight `00:00`).
pub(super) fn is_zaken_door_open(unix_ms: i64) -> bool {
    is_zaken_door_open_with_offset(unix_ms, local_utc_offset_seconds(unix_ms / 1000))
}

/// `is_zaken_door_open` for an explicit UTC offset in seconds.
pub(super) fn is_zaken_door_open_with_offset(unix_ms: i64, offset_secs: i32) -> bool {
    let local_ms = unix_ms.saturating_add(i64::from(offset_secs) * 1000);
    let since_midnight = local_ms.rem_euclid(GAME_DAY_MS);
    let in_cycle = since_midnight.rem_euclid(GAME_CYCLE_MS);
    in_cycle < ZAKEN_DOOR_OPEN_WINDOW_MS
}

/// Returns `(hour, minute, is_night)` in the local game clock cycle matching `is_game_night`.
pub(super) fn game_clock_hm_and_night(unix_ms: i64) -> (i64, i64, bool) {
    game_clock_hm_and_night_with_offset(unix_ms, local_utc_offset_seconds(unix_ms / 1000))
}

fn game_clock_hm_and_night_with_offset(unix_ms: i64, offset_secs: i32) -> (i64, i64, bool) {
    let local_ms = unix_ms.saturating_add(i64::from(offset_secs) * 1000);
    let since_midnight = local_ms.rem_euclid(GAME_DAY_MS);
    let in_cycle = since_midnight.rem_euclid(GAME_CYCLE_MS);
    let game_minute = (in_cycle / GAME_MINUTE_MS) % 1440;
    (
        game_minute / 60,
        game_minute % 60,
        l2_world_data::spawn::is_night_game_minute(game_minute),
    )
}

#[derive(Clone, Debug, Default)]
struct LocalTimezone {
    transitions: Vec<i64>,
    offsets: Vec<i32>,
    default_offset: i32,
}

static LOCAL_TIMEZONE: OnceLock<LocalTimezone> = OnceLock::new();

fn local_utc_offset_seconds(epoch_secs: i64) -> i32 {
    let tz = LOCAL_TIMEZONE.get_or_init(load_local_timezone);
    let index = tz.transitions.partition_point(|&at| at <= epoch_secs);
    if index == 0 {
        tz.default_offset
    } else {
        tz.offsets
            .get(index - 1)
            .copied()
            .unwrap_or(tz.default_offset)
    }
}

fn is_explicit_utc_tz(raw: &str) -> bool {
    raw.eq_ignore_ascii_case("UTC")
        || raw.eq_ignore_ascii_case("UTC0")
        || raw.eq_ignore_ascii_case("GMT")
        || raw.eq_ignore_ascii_case("GMT0")
        || raw.eq_ignore_ascii_case("Etc/UTC")
        || raw.eq_ignore_ascii_case("Etc/GMT")
}

fn load_local_timezone() -> LocalTimezone {
    let tz_env = std::env::var("TZ").ok();
    load_local_timezone_from(tz_env.as_deref())
}

fn load_local_timezone_from(tz_env: Option<&str>) -> LocalTimezone {
    load_local_timezone_from_with_fallback(tz_env, Path::new("/etc/localtime"))
}

fn load_local_timezone_from_with_fallback(
    tz_env: Option<&str>,
    localtime_path: &Path,
) -> LocalTimezone {
    let bytes = match tz_env
        .map(|tz| tz.trim().trim_start_matches(':'))
        .filter(|raw| !raw.is_empty())
    {
        Some(raw) if is_explicit_utc_tz(raw) => return LocalTimezone::default(),
        Some(raw) => {
            let primary = if Path::new(raw).is_absolute() {
                std::fs::read(raw).ok()
            } else {
                std::fs::read(format!("/usr/share/zoneinfo/{raw}")).ok()
            };
            primary.or_else(|| std::fs::read(localtime_path).ok())
        }
        None => std::fs::read(localtime_path).ok(),
    };
    bytes.as_deref().and_then(parse_tzif).unwrap_or_default()
}

/// Pure-safe TZif (v1/v2/v3/v4) parser returning transitions and offsets.
fn parse_tzif(bytes: &[u8]) -> Option<LocalTimezone> {
    if bytes.len() < 44 || &bytes[0..4] != b"TZif" {
        return None;
    }
    let read_u32 = |at: usize| -> Option<usize> {
        let raw = bytes.get(at..at + 4)?;
        Some(u32::from_be_bytes([raw[0], raw[1], raw[2], raw[3]]) as usize)
    };
    let (header_at, time_size) = if matches!(bytes[4], b'2' | b'3' | b'4') {
        let isutcnt = read_u32(20)?;
        let isstdcnt = read_u32(24)?;
        let leapcnt = read_u32(28)?;
        let timecnt = read_u32(32)?;
        let typecnt = read_u32(36)?;
        let charcnt = read_u32(40)?;
        let v1_size = timecnt
            .checked_mul(5)?
            .checked_add(typecnt.checked_mul(6)?)?
            .checked_add(charcnt)?
            .checked_add(leapcnt.checked_mul(8)?)?
            .checked_add(isstdcnt)?
            .checked_add(isutcnt)?;
        let second = 44usize.checked_add(v1_size)?;
        if bytes.get(second..second + 4) != Some(b"TZif") {
            return None;
        }
        (second, 8usize)
    } else {
        (0usize, 4usize)
    };

    let isutcnt = read_u32(header_at + 20)?;
    let isstdcnt = read_u32(header_at + 24)?;
    let leapcnt = read_u32(header_at + 28)?;
    let timecnt = read_u32(header_at + 32)?;
    let typecnt = read_u32(header_at + 36)?;
    let charcnt = read_u32(header_at + 40)?;
    let transitions_at = header_at.checked_add(44)?;
    let indices_at = transitions_at.checked_add(timecnt.checked_mul(time_size)?)?;
    let types_at = indices_at.checked_add(timecnt)?;
    let block_end = types_at
        .checked_add(typecnt.checked_mul(6)?)?
        .checked_add(charcnt)?
        .checked_add(leapcnt.checked_mul(12)?)?
        .checked_add(isstdcnt)?
        .checked_add(isutcnt)?;
    if block_end > bytes.len() || typecnt == 0 {
        return None;
    }

    let mut type_offsets = Vec::with_capacity(typecnt);
    let mut type_is_dst = Vec::with_capacity(typecnt);
    for i in 0..typecnt {
        let at = types_at + i * 6;
        let raw = bytes.get(at..at + 4)?;
        type_offsets.push(i32::from_be_bytes([raw[0], raw[1], raw[2], raw[3]]));
        type_is_dst.push(*bytes.get(at + 4)? != 0);
    }
    let mut transitions = Vec::with_capacity(timecnt);
    let mut offsets = Vec::with_capacity(timecnt);
    for i in 0..timecnt {
        let at = transitions_at + i * time_size;
        let when = if time_size == 8 {
            let raw = bytes.get(at..at + 8)?;
            i64::from_be_bytes([
                raw[0], raw[1], raw[2], raw[3], raw[4], raw[5], raw[6], raw[7],
            ])
        } else {
            let raw = bytes.get(at..at + 4)?;
            i64::from(i32::from_be_bytes([raw[0], raw[1], raw[2], raw[3]]))
        };
        let type_index = usize::from(*bytes.get(indices_at + i)?);
        transitions.push(when);
        offsets.push(type_offsets.get(type_index).copied().unwrap_or(0));
    }
    let default_offset = type_offsets
        .iter()
        .enumerate()
        .find_map(|(idx, offset)| (!type_is_dst[idx]).then_some(*offset))
        .or_else(|| type_offsets.first().copied())
        .unwrap_or(0);
    Some(LocalTimezone {
        transitions,
        offsets,
        default_offset,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_clock_night_windows_match_js_game_time() {
        // 2026-12-15 00:00 local at UTC+2 (2026-12-14 22:00 UTC).
        let local_midnight = 1_797_285_600_000i64;
        let offset = 2 * 3600;
        // 00:10 local => game minute 60 => night.
        assert!(game_is_night(local_midnight + 10 * 60_000, offset));
        // 01:00 local => game minute 360 => day.
        assert!(!game_is_night(local_midnight + 60 * 60_000, offset));
        // 04:30 local => second 4-hour cycle, game minute 30 => night again.
        assert!(game_is_night(
            local_midnight + 4 * 3_600_000 + 30 * 60_000,
            offset
        ));
        // 05:00 local => day.
        assert!(!game_is_night(local_midnight + 5 * 3_600_000, offset));
        // 16:40 local => cycle minute 40 => night; 18:00 local => day.
        assert!(game_is_night(
            local_midnight + 16 * 3_600_000 + 40 * 60_000,
            offset
        ));
        assert!(!game_is_night(local_midnight + 18 * 3_600_000, offset));
        // Negative control: UTC offset changes the local clock window.
        assert!(!game_is_night(local_midnight, 0)); // 22:00 UTC => cycle minute 120 => day
        assert!(game_is_night(local_midnight + 2 * 3_600_000, 0)); // 00:00 UTC => night
        // Real local offset parsing never panics and yields a plausible range.
        let parsed = local_utc_offset_seconds(local_midnight / 1000);
        assert!((-14 * 3600..=14 * 3600).contains(&parsed));
    }

    #[test]
    fn zaken_door_open_window_matches_midnight_schedule() {
        assert_eq!(ZAKEN_DOOR_OPEN_WINDOW_MS, 12 * GAME_MINUTE_MS);
        // 2026-12-15 00:00 local at UTC+2 (2026-12-14 22:00 UTC).
        let local_midnight = 1_797_285_600_000i64;
        let offset = 2 * 3600;

        // Negative control: 1ms before midnight (end of previous cycle day).
        assert!(!is_zaken_door_open_with_offset(local_midnight - 1, offset));
        // Positive controls: [00:00:00.000, 00:02:00.000) local = game minutes 0..12.
        assert!(is_zaken_door_open_with_offset(local_midnight, offset));
        assert!(is_zaken_door_open_with_offset(local_midnight + 60_000, offset));
        assert!(is_zaken_door_open_with_offset(
            local_midnight + ZAKEN_DOOR_OPEN_WINDOW_MS - 1,
            offset
        ));
        // Negative controls: exact close boundary (00:12 game time), later night, day, and pre-wrap.
        assert!(!is_zaken_door_open_with_offset(
            local_midnight + ZAKEN_DOOR_OPEN_WINDOW_MS,
            offset
        ));
        assert!(!is_zaken_door_open_with_offset(
            local_midnight + 30 * 60_000,
            offset
        ));
        assert!(!is_zaken_door_open_with_offset(
            local_midnight + 60 * 60_000,
            offset
        ));
        assert!(!is_zaken_door_open_with_offset(
            local_midnight + GAME_CYCLE_MS - 1,
            offset
        ));
        // Positive control: next 4-hour cycle midnight reopens; closes after 120s.
        assert!(is_zaken_door_open_with_offset(
            local_midnight + GAME_CYCLE_MS,
            offset
        ));
        assert!(!is_zaken_door_open_with_offset(
            local_midnight + GAME_CYCLE_MS + ZAKEN_DOOR_OPEN_WINDOW_MS,
            offset
        ));
        // Negative control: UTC offset shifts the window.
        assert!(!is_zaken_door_open_with_offset(local_midnight, 0));
        assert!(is_zaken_door_open_with_offset(
            local_midnight + 2 * 3_600_000,
            0
        ));
    }

    fn offset_at(tz: &LocalTimezone, epoch_secs: i64) -> i32 {
        let index = tz.transitions.partition_point(|&at| at <= epoch_secs);
        if index == 0 {
            tz.default_offset
        } else {
            tz.offsets.get(index - 1).copied().unwrap_or(tz.default_offset)
        }
    }

    fn synthetic_tzif_v2(offset_secs: i32) -> Vec<u8> {
        fn push_header(out: &mut Vec<u8>) {
            out.extend_from_slice(b"TZif");
            out.push(b'2');
            out.extend_from_slice(&[0u8; 15]);
            for value in [0u32, 0, 0, 1, 1, 1] {
                out.extend_from_slice(&value.to_be_bytes());
            }
        }
        let mut out = Vec::new();
        push_header(&mut out);
        // v1 block: one 32-bit transition at 0 -> type 0.
        out.extend_from_slice(&0i32.to_be_bytes());
        out.push(0);
        out.extend_from_slice(&offset_secs.to_be_bytes());
        out.push(0);
        out.push(0);
        out.push(b'X');
        push_header(&mut out);
        // v2 block: one 64-bit transition at 0 -> type 0.
        out.extend_from_slice(&0i64.to_be_bytes());
        out.push(0);
        out.extend_from_slice(&offset_secs.to_be_bytes());
        out.push(0);
        out.push(0);
        out.push(b'X');
        out
    }

    #[test]
    fn tzif_parser_reads_v2_transitions_and_offsets() {
        let tz = parse_tzif(&synthetic_tzif_v2(7200)).expect("parse synthetic TZif");
        assert_eq!(tz.transitions, vec![0]);
        assert_eq!(tz.offsets, vec![7200]);
        assert_eq!(tz.default_offset, 7200);
        assert!(parse_tzif(b"not tzif").is_none());
        // System zoneinfo parses too when present.
        if let Ok(bytes) = std::fs::read("/etc/localtime") {
            if let Some(real) = parse_tzif(&bytes) {
                assert!(real.transitions.is_empty() || !real.offsets.is_empty());
            }
        }
    }

    #[test]
    fn tz_env_overrides_localtime_and_empty_falls_back() {
        let tmp_path = std::env::temp_dir().join(format!(
            "l2solo-world-time-tzif-{}.tzif",
            std::process::id()
        ));
        std::fs::write(&tmp_path, synthetic_tzif_v2(25_200)).expect("write synthetic TZif");
        let path_str = tmp_path.to_str().expect("utf-8 temp path").to_string();
        let colon_path = format!(":{path_str}");

        let tz_override = load_local_timezone_from(Some(&path_str));
        let tz_colon = load_local_timezone_from(Some(&colon_path));
        let tz_utc = load_local_timezone_from(Some("UTC"));
        let tz_empty = load_local_timezone_from(Some(""));
        let tz_none = load_local_timezone_from(None);
        let _ = std::fs::remove_file(&tmp_path);

        assert_eq!(offset_at(&tz_override, 1_797_372_000), 25_200);
        assert_eq!(offset_at(&tz_colon, 1_797_372_000), 25_200);
        assert_eq!(offset_at(&tz_utc, 1_797_372_000), 0);
        assert_eq!(
            offset_at(&tz_empty, 1_797_372_000),
            offset_at(&tz_none, 1_797_372_000)
        );
    }

    #[test]
    fn explicit_utc_and_paths_override_non_utc_localtime() {
        let pid = std::process::id();
        let localtime_path =
            std::env::temp_dir().join(format!("l2solo-world-time-localtime-{pid}.tzif"));
        let override_path =
            std::env::temp_dir().join(format!("l2solo-world-time-override-{pid}.tzif"));
        std::fs::write(&localtime_path, synthetic_tzif_v2(10_800))
            .expect("write synthetic localtime TZif");
        std::fs::write(&override_path, synthetic_tzif_v2(25_200))
            .expect("write synthetic override TZif");
        let path_str = override_path.to_str().expect("utf-8 temp path").to_string();
        let colon_path = format!(":{path_str}");

        let utc_cases = [
            "UTC", "utc", "UTC0", "utc0", "GMT", "gmt", "GMT0", "Etc/UTC", "etc/utc", "Etc/GMT",
            "etc/gmt", ":UTC", "  UTC0  ",
        ];
        let utc_offsets: Vec<_> = utc_cases
            .iter()
            .map(|tz| {
                (
                    *tz,
                    offset_at(
                        &load_local_timezone_from_with_fallback(Some(tz), &localtime_path),
                        1_797_372_000,
                    ),
                )
            })
            .collect();
        let tz_override = load_local_timezone_from_with_fallback(Some(&path_str), &localtime_path);
        let tz_colon = load_local_timezone_from_with_fallback(Some(&colon_path), &localtime_path);
        let tz_empty = load_local_timezone_from_with_fallback(Some(""), &localtime_path);
        let tz_colon_empty = load_local_timezone_from_with_fallback(Some(":"), &localtime_path);
        let tz_none = load_local_timezone_from_with_fallback(None, &localtime_path);
        let missing_path = std::env::temp_dir().join(format!("l2solo-world-time-missing-{pid}.tzif"));
        let missing_str = missing_path.to_str().expect("utf-8 missing path");
        let tz_missing_abs =
            load_local_timezone_from_with_fallback(Some(missing_str), &localtime_path);
        let _ = std::fs::remove_file(&override_path);
        let _ = std::fs::remove_file(&localtime_path);

        for (tz, offset) in utc_offsets {
            assert_eq!(offset, 0, "expected UTC offset 0 for TZ={tz:?}");
        }
        assert_eq!(offset_at(&tz_override, 1_797_372_000), 25_200);
        assert_eq!(offset_at(&tz_colon, 1_797_372_000), 25_200);
        // Positive controls: empty / ":" / None / missing absolute path fall back to non-UTC localtime.
        assert_eq!(offset_at(&tz_empty, 1_797_372_000), 10_800);
        assert_eq!(offset_at(&tz_colon_empty, 1_797_372_000), 10_800);
        assert_eq!(offset_at(&tz_none, 1_797_372_000), 10_800);
        assert_eq!(offset_at(&tz_missing_abs, 1_797_372_000), 10_800);
    }
}
