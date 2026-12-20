//! Pure-safe C4 world day/night period and NPC corpse decay rules.

/// Game-minute threshold separating night (`0..360`) from day (`360..1440`).
pub const SUNRISE_GAME_MINUTE: i64 = 360;
/// Minimum corpse decay time (ms) for a spoiled/sweepable corpse.
pub const SPOILED_CORPSE_TIME_MS: u64 = 30_000;
/// Retry delay (ms) after a transient NPC decay failure.
pub const DECAY_RETRY_DELAY_MS: i64 = 1_000;
/// Maximum consecutive decay failures before discarding the decay entry.
pub const MAX_DECAY_FAILURES: i64 = 3;

/// Returns `true` when `game_minute` falls in C4 night (`0..360`).
#[inline]
pub fn is_night_game_minute(game_minute: i64) -> bool {
    (0..SUNRISE_GAME_MINUTE).contains(&game_minute)
}

/// Returns whether a spawn definition with `period` (`"always"`, `"day"`, `"night"`)
/// is active during `mode` (`"day"`, `"night"`). Returns `None` for unknown inputs.
#[inline]
pub fn is_spawn_period_active(period: &str, mode: &str) -> Option<bool> {
    if !matches!(mode, "day" | "night") {
        return None;
    }
    match period {
        "always" => Some(true),
        "day" => Some(mode == "day"),
        "night" => Some(mode == "night"),
        _ => None,
    }
}

/// Advances the spawn period revision counter when `changed` is `true`.
/// Returns `(new_revision, stale_respawn_skipped)`.
#[inline]
pub fn advance_period_revision(old_revision: i64, changed: bool) -> (i64, bool) {
    if changed {
        (old_revision.saturating_add(1), true)
    } else {
        (old_revision, false)
    }
}

/// Computes effective corpse decay delay (ms), enforcing the 30s floor when `sweepable`.
#[inline]
pub fn effective_corpse_time_ms(template_ms: u64, sweepable: bool) -> u64 {
    if sweepable {
        template_ms.max(SPOILED_CORPSE_TIME_MS)
    } else {
        template_ms
    }
}

/// Policy decision after `failures` consecutive decay attempts.
/// Returns `("retry", 1000)` or `("discard", 0)`.
#[inline]
pub fn decay_failure_policy(failures: i64) -> (&'static str, i64) {
    if failures >= MAX_DECAY_FAILURES {
        ("discard", 0)
    } else {
        ("retry", DECAY_RETRY_DELAY_MS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn day_night_and_corpse_decay_rules_match_c4() {
        assert!(is_night_game_minute(0));
        assert!(is_night_game_minute(359));
        assert!(!is_night_game_minute(360));
        assert!(!is_night_game_minute(1439));
        assert_eq!(is_spawn_period_active("always", "night"), Some(true));
        assert_eq!(is_spawn_period_active("day", "night"), Some(false));
        assert_eq!(is_spawn_period_active("night", "night"), Some(true));
        assert_eq!(advance_period_revision(3, true), (4, true));
        assert_eq!(effective_corpse_time_ms(500, true), 30_000);
        assert_eq!(effective_corpse_time_ms(60_000, true), 60_000);
        assert_eq!(effective_corpse_time_ms(500, false), 500);
        assert_eq!(decay_failure_policy(1), ("retry", 1_000));
        assert_eq!(decay_failure_policy(3), ("discard", 0));
    }
}
