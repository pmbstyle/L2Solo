#![forbid(unsafe_code)]

//! Pure-safe C4 Noblesse grant/status, Olympiad competition, and Hero selection
//! rules (`noblesse.grant_and_status`, `olympiad.competition`,
//! `olympiad.hero_selection_and_status`).

pub const NOBLESSE_DEFAULT_MIN_LEVEL: i64 = 75;
pub const NOBLESSE_TIARA_ITEM_ID: i64 = 7694;
pub const NOBLESSE_GATE_PASS_ITEM_ID: u32 = 6651;
pub const GRAND_OLYMPIAD_MANAGER_NPC_ID: u32 = 8688;
pub const MONUMENT_OF_HEROES_NPC_ID: u32 = 8690;
pub const NOBLESSE_SKILL_IDS: &[i32] = &[325, 326, 327, 1323, 1324, 1325, 1326, 1327];
pub const HERO_SKILL_IDS: &[i32] = &[395, 396, 1374, 1375, 1376];

pub const OLYMPIAD_INITIAL_POINTS: i64 = 18;
pub const OLYMPIAD_WEEKLY_POINTS: i64 = 3;
pub const OLYMPIAD_WEEKLY_BONUS_COUNT: i64 = 4;
pub const OLYMPIAD_WIN_TRANSFER_DIVISOR: i64 = 3;
pub const OLYMPIAD_WINDOW_START_HOUR: i64 = 20;
pub const OLYMPIAD_WINDOW_END_HOUR: i64 = 24;
pub const OLYMPIAD_EXCHANGE_THRESHOLD: i64 = 40;
pub const OLYMPIAD_EXCHANGE_CAP_POINTS: i64 = 2000;
pub const OLYMPIAD_GATE_PASSES_PER_POINT: i64 = 1000;
pub const OLYMPIAD_HERO_STANDBY_BONUS_POINTS: i64 = 100;
pub const OLYMPIAD_PREP_SECONDS: i64 = 50;
pub const OLYMPIAD_MATCH_SECONDS: i64 = 180;
pub const OLYMPIAD_PRE_NOTICE_SECONDS: i64 = 30;
pub const OLYMPIAD_MAX_MATCH_MINUTES: i64 = 3;
pub const OLYMPIAD_MIN_PARTICIPANTS: usize = 5;
pub const OLYMPIAD_ARENA_COUNT: usize = 22;
pub const OLYMPIAD_NON_CLASSED_PRIORITY_CAP: usize = 8;
pub const OLYMPIAD_CLASSED_PRIORITY_CAP: usize = 6;
pub const OLYMPIAD_PERIOD_MONTHS: i64 = 1;
pub const OLYMPIAD_NOMINATION_DAY_OF_MONTH: i64 = 1;
pub const OLYMPIAD_NON_CLASSED_WIN_GATE_PASSES: i64 = 50;

pub const HERO_WEAPON_ID_MIN: i64 = 6611;
pub const HERO_WEAPON_ID_MAX: i64 = 6621;
pub const HERO_CIRCLET_ITEM_ID: i64 = 6842;
pub const HERO_COUNT_PER_CLASS: i64 = 1;
pub const HERO_DURATION_MONTHS: i64 = 1;
pub const HERO_VOICE_COOLDOWN_MS: u64 = 10_000;
/// In C4 Scions of Destiny, active Hero skills (`395/396/1374/1375/1376`) are NOT granted;
/// Hero numeric effects come from the 11 Infinity weapon passives (`3578..=3597`).
pub const C4_ACTIVE_HERO_SKILL_GRANT: bool = false;

/// C4 Olympiad forbidden skill IDs (17 recall, party recall, escape, resurrection,
/// mass resurrection, and escape/resurrection scroll skills present in `active.json`).
pub const OLYMPIAD_FORBIDDEN_SKILL_IDS: &[i32] = &[
    1016, 1050, 1254, 1255, 2013, 2014, 2036, 2040, 2041, 2049, 2062, 2074, 2099, 2100, 2177, 2178,
    2179,
];

/// C4 Olympiad forbidden consumable scroll IDs present in `data/Items/`.
pub const OLYMPIAD_FORBIDDEN_ITEM_IDS: &[u32] = &[
    736, 737, 1538, 1829, 1830, 3936, 3958, 3959, 5859, 6387,
];

/// Canonical C4 Hero Infinity weapon (`6611..=6621`) to passive PvP/stat skill ID mapping.
pub const HERO_WEAPON_PASSIVE_SKILLS: &[(i64, i32)] = &[
    (6611, 3578),
    (6612, 3582),
    (6613, 3580),
    (6614, 3597),
    (6615, 3583),
    (6616, 3595),
    (6617, 3589),
    (6618, 3587),
    (6619, 3593),
    (6620, 3585),
    (6621, 3591),
];

/// Canonical C4 Hero Infinity weapon to on-crit side-effect skill ID mapping (`3579..=3598`).
/// Infinity Cleaver (`6612`) has no crit-side skill in C4.
pub const HERO_WEAPON_CRIT_SIDE_SKILLS: &[(i64, i32)] = &[
    (6611, 3579),
    (6613, 3581),
    (6614, 3598),
    (6615, 3584),
    (6616, 3596),
    (6617, 3590),
    (6618, 3588),
    (6619, 3594),
    (6620, 3586),
    (6621, 3592),
];

/// Returns the Noblesse Gate Pass (`6651`) bonus awarded directly on a match win.
/// Canonical C4 awards `50` Gate Passes for a non-classed match win; classed match
/// direct reward is unpinned and returns `0`.
#[inline]
pub fn olympiad_match_win_gate_passes(fight_type: &str) -> i64 {
    if fight_type == "non_classed" {
        OLYMPIAD_NON_CLASSED_WIN_GATE_PASSES
    } else {
        0
    }
}

/// Returns `true` when `item_id` is a Hero weapon (`6611..=6621`) forbidden in Olympiad matches.
#[inline]
pub fn is_olympiad_forbidden_weapon(item_id: i64) -> bool {
    is_hero_weapon_id(item_id)
}

/// Returns `true` when `skill_id` is forbidden during an active Olympiad match.
#[inline]
pub fn is_olympiad_forbidden_skill(skill_id: i32) -> bool {
    OLYMPIAD_FORBIDDEN_SKILL_IDS.contains(&skill_id)
}

/// Returns `true` when `item_id` (weapon or restricted scroll) cannot be used/equipped
/// during an active Olympiad match.
#[inline]
pub fn is_olympiad_forbidden_item(item_id: u32) -> bool {
    OLYMPIAD_FORBIDDEN_ITEM_IDS.contains(&item_id)
        || is_olympiad_forbidden_weapon(i64::from(item_id))
}

/// Returns the passive skill ID attached to a C4 Hero weapon (`6611..=6621`).
#[inline]
pub fn hero_weapon_passive_skill_id(item_id: i64) -> Option<i32> {
    HERO_WEAPON_PASSIVE_SKILLS
        .iter()
        .find(|&&(wid, _)| wid == item_id)
        .map(|&(_, sid)| sid)
}

/// Returns the on-crit side-effect skill ID attached to a C4 Hero weapon (`3579..=3598`).
#[inline]
pub fn hero_weapon_crit_side_skill_id(item_id: i64) -> Option<i32> {
    HERO_WEAPON_CRIT_SIDE_SKILLS
        .iter()
        .find(|&&(wid, _)| wid == item_id)
        .map(|&(_, sid)| sid)
}

/// Parameterized Noblesse eligibility gate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoblesseParams {
    pub min_level: i64,
    pub requires_path_to_noblesse: bool,
    pub requires_third_class: bool,
}

impl Default for NoblesseParams {
    fn default() -> Self {
        Self {
            min_level: NOBLESSE_DEFAULT_MIN_LEVEL,
            requires_path_to_noblesse: true,
            requires_third_class: false,
        }
    }
}

/// Evaluates whether a character is eligible to be granted Noblesse.
#[inline]
pub fn noblesse_eligible(
    params: &NoblesseParams,
    subclass_level: i64,
    third_class: bool,
    path_quest_done: bool,
) -> bool {
    subclass_level >= params.min_level
        && (!params.requires_path_to_noblesse || path_quest_done)
        && (!params.requires_third_class || third_class)
}

/// Evaluates Noblesse status after attempting a grant (idempotent once granted).
/// Returns `(eligible, granted_status)`.
#[inline]
pub fn evaluate_noblesse_grant(
    params: &NoblesseParams,
    subclass_level: i64,
    third_class: bool,
    path_quest_done: bool,
    existing_status: bool,
) -> (bool, bool) {
    let eligible = noblesse_eligible(params, subclass_level, third_class, path_quest_done);
    (eligible, existing_status || eligible)
}

/// Evaluates whether Noblesse privileges are active on a class slot.
#[inline]
pub fn noblesse_available_on_class(status: bool, is_main_class: bool, is_subclass: bool) -> bool {
    status && (is_main_class || is_subclass)
}

/// Parameterized Olympiad entry and Hero candidacy rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OlympiadParams {
    pub min_level: i64,
    pub requires_noblesse: bool,
    pub requires_third_class: bool,
    pub requires_main_class: bool,
    pub require_positive_points: bool,
    pub hero_min_matches: i64,
    pub hero_min_wins: i64,
}

impl Default for OlympiadParams {
    fn default() -> Self {
        Self {
            min_level: 76,
            requires_noblesse: true,
            requires_third_class: true,
            requires_main_class: true,
            require_positive_points: true,
            hero_min_matches: 5,
            hero_min_wins: 1,
        }
    }
}

/// Candidate record for Olympiad entry and Hero selection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OlympiadEntry {
    pub id: String,
    pub noblesse: bool,
    pub third_class: bool,
    pub main_class: bool,
    pub level: i64,
    pub class_id: i64,
    pub points: i64,
    pub match_count: i64,
    pub wins: i64,
}

/// Evaluates whether an entry may participate in Olympiad matches.
#[inline]
pub fn olympiad_eligible(params: &OlympiadParams, entry: &OlympiadEntry) -> bool {
    entry.level > 0
        && entry.level >= params.min_level
        && (!params.requires_noblesse || entry.noblesse)
        && (!params.requires_third_class || entry.third_class)
        && (!params.requires_main_class || entry.main_class)
        && (!params.require_positive_points || entry.points > 0)
}

/// Evaluates whether an entry qualifies as a Hero candidate.
#[inline]
pub fn hero_candidate_eligible(params: &OlympiadParams, entry: &OlympiadEntry) -> bool {
    olympiad_eligible(params, entry)
        && entry.match_count >= params.hero_min_matches
        && entry.wins >= params.hero_min_wins
}

/// Computes Olympiad points at `day` given weekly bonus schedule.
#[inline]
pub fn olympiad_points_at_day(day: i64, weekly_points: i64, weekly_bonus_count: i64) -> i64 {
    if day <= 0 || weekly_points <= 0 || weekly_bonus_count <= 0 {
        return OLYMPIAD_INITIAL_POINTS;
    }
    let weeks = (day / 7).min(weekly_bonus_count);
    OLYMPIAD_INITIAL_POINTS.saturating_add(weeks.saturating_mul(weekly_points))
}

/// Returns whether the Olympiad competition window `[start_hour, end_hour)` is open.
#[inline]
pub fn olympiad_window_open(minute_of_day: i64, start_hour: i64, end_hour: i64) -> bool {
    if !(0..1440).contains(&minute_of_day) {
        return false;
    }
    let start_min = start_hour.saturating_mul(60);
    let end_min = end_hour.saturating_mul(60);
    minute_of_day >= start_min && minute_of_day < end_min
}

/// Returns whether an Olympiad queue may start/continue pairing matches.
/// Requires `min_participants` (`5` in C4) to open matching, then drains to `< 2`.
#[inline]
pub fn olympiad_queue_can_start(queue_len: usize, active: bool, min_participants: usize) -> bool {
    let gate = min_participants.max(2);
    if active {
        queue_len >= 2
    } else {
        queue_len >= gate
    }
}

/// Converts civil date `(year, month 1..=12, day 1..=31)` to days since `1970-01-01` (UTC).
#[inline]
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = i64::from(month);
    let d = i64::from(day);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Converts days since `1970-01-01` (UTC) to civil `(year, month 1..=12, day 1..=31)`.
#[inline]
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    (year, u32::try_from(m).unwrap_or(1), u32::try_from(d).unwrap_or(1))
}

/// Returns `(month_start_ms, next_month_start_ms)` anchored at `00:00:00 UTC`
/// on the 1st of the calendar month containing `epoch_ms` (leap-year aware).
#[inline]
pub fn olympiad_month_bounds_utc(epoch_ms: i64) -> (i64, i64) {
    const DAY_MS: i64 = 86_400_000;
    let days = epoch_ms.div_euclid(DAY_MS);
    let (year, month, _day) = civil_from_days(days);
    let start_day = days_from_civil(year, month, 1);
    let (next_year, next_month) = if month == 12 {
        (year + 1, 1)
    } else {
        (year, month + 1)
    };
    let end_day = days_from_civil(next_year, next_month, 1);
    (start_day.saturating_mul(DAY_MS), end_day.saturating_mul(DAY_MS))
}

/// Computes point transfer `(delta, winner_after, loser_after)` for a match result.
/// Uses canonical C4 ceiling division `ceil(min(winner_points, loser_points) / divisor)`
/// and caps `delta` so winner/loser point conservation holds even near `i64::MAX`.
#[inline]
pub fn olympiad_point_transfer(
    winner_points: i64,
    loser_points: i64,
    divisor: i64,
) -> (i64, i64, i64) {
    if divisor <= 0 || winner_points < 0 || loser_points < 0 {
        return (0, winner_points.max(0), loser_points.max(0));
    }
    let min_pts = winner_points.min(loser_points);
    let raw_delta = if min_pts == 0 {
        0
    } else {
        (min_pts - 1) / divisor + 1
    };
    let delta = raw_delta.min(i64::MAX - winner_points);
    (delta, winner_points + delta, loser_points - delta)
}

/// Evaluates point-to-Noblesse-Gate-Pass exchange `(can_exchange, exchangeable_points, gate_passes)`.
/// Callers must gate actual exchanges on `can_exchange` because `exchangeable_points` and
/// `gate_passes` are still populated for `points <= OLYMPIAD_EXCHANGE_THRESHOLD` to match the oracle.
#[inline]
pub fn olympiad_point_exchange(points: i64) -> (bool, i64, i64) {
    let clamped = points.max(0).min(OLYMPIAD_EXCHANGE_CAP_POINTS);
    let can_exchange = points > OLYMPIAD_EXCHANGE_THRESHOLD;
    let passes = clamped.saturating_mul(OLYMPIAD_GATE_PASSES_PER_POINT);
    (can_exchange, clamped, passes)
}

/// Evaluates Hero / standby Gate Pass bonus (`eligible, active, gate_passes`).
#[inline]
pub fn olympiad_hero_standby_bonus(
    promotion_enabled: bool,
    is_hero: bool,
    stand_by: bool,
) -> (bool, bool, i64) {
    let eligible = is_hero || stand_by;
    let active = eligible && promotion_enabled;
    let passes = if active {
        OLYMPIAD_HERO_STANDBY_BONUS_POINTS * OLYMPIAD_GATE_PASSES_PER_POINT
    } else {
        0
    };
    (eligible, active, passes)
}

/// Selects the single Hero for `class_id` from eligible candidates.
/// Ordering: highest `points`, then highest `match_count`.
/// Exact tie on `(points, match_count)` between top two candidates yields **no hero**.
pub fn select_hero_for_class(
    params: &OlympiadParams,
    class_id: i64,
    entries: &[OlympiadEntry],
) -> Vec<String> {
    let mut eligible: Vec<&OlympiadEntry> = entries
        .iter()
        .filter(|e| e.class_id == class_id && hero_candidate_eligible(params, e))
        .collect();
    if eligible.is_empty() {
        return Vec::new();
    }
    eligible.sort_by(|a, b| {
        b.points
            .cmp(&a.points)
            .then_with(|| b.match_count.cmp(&a.match_count))
    });
    if eligible.len() >= 2
        && eligible[0].points == eligible[1].points
        && eligible[0].match_count == eligible[1].match_count
    {
        return Vec::new();
    }
    vec![eligible[0].id.clone()]
}

/// Persistent Hero status record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeroStatus {
    pub is_hero: bool,
    pub hero_class_id: i64,
    pub hero_cycle: i64,
    pub hero_weapon_granted: bool,
    pub stand_by: bool,
    pub abilities_active: bool,
}

/// Newly awarded Hero status (starts in standby until Monument activation).
#[inline]
pub fn award_hero_standby(cycle: i64, class_id: i64) -> HeroStatus {
    HeroStatus {
        is_hero: true,
        hero_class_id: class_id,
        hero_cycle: cycle,
        hero_weapon_granted: true,
        stand_by: true,
        abilities_active: false,
    }
}

/// Activates a standby Hero at the Monument of Heroes (non-heroes unchanged).
#[inline]
pub fn activate_hero_at_monument(status: HeroStatus) -> HeroStatus {
    if !status.is_hero {
        return status;
    }
    HeroStatus {
        stand_by: false,
        abilities_active: true,
        ..status
    }
}

/// Clears Hero status when `next_selection_cycle <= status.hero_cycle`; preserves otherwise.
/// Note: follows the reference spec convention where `next_selection_cycle` counts down or
/// matches `status.hero_cycle` to indicate the cycle boundary has been reached, resetting
/// `stand_by` to `true` and deactivating abilities.
#[inline]
pub fn hero_status_at_cycle_boundary(status: HeroStatus, next_selection_cycle: i64) -> HeroStatus {
    if next_selection_cycle <= status.hero_cycle {
        HeroStatus {
            is_hero: false,
            hero_class_id: 0,
            hero_cycle: status.hero_cycle,
            hero_weapon_granted: false,
            stand_by: true,
            abilities_active: false,
        }
    } else {
        status
    }
}

/// Impounds/returns the granted Hero weapon, returning the character to standby with abilities off.
#[inline]
pub fn impound_hero_weapon(status: HeroStatus) -> HeroStatus {
    HeroStatus {
        hero_weapon_granted: false,
        stand_by: true,
        abilities_active: false,
        ..status
    }
}

/// C4 item policy flags for Hero weapons (`6611..=6621`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeroWeaponItemFlags {
    pub hero: i64,
    pub trade: i64,
    pub drop: i64,
    pub destruct: i64,
    pub enchant: i64,
}

pub const HERO_WEAPON_ITEM_FLAGS: HeroWeaponItemFlags = HeroWeaponItemFlags {
    hero: 1,
    trade: 0,
    drop: 0,
    destruct: 0,
    enchant: 0,
};

/// Whether `item_id` is a C4 Hero weapon (`6611..=6621`, exempt from PK drop).
#[inline]
pub fn is_hero_weapon_id(item_id: i64) -> bool {
    (HERO_WEAPON_ID_MIN..=HERO_WEAPON_ID_MAX).contains(&item_id)
}

/// Returns the C4 Hero weapon item flags if `item_id` is in `6611..=6621`.
#[inline]
pub fn hero_weapon_item_flags(item_id: i64) -> Option<HeroWeaponItemFlags> {
    if is_hero_weapon_id(item_id) {
        Some(HERO_WEAPON_ITEM_FLAGS)
    } else {
        None
    }
}

/// Whether `item_id` is the C4 Noblesse Tiara (`7694`, exempt from trade/drop/destroy/enchant).
#[inline]
pub fn is_noblesse_tiara_id(item_id: i64) -> bool {
    item_id == NOBLESSE_TIARA_ITEM_ID
}

/// Whether `item_id` is the C4 Wings of Destiny Circlet (`6842`, Hero-only).
#[inline]
pub fn is_hero_circlet_id(item_id: i64) -> bool {
    item_id == HERO_CIRCLET_ITEM_ID
}

/// C4 item policy flags for the Noblesse Tiara (`7694`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoblesseTiaraItemFlags {
    pub hair: bool,
    pub noblesse: i64,
    pub trade: i64,
    pub drop: i64,
    pub destruct: i64,
}

pub const NOBLESSE_TIARA_ITEM_FLAGS: NoblesseTiaraItemFlags = NoblesseTiaraItemFlags {
    hair: true,
    noblesse: 1,
    trade: 0,
    drop: 0,
    destruct: 1,
};

/// Returns the C4 Noblesse Tiara flags if `item_id` is `7694`.
#[inline]
pub fn noblesse_tiara_item_flags(item_id: i64) -> Option<NoblesseTiaraItemFlags> {
    is_noblesse_tiara_id(item_id).then_some(NOBLESSE_TIARA_ITEM_FLAGS)
}

/// C4 item policy flags for the Wings of Destiny Circlet (`6842`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeroCircletItemFlags {
    pub hero: i64,
    pub trade: i64,
    pub drop: i64,
    pub destruct: i64,
    pub enchant: i64,
}

pub const HERO_CIRCLET_ITEM_FLAGS: HeroCircletItemFlags = HeroCircletItemFlags {
    hero: 1,
    trade: 0,
    drop: 0,
    destruct: 1,
    enchant: 0,
};

/// Returns the C4 Wings of Destiny Circlet flags if `item_id` is `6842`.
#[inline]
pub fn hero_circlet_item_flags(item_id: i64) -> Option<HeroCircletItemFlags> {
    is_hero_circlet_id(item_id).then_some(HERO_CIRCLET_ITEM_FLAGS)
}

/// Season-reset outcome for one Olympiad participant row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OlympiadResetRowOutcome {
    pub hero_type: i64,
    pub hero_win_count: i64,
    pub previous_point: i64,
    pub olympiad_point: i64,
    pub match_count: i64,
    pub olympiad_win_count: i64,
    pub olympiad_lose_count: i64,
}

/// Applies season-boundary reset to one participant row.
#[inline]
pub fn reset_olympiad_season_row(
    is_winner: bool,
    hero_win_count: i64,
    olympiad_point: i64,
) -> OlympiadResetRowOutcome {
    OlympiadResetRowOutcome {
        hero_type: if is_winner { 1 } else { 0 },
        hero_win_count: if is_winner {
            hero_win_count.saturating_add(1)
        } else {
            hero_win_count
        },
        previous_point: olympiad_point,
        olympiad_point: 0,
        match_count: 0,
        olympiad_win_count: 0,
        olympiad_lose_count: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noblesse_and_olympiad_rules_match_c4() {
        let np = NoblesseParams::default();
        assert_eq!(evaluate_noblesse_grant(&np, 75, false, true, false), (true, true));
        assert_eq!(evaluate_noblesse_grant(&np, 74, false, true, false), (false, false));
        assert_eq!(evaluate_noblesse_grant(&np, 75, false, false, false), (false, false));
        assert_eq!(evaluate_noblesse_grant(&np, 74, false, false, true), (false, true));
        assert!(noblesse_available_on_class(true, false, true));
        assert!(!noblesse_available_on_class(false, true, true));

        assert_eq!(olympiad_points_at_day(0, 3, 4), 18);
        assert_eq!(olympiad_points_at_day(7, 3, 4), 21);
        assert_eq!(olympiad_points_at_day(28, 3, 4), 30);
        assert_eq!(olympiad_points_at_day(35, 3, 4), 30);

        assert!(!olympiad_window_open(1199, 20, 24));
        assert!(olympiad_window_open(1200, 20, 24));
        assert!(olympiad_window_open(1439, 20, 24));
        assert!(!olympiad_window_open(0, 20, 24));

        assert_eq!(olympiad_point_transfer(180, 90, 3), (30, 210, 60));
        assert_eq!(olympiad_point_transfer(90, 180, 3), (30, 120, 150));
        assert_eq!(olympiad_point_transfer(1, 1, 3), (1, 2, 0));
        assert_eq!(olympiad_point_transfer(2, 2, 3), (1, 3, 1));
        assert_eq!(olympiad_point_transfer(5, 2, 3), (1, 6, 1));
        assert_eq!(olympiad_point_transfer(3, 3, 3), (1, 4, 2));
        assert_eq!(olympiad_point_transfer(4, 4, 3), (2, 6, 2));
        assert_eq!(olympiad_point_transfer(0, 10, 3), (0, 0, 10));
        assert_eq!(olympiad_point_transfer(100, -5, 3), (0, 100, 0));
        assert!(!olympiad_queue_can_start(4, false, OLYMPIAD_MIN_PARTICIPANTS));
        assert!(olympiad_queue_can_start(5, false, OLYMPIAD_MIN_PARTICIPANTS));
        assert!(olympiad_queue_can_start(2, true, OLYMPIAD_MIN_PARTICIPANTS));
        assert!(!olympiad_queue_can_start(1, true, OLYMPIAD_MIN_PARTICIPANTS));
        // Feb 2024 (leap year, 29 days)
        let (feb24_s, feb24_e) = olympiad_month_bounds_utc(days_from_civil(2024, 2, 15) * 86_400_000);
        assert_eq!((feb24_e - feb24_s) / 86_400_000, 29);
        // Feb 2025 (non-leap year, 28 days)
        let (feb25_s, feb25_e) = olympiad_month_bounds_utc(days_from_civil(2025, 2, 15) * 86_400_000);
        assert_eq!((feb25_e - feb25_s) / 86_400_000, 28);
        // Dec 2026 -> Jan 2027 rollover (31 days)
        let (dec_s, dec_e) = olympiad_month_bounds_utc(days_from_civil(2026, 12, 31) * 86_400_000 + 3_600_000);
        assert_eq!((dec_e - dec_s) / 86_400_000, 31);
        assert_eq!(dec_e, days_from_civil(2027, 1, 1) * 86_400_000);

        assert_eq!(olympiad_point_exchange(40), (false, 40, 40_000));
        assert_eq!(olympiad_point_exchange(41), (true, 41, 41_000));
        assert_eq!(olympiad_point_exchange(2500), (true, 2000, 2_000_000));
        assert_eq!(olympiad_hero_standby_bonus(false, true, true), (true, false, 0));
        assert_eq!(olympiad_hero_standby_bonus(true, true, false), (true, true, 100_000));

        assert!(!is_hero_weapon_id(6610));
        assert!(is_hero_weapon_id(6611));
        assert!(is_hero_weapon_id(6621));
        assert!(!is_hero_weapon_id(6622));
        assert_eq!(hero_weapon_item_flags(6610), None);
        assert_eq!(hero_weapon_item_flags(6611), Some(HERO_WEAPON_ITEM_FLAGS));
        assert_eq!(hero_weapon_item_flags(6621), Some(HERO_WEAPON_ITEM_FLAGS));
        assert_eq!(hero_weapon_item_flags(6622), None);

        // Positive level required even when min_level is 0.
        let zero_min = OlympiadParams { min_level: 0, ..OlympiadParams::default() };
        let base = OlympiadEntry {
            id: "base".into(),
            noblesse: true,
            third_class: true,
            main_class: true,
            level: 0,
            class_id: 1,
            points: 18,
            match_count: 5,
            wins: 1,
        };
        assert!(!olympiad_eligible(&zero_min, &base));
        assert!(olympiad_eligible(&zero_min, &OlympiadEntry { level: 1, ..base.clone() }));

        // Saturation preserves point conservation.
        assert_eq!(olympiad_point_transfer(i64::MAX, 3, 3), (0, i64::MAX, 3));
        assert_eq!(olympiad_point_transfer(i64::MAX - 1, 9, 3), (1, i64::MAX, 8));

        let op = OlympiadParams::default();
        let tie_a = OlympiadEntry {
            id: "a".into(),
            noblesse: true,
            third_class: true,
            main_class: true,
            level: 76,
            class_id: 1,
            points: 300,
            match_count: 6,
            wins: 1,
        };
        let tie_b = OlympiadEntry { id: "b".into(), wins: 2, ..tie_a.clone() };
        assert!(select_hero_for_class(&op, 1, &[tie_a.clone(), tie_b]).is_empty());
        let more_matches = OlympiadEntry { id: "m".into(), match_count: 7, ..tie_a.clone() };
        assert_eq!(select_hero_for_class(&op, 1, &[tie_a, more_matches]), vec!["m"]);
    }

    #[test]
    fn hero_lifecycle_and_season_reset_match_c4() {
        let awarded = award_hero_standby(2, 1);
        assert_eq!(
            awarded,
            HeroStatus {
                is_hero: true,
                hero_class_id: 1,
                hero_cycle: 2,
                hero_weapon_granted: true,
                stand_by: true,
                abilities_active: false,
            }
        );

        let activated = activate_hero_at_monument(awarded);
        assert!(!activated.stand_by);
        assert!(activated.abilities_active);
        assert!(activated.is_hero);

        let non_hero = HeroStatus { is_hero: false, hero_class_id: 0, hero_weapon_granted: false, ..awarded };
        assert_eq!(activate_hero_at_monument(non_hero), non_hero);

        // Impounding an active hero disables abilities and returns to standby.
        let impounded = impound_hero_weapon(activated);
        assert_eq!(
            impounded,
            HeroStatus {
                is_hero: true,
                hero_class_id: 1,
                hero_cycle: 2,
                hero_weapon_granted: false,
                stand_by: true,
                abilities_active: false,
            }
        );

        // Cycle boundary preserves before boundary and resets stand_by: true when cleared.
        assert_eq!(hero_status_at_cycle_boundary(activated, 3), activated);
        assert_eq!(
            hero_status_at_cycle_boundary(activated, 2),
            HeroStatus {
                is_hero: false,
                hero_class_id: 0,
                hero_cycle: 2,
                hero_weapon_granted: false,
                stand_by: true,
                abilities_active: false,
            }
        );

        // Season reset for winner and non-winner.
        assert_eq!(
            reset_olympiad_season_row(true, 2, 150),
            OlympiadResetRowOutcome {
                hero_type: 1,
                hero_win_count: 3,
                previous_point: 150,
                olympiad_point: 0,
                match_count: 0,
                olympiad_win_count: 0,
                olympiad_lose_count: 0,
            }
        );
        assert_eq!(
            reset_olympiad_season_row(false, 2, 42),
            OlympiadResetRowOutcome {
                hero_type: 0,
                hero_win_count: 2,
                previous_point: 42,
                olympiad_point: 0,
                match_count: 0,
                olympiad_win_count: 0,
                olympiad_lose_count: 0,
            }
        );

        // Non-classed win bonus and forbidden item/skill/weapon guards.
        assert_eq!(olympiad_match_win_gate_passes("non_classed"), 50);
        assert_eq!(olympiad_match_win_gate_passes("classed"), 0);
        assert_eq!(olympiad_match_win_gate_passes("draw"), 0);
        assert_eq!(OLYMPIAD_FORBIDDEN_SKILL_IDS.len(), 17);
        assert!(is_olympiad_forbidden_skill(1016));
        assert!(is_olympiad_forbidden_skill(1050));
        assert!(is_olympiad_forbidden_skill(1254));
        assert!(is_olympiad_forbidden_skill(1255));
        assert!(!is_olympiad_forbidden_skill(1177));
        assert!(is_olympiad_forbidden_weapon(6611));
        assert!(is_olympiad_forbidden_weapon(6621));
        assert!(!is_olympiad_forbidden_weapon(6610));
        assert!(is_olympiad_forbidden_item(736));
        assert!(is_olympiad_forbidden_item(737));
        assert!(is_olympiad_forbidden_item(6611));
        assert!(!is_olympiad_forbidden_item(1463));

        // Hero Infinity weapon passive & crit-side skill mappings.
        assert_eq!(HERO_WEAPON_PASSIVE_SKILLS.len(), 11);
        assert_eq!(HERO_WEAPON_CRIT_SIDE_SKILLS.len(), 10);
        assert_eq!(hero_weapon_passive_skill_id(6611), Some(3578));
        assert_eq!(hero_weapon_passive_skill_id(6612), Some(3582));
        assert_eq!(hero_weapon_passive_skill_id(6621), Some(3591));
        assert_eq!(hero_weapon_passive_skill_id(6610), None);
        assert_eq!(hero_weapon_crit_side_skill_id(6611), Some(3579));
        assert_eq!(hero_weapon_crit_side_skill_id(6612), None);
        assert_eq!(hero_weapon_crit_side_skill_id(6614), Some(3598));
        assert_eq!(hero_weapon_crit_side_skill_id(6621), Some(3592));
        assert!(!C4_ACTIVE_HERO_SKILL_GRANT);
        assert_eq!(HERO_CIRCLET_ITEM_ID, 6842);
    }
}
