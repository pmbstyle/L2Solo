//! Pure-safe C4 world day/night period and NPC corpse decay rules.

/// Game-minute threshold separating night (`0..360`) from day (`360..1440`).
pub const SUNRISE_GAME_MINUTE: i64 = 360;
/// Minimum corpse decay time (ms) for a spoiled/sweepable corpse.
pub const SPOILED_CORPSE_TIME_MS: u64 = 30_000;
/// Retry delay (ms) after a transient NPC decay failure.
pub const DECAY_RETRY_DELAY_MS: i64 = 1_000;
/// Maximum consecutive decay failures before discarding the decay entry.
pub const MAX_DECAY_FAILURES: i64 = 3;

/// Grand Boss NPC template ids with discrete integer-hour respawn schedules.
pub const QUEEN_ANT_SELF_ID: u32 = 12001;
pub const CORE_SELF_ID: u32 = 12052;
pub const ORFEN_SELF_ID: u32 = 12169;
pub const ANTHARAS_SELF_ID: u32 = 12211;
pub const BAIUM_SELF_ID: u32 = 12372;
pub const ZAKEN_SELF_ID: u32 = 12374;
pub const VALAKAS_SELF_ID: u32 = 12899;

/// Seven Signs seal-managed spawn ids skipped from static live spawn.
pub const SEAL_MANAGED_SPAWN_IDS: [u32; 7] = [10283, 10286, 8092, 8093, 8094, 8113, 8126];

/// Maps an Orfen (12169) roll in `[0, 1)` to its three-coordinate spawn bucket
/// (`40% / 30% / 30%`).
#[inline]
pub fn orfen_spawn_coord_index(roll: f64) -> usize {
    let r = if roll.is_finite() {
        roll.clamp(0.0, 0.999_999_999)
    } else {
        0.0
    };
    if r < 0.4 {
        0
    } else if r < 0.7 {
        1
    } else {
        2
    }
}

/// Selects a spawn coordinate index from explicit `coords` (`spawn.territory_point`).
#[inline]
pub fn select_explicit_spawn_coord_index(
    self_id: u32,
    coord_len: usize,
    random_a: f64,
) -> Option<usize> {
    if coord_len == 0 {
        return None;
    }
    if self_id == ORFEN_SELF_ID && coord_len >= 3 {
        return Some(orfen_spawn_coord_index(random_a));
    }
    let r = if random_a.is_finite() {
        random_a.clamp(0.0, 0.999_999_999)
    } else {
        0.0
    };
    Some(((r * coord_len as f64).floor() as usize).min(coord_len - 1))
}

/// Resolves an explicit-coordinate spawn heading (`spawn.territory_point`):
/// monsters with `head == 0` get a uniform random 16-bit heading.
#[inline]
pub fn resolve_explicit_spawn_head(kind: &str, configured_head: i32, random_b: f64) -> i32 {
    if kind == "Monster" && configured_head == 0 {
        let r = if random_b.is_finite() {
            random_b.clamp(0.0, 0.999_999_999)
        } else {
            0.0
        };
        ((r * 65_536.0).floor() as i32).clamp(0, 65_535)
    } else {
        configured_head
    }
}

/// Resolves territory spawn Z: geodata height when available, else `bounds[0].maxZ`.
#[inline]
pub fn resolve_territory_spawn_z(bounds_max_z: i32, geodata_z: Option<i32>) -> i32 {
    geodata_z.unwrap_or(bounds_max_z)
}

/// Returns `(base_hours, bias_hours)` for Grand Bosses with integer-hour respawn schedules.
#[inline]
pub fn grand_boss_respawn_hours(npc_id: u32) -> Option<(u32, u32)> {
    match npc_id {
        QUEEN_ANT_SELF_ID => Some((36, 17)),
        CORE_SELF_ID => Some((60, 23)),
        ORFEN_SELF_ID => Some((48, 20)),
        ANTHARAS_SELF_ID => Some((264, 72)),
        BAIUM_SELF_ID => Some((168, 48)),
        ZAKEN_SELF_ID => Some((60, 20)),
        VALAKAS_SELF_ID => Some((264, 72)),
        _ => None,
    }
}

/// Computes the discrete integer-hour Grand Boss respawn delay in ms
/// (`spawn.grand_boss_respawn`). Returns `None` for non-Grand-Boss NPC ids.
#[inline]
pub fn compute_grand_boss_respawn_delay_ms(npc_id: u32, roll: f64) -> Option<u64> {
    let (base, bias) = grand_boss_respawn_hours(npc_id)?;
    let r = if roll.is_finite() {
        roll.clamp(0.0, 0.999_999_999)
    } else {
        0.0
    };
    let span = u64::from(bias) * 2 + 1;
    let bucket = (r * span as f64).floor() as u64;
    let hours = u64::from(base)
        .saturating_sub(u64::from(bias))
        .saturating_add(bucket);
    Some(hours.saturating_mul(3_600_000))
}

/// Returns `true` for Seven Signs seal-managed NPC spawn ids (`spawn.managed_spawns`).
#[inline]
pub fn is_seal_managed_spawn(self_id: u32) -> bool {
    SEAL_MANAGED_SPAWN_IDS.contains(&self_id)
}

/// Canonical C4 `(collision_radius, collision_height)` for synthetic town,
/// Seven Signs, manor, wyvern, and castle service NPC templates synthesized
/// in code rather than loaded from `data/Npcs/*.json`.
#[inline]
pub const fn synthetic_npc_collision(self_id: u32) -> (f64, f64) {
    match self_id {
        // Priests of Dawn & Dawn Acolytes
        8078..=8084 | 8127..=8131 | 8168 => (8.0, 30.5),
        // Dusk Priestesses & Dusk Acolytes
        8085..=8091 | 8137..=8141 | 8169 => (8.0, 22.0),
        // Seven Signs heralds, gatekeepers, and Merchant of Mammon
        8093 => (20.0, 35.0),
        8094 => (15.0, 28.0),
        8111 | 8112 => (7.0, 15.0),
        8113 => (22.0, 18.0),
        // Manor Managers & Chamberlains (Innadril / Goddard)
        7996..=8000 | 8058 | 12600 | 12791 => (9.5, 22.5),
        // Wyvern Keepers, Mercenary Manager, Mass Gatekeeper, Traders
        8165 => (6.0, 25.0),
        8167 => (8.0, 23.0),
        8300 => (8.0, 17.0),
        8446 | 12790 => (10.0, 25.0),
        12613 => (8.0, 21.5),
        12824 => (8.0, 23.5),
        _ => (8.0, 25.0),
    }
}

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

/// Independent corpse-decay and respawn deadlines anchored at the same death timestamp.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeathSchedule {
    pub decay_at_ms: u64,
    pub respawn_at_ms: u64,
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

/// Computes corpse decay and respawn deadlines independently from `death_at_ms`
/// (`spawn.corpse_decay`: respawn timing never waits on corpse decay or retries).
#[inline]
pub fn compute_npc_death_deadlines(
    death_at_ms: u64,
    corpse_time_ms: u64,
    sweepable: bool,
    respawn_delay_ms: u64,
) -> DeathSchedule {
    DeathSchedule {
        decay_at_ms: death_at_ms.saturating_add(effective_corpse_time_ms(corpse_time_ms, sweepable)),
        respawn_at_ms: death_at_ms.saturating_add(respawn_delay_ms),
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

/// Computes randomized NPC respawn delay in ms (`spawn.respawn_delay`).
/// Returns `(delay_ms, should_respawn)`.
#[inline]
pub fn compute_respawn_delay_ms(respawn_sec: f64, bias_sec: f64, random_01: f64) -> (i64, bool) {
    if !respawn_sec.is_finite() || respawn_sec <= 0.0 {
        return (0, false);
    }
    let bias = if bias_sec.is_finite() && bias_sec > 0.0 {
        bias_sec
    } else {
        0.0
    };
    let r = if random_01.is_finite() {
        random_01.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let secs = (respawn_sec - bias + r * bias * 2.0).max(0.0);
    let delay_ms = (secs * 1000.0).round();
    if !delay_ms.is_finite() || delay_ms >= i64::MAX as f64 {
        return (i64::MAX, true);
    }
    if delay_ms < 0.0 {
        return (0, true);
    }
    (delay_ms as i64, true)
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
        let short = compute_npc_death_deadlines(10_000, 500, false, 60_000);
        let long = compute_npc_death_deadlines(10_000, 60_000, true, 60_000);
        assert_eq!(short, DeathSchedule { decay_at_ms: 10_500, respawn_at_ms: 70_000 });
        assert_eq!(long, DeathSchedule { decay_at_ms: 70_000, respawn_at_ms: 70_000 });
        assert_ne!(short.decay_at_ms, long.decay_at_ms);
        assert_eq!(short.respawn_at_ms, long.respawn_at_ms);
        assert_eq!(decay_failure_policy(1), ("retry", 1_000));
        assert_eq!(decay_failure_policy(3), ("discard", 0));
        assert_eq!(compute_respawn_delay_ms(60.0, 10.0, 0.0), (50_000, true));
        assert_eq!(compute_respawn_delay_ms(60.0, 10.0, 0.5), (60_000, true));
        assert_eq!(compute_respawn_delay_ms(60.0, 10.0, 0.999999), (70_000, true));
        assert_eq!(compute_respawn_delay_ms(0.0, 0.0, 0.5), (0, false));
        assert_eq!(compute_respawn_delay_ms(-10.0, 5.0, 0.5), (0, false));
        assert_eq!(compute_respawn_delay_ms(f64::NAN, 5.0, 0.5), (0, false));
        assert_eq!(compute_respawn_delay_ms(f64::INFINITY, 5.0, 0.5), (0, false));
        assert_eq!(compute_respawn_delay_ms(60.0, -5.0, 0.5), (60_000, true));
        assert_eq!(compute_respawn_delay_ms(60.0, f64::NAN, 0.5), (60_000, true));
        assert_eq!(compute_respawn_delay_ms(60.0, 10.0, f64::NAN), (50_000, true));
        assert_eq!(compute_respawn_delay_ms(60.0, 10.0, 2.0), (70_000, true));
        assert_eq!(compute_respawn_delay_ms(60.0, 10.0, -1.0), (50_000, true));
        assert_eq!(compute_respawn_delay_ms(f64::MAX, 0.0, 0.5), (i64::MAX, true));
        assert_eq!(compute_respawn_delay_ms(1e18, 0.0, 0.5), (i64::MAX, true));
    }

    #[test]
    fn territory_grand_boss_and_seal_managed_helpers_match_c4() {
        assert_eq!(orfen_spawn_coord_index(0.0), 0);
        assert_eq!(orfen_spawn_coord_index(0.39), 0);
        assert_eq!(orfen_spawn_coord_index(0.4), 1);
        assert_eq!(orfen_spawn_coord_index(0.69), 1);
        assert_eq!(orfen_spawn_coord_index(0.7), 2);
        assert_eq!(orfen_spawn_coord_index(0.99), 2);
        assert_eq!(orfen_spawn_coord_index(f64::NAN), 0);

        assert_eq!(select_explicit_spawn_coord_index(20001, 0, 0.5), None);
        assert_eq!(select_explicit_spawn_coord_index(20001, 2, 0.5), Some(1));
        assert_eq!(select_explicit_spawn_coord_index(ORFEN_SELF_ID, 3, 0.4), Some(1));
        assert_eq!(resolve_explicit_spawn_head("Monster", 0, 0.5), 32768);
        assert_eq!(resolve_explicit_spawn_head("Citizen", 0, 0.5), 0);
        assert_eq!(resolve_explicit_spawn_head("Monster", 1234, 0.5), 1234);
        assert_eq!(resolve_territory_spawn_z(-3200, None), -3200);
        assert_eq!(resolve_territory_spawn_z(-3200, Some(-3250)), -3250);

        assert_eq!(grand_boss_respawn_hours(QUEEN_ANT_SELF_ID), Some((36, 17)));
        assert_eq!(grand_boss_respawn_hours(CORE_SELF_ID), Some((60, 23)));
        assert_eq!(grand_boss_respawn_hours(ORFEN_SELF_ID), Some((48, 20)));
        assert_eq!(grand_boss_respawn_hours(ANTHARAS_SELF_ID), Some((264, 72)));
        assert_eq!(grand_boss_respawn_hours(BAIUM_SELF_ID), Some((168, 48)));
        assert_eq!(grand_boss_respawn_hours(ZAKEN_SELF_ID), Some((60, 20)));
        assert_eq!(grand_boss_respawn_hours(VALAKAS_SELF_ID), Some((264, 72)));
        assert_eq!(grand_boss_respawn_hours(12002), None);
        assert_eq!(grand_boss_respawn_hours(20001), None);
        assert_eq!(compute_grand_boss_respawn_delay_ms(QUEEN_ANT_SELF_ID, 0.0), Some(68_400_000));
        assert_eq!(compute_grand_boss_respawn_delay_ms(QUEEN_ANT_SELF_ID, 0.5), Some(129_600_000));
        assert_eq!(compute_grand_boss_respawn_delay_ms(QUEEN_ANT_SELF_ID, 0.999999), Some(190_800_000));
        assert_eq!(compute_grand_boss_respawn_delay_ms(CORE_SELF_ID, 0.0), Some(133_200_000));
        assert_eq!(compute_grand_boss_respawn_delay_ms(CORE_SELF_ID, 0.5), Some(216_000_000));
        assert_eq!(compute_grand_boss_respawn_delay_ms(CORE_SELF_ID, 0.999999), Some(298_800_000));
        assert_eq!(compute_grand_boss_respawn_delay_ms(ORFEN_SELF_ID, 0.0), Some(100_800_000));
        assert_eq!(compute_grand_boss_respawn_delay_ms(ORFEN_SELF_ID, 0.5), Some(172_800_000));
        assert_eq!(compute_grand_boss_respawn_delay_ms(ORFEN_SELF_ID, 0.999999), Some(244_800_000));
        assert_eq!(compute_grand_boss_respawn_delay_ms(ANTHARAS_SELF_ID, 0.0), Some(691_200_000));
        assert_eq!(compute_grand_boss_respawn_delay_ms(ANTHARAS_SELF_ID, 0.5), Some(950_400_000));
        assert_eq!(compute_grand_boss_respawn_delay_ms(ANTHARAS_SELF_ID, 0.999999), Some(1_209_600_000));
        assert_eq!(compute_grand_boss_respawn_delay_ms(BAIUM_SELF_ID, 0.0), Some(432_000_000));
        assert_eq!(compute_grand_boss_respawn_delay_ms(BAIUM_SELF_ID, 0.5), Some(604_800_000));
        assert_eq!(compute_grand_boss_respawn_delay_ms(BAIUM_SELF_ID, 0.999999), Some(777_600_000));
        assert_eq!(compute_grand_boss_respawn_delay_ms(ZAKEN_SELF_ID, 0.0), Some(144_000_000));
        assert_eq!(compute_grand_boss_respawn_delay_ms(ZAKEN_SELF_ID, 0.5), Some(216_000_000));
        assert_eq!(compute_grand_boss_respawn_delay_ms(ZAKEN_SELF_ID, 0.999999), Some(288_000_000));
        assert_eq!(compute_grand_boss_respawn_delay_ms(VALAKAS_SELF_ID, 0.0), Some(691_200_000));
        assert_eq!(compute_grand_boss_respawn_delay_ms(VALAKAS_SELF_ID, 0.5), Some(950_400_000));
        assert_eq!(compute_grand_boss_respawn_delay_ms(VALAKAS_SELF_ID, 0.999999), Some(1_209_600_000));
        assert_eq!(compute_grand_boss_respawn_delay_ms(12002, 0.5), None);

        for id in SEAL_MANAGED_SPAWN_IDS {
            assert!(is_seal_managed_spawn(id));
        }
        assert!(!is_seal_managed_spawn(QUEEN_ANT_SELF_ID));

        assert_eq!(synthetic_npc_collision(8078), (8.0, 30.5));
        assert_eq!(synthetic_npc_collision(8085), (8.0, 22.0));
        assert_eq!(synthetic_npc_collision(8093), (20.0, 35.0));
        assert_eq!(synthetic_npc_collision(8094), (15.0, 28.0));
        assert_eq!(synthetic_npc_collision(8111), (7.0, 15.0));
        assert_eq!(synthetic_npc_collision(8112), (7.0, 15.0));
        assert_eq!(synthetic_npc_collision(8113), (22.0, 18.0));
        assert_eq!(synthetic_npc_collision(7996), (9.5, 22.5));
        assert_eq!(synthetic_npc_collision(12600), (9.5, 22.5));
        assert_eq!(synthetic_npc_collision(12613), (8.0, 21.5));
        assert_eq!(synthetic_npc_collision(12790), (10.0, 25.0));
        assert_eq!(synthetic_npc_collision(8165), (6.0, 25.0));
        assert_eq!(synthetic_npc_collision(8167), (8.0, 23.0));
        assert_eq!(synthetic_npc_collision(8300), (8.0, 17.0));
        assert_eq!(synthetic_npc_collision(8446), (10.0, 25.0));
        assert_eq!(synthetic_npc_collision(12824), (8.0, 23.5));
        assert_eq!(synthetic_npc_collision(8275), (8.0, 25.0));
    }
}
