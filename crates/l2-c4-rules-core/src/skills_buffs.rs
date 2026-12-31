//! Pure Chronicle 4 rules for skills, dance/song MP stacking, split MP consume,
//! cast interruption, skill reflection, and resurrection offer guards.

/// Music skill group sharing the `+100%` MP cost stacking penalty per active song or dance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MusicGroup {
    Song,
    Dance,
}

/// Classifies a C4 skill ID into its [`MusicGroup`], if it is a Song or Dance.
#[inline]
pub fn music_group_for_skill(skill_id: i32) -> Option<MusicGroup> {
    match skill_id {
        264..=270 | 304..=306 | 308 | 349 | 363..=364 => Some(MusicGroup::Song),
        271..=277 | 307 | 309..=311 | 365..=366 => Some(MusicGroup::Dance),
        _ => None,
    }
}

/// Computes C4 Dance/Song MP cost with `+100%` stacking per already-active skill
/// in the same [`MusicGroup`] and the caster's `danceMpConsumeMul` modifier.
#[inline]
pub fn c4_dance_song_mp_cost(
    base_mp: f64,
    active_same_group_count: usize,
    dance_mp_consume_mul: f64,
) -> f64 {
    if !base_mp.is_finite() || base_mp <= 0.0 {
        return 0.0;
    }
    let mul = if dance_mp_consume_mul.is_finite() && dance_mp_consume_mul >= 0.0 {
        dance_mp_consume_mul
    } else {
        1.0
    };
    let stack_mul = 1.0 + active_same_group_count as f64;
    (base_mp * stack_mul * mul).max(0.0)
}

/// Splits a skill's MP consumption into `(mp_consume1, mp_consume2)` deducted at
/// cast start (`0x48`) and cast completion (`0x76`) respectively.
///
/// Uses explicit `(mp_consume1, mp_consume2)` from skill data whenever either is
/// positive. For magic skills lacking explicit split fields, applies the canonical
/// C4 20%/80% initial/completion split (`mp1 >= 1`, `mp2 = total - mp1`). Physical,
/// song, and dance skills without explicit split fields deduct everything on completion.
#[inline]
pub fn c4_split_mp_consume(
    mp_consume1: f64,
    mp_consume2: f64,
    mp_consume_total: f64,
    is_magic: bool,
) -> (f64, f64) {
    let explicit1 = if mp_consume1.is_finite() {
        mp_consume1.max(0.0)
    } else {
        0.0
    };
    let explicit2 = if mp_consume2.is_finite() {
        mp_consume2.max(0.0)
    } else {
        0.0
    };
    if explicit1 > 0.0 || explicit2 > 0.0 {
        return (explicit1, explicit2);
    }
    let total = if mp_consume_total.is_finite() {
        mp_consume_total.max(0.0)
    } else {
        0.0
    };
    if total <= 0.0 {
        return (0.0, 0.0);
    }
    if is_magic {
        let mp1 = (total * 0.2).round().max(1.0).min(total);
        let mp2 = (total - mp1).max(0.0);
        (mp1, mp2)
    } else {
        (0.0, total)
    }
}

/// Chronicle 4 cast-interrupt chance in percent (`[0.0, 98.0]`):
/// `ratio = trunc(max(0, damage * cancel_mul + cancel_add)) / target_max_hp`;
/// if `target_level + target_men * 0.125 - attacker_level < ratio * 100.0`,
/// returns `clamp(floor(ratio * 200.0), 0.0, 98.0)`, otherwise `5.0`.
#[allow(clippy::too_many_arguments)]
#[inline]
pub fn c4_cast_break_chance_pct(
    damage: f64,
    target_max_hp: f64,
    target_level: i32,
    attacker_level: i32,
    target_men: i32,
    cancel_mul: f64,
    cancel_add: f64,
) -> f64 {
    if !damage.is_finite() || !target_max_hp.is_finite() || damage <= 0.0 || target_max_hp <= 0.0 {
        return 0.0;
    }
    let mul = if cancel_mul.is_finite() { cancel_mul } else { 1.0 };
    let add = if cancel_add.is_finite() { cancel_add } else { 0.0 };
    let adj_damage = (damage * mul + add).trunc().max(0.0);
    let ratio = adj_damage / target_max_hp;
    let threshold =
        f64::from(target_level) + f64::from(target_men) * 0.125 - f64::from(attacker_level);
    if threshold < ratio * 100.0 {
        (ratio * 200.0).floor().clamp(0.0, 98.0)
    } else {
        5.0
    }
}

/// Evaluates whether a hit interrupts an active player cast for `roll_0_to_100` in `[0, 100)`.
#[allow(clippy::too_many_arguments)]
#[inline]
pub fn c4_cast_break_rolls(
    damage: f64,
    target_max_hp: f64,
    target_level: i32,
    attacker_level: i32,
    target_men: i32,
    cancel_mul: f64,
    cancel_add: f64,
    roll_0_to_100: f64,
) -> bool {
    if !roll_0_to_100.is_finite() || roll_0_to_100 < 0.0 {
        return false;
    }
    let pct = c4_cast_break_chance_pct(
        damage,
        target_max_hp,
        target_level,
        attacker_level,
        target_men,
        cancel_mul,
        cancel_add,
    );
    pct > 0.0 && roll_0_to_100 < pct
}

/// Three-bucket C4 skill reflection (`0` = physical, `1` = magic, `2` = other/song/dance).
/// Friendly heals and buffs (`!is_offensive_debuff`) are never reflected.
#[inline]
pub fn c4_skill_reflect_applies_bucket(
    is_offensive_debuff: bool,
    bucket: u8,
    reflect_physic_pct: f64,
    reflect_magic_pct: f64,
    reflect_other_pct: f64,
    roll_0_to_100: f64,
) -> bool {
    if !is_offensive_debuff || !roll_0_to_100.is_finite() {
        return false;
    }
    let raw = match bucket {
        0 => reflect_physic_pct,
        1 => reflect_magic_pct,
        _ => reflect_other_pct,
    };
    if !raw.is_finite() {
        return false;
    }
    let chance = raw.clamp(0.0, 100.0);
    chance > 0.0 && roll_0_to_100 < chance
}

/// Pending resurrection confirmation dialog offer held by a dead player session.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PendingResurrectOffer {
    pub requester_id: i32,
    pub restore_pct: f64,
    pub expires_at_ms: i64,
}

/// Returns `true` when an incoming resurrection offer may replace `existing`.
/// Expired or absent offers are always replaced; active offers are replaced only
/// when `incoming_pct` is strictly higher than `existing.restore_pct`.
#[inline]
pub fn should_replace_resurrect_offer(
    existing: Option<&PendingResurrectOffer>,
    incoming_pct: f64,
    now_ms: i64,
) -> bool {
    let Some(cur) = existing else {
        return true;
    };
    if cur.expires_at_ms <= now_ms {
        return true;
    }
    incoming_pct.is_finite() && incoming_pct > cur.restore_pct
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn music_group_classification() {
        assert_eq!(music_group_for_skill(264), Some(MusicGroup::Song));
        assert_eq!(music_group_for_skill(270), Some(MusicGroup::Song));
        assert_eq!(music_group_for_skill(304), Some(MusicGroup::Song));
        assert_eq!(music_group_for_skill(308), Some(MusicGroup::Song));
        assert_eq!(music_group_for_skill(349), Some(MusicGroup::Song));
        assert_eq!(music_group_for_skill(364), Some(MusicGroup::Song));

        assert_eq!(music_group_for_skill(271), Some(MusicGroup::Dance));
        assert_eq!(music_group_for_skill(277), Some(MusicGroup::Dance));
        assert_eq!(music_group_for_skill(307), Some(MusicGroup::Dance));
        assert_eq!(music_group_for_skill(311), Some(MusicGroup::Dance));
        assert_eq!(music_group_for_skill(365), Some(MusicGroup::Dance));
        assert_eq!(music_group_for_skill(366), Some(MusicGroup::Dance));

        assert_eq!(music_group_for_skill(263), None);
        assert_eq!(music_group_for_skill(278), None);
        assert_eq!(music_group_for_skill(1177), None);
    }

    #[test]
    fn dance_song_mp_cost_stacks_100_pct_per_active_skill() {
        assert_eq!(c4_dance_song_mp_cost(60.0, 0, 1.0), 60.0);
        assert_eq!(c4_dance_song_mp_cost(60.0, 1, 1.0), 120.0);
        assert_eq!(c4_dance_song_mp_cost(60.0, 2, 1.0), 180.0);
        assert_eq!(c4_dance_song_mp_cost(60.0, 3, 1.0), 240.0);
        assert_eq!(c4_dance_song_mp_cost(60.0, 1, 0.5), 60.0);
        assert_eq!(c4_dance_song_mp_cost(60.0, 1, 0.0), 0.0);
        assert_eq!(c4_dance_song_mp_cost(60.0, 1, -1.0), 120.0);
        assert_eq!(c4_dance_song_mp_cost(60.0, 1, f64::NAN), 120.0);
        assert_eq!(c4_dance_song_mp_cost(0.0, 2, 1.0), 0.0);
        assert_eq!(c4_dance_song_mp_cost(-10.0, 2, 1.0), 0.0);
        assert_eq!(c4_dance_song_mp_cost(f64::NAN, 2, 1.0), 0.0);
        assert_eq!(c4_dance_song_mp_cost(f64::INFINITY, 2, 1.0), 0.0);
    }

    #[test]
    fn split_mp_consume_handles_explicit_and_fallback() {
        assert_eq!(c4_split_mp_consume(2.0, 7.0, 9.0, true), (2.0, 7.0));
        assert_eq!(c4_split_mp_consume(3.0, 0.0, 9.0, true), (3.0, 0.0));
        assert_eq!(c4_split_mp_consume(0.0, 9.0, 9.0, true), (0.0, 9.0));
        assert_eq!(c4_split_mp_consume(0.0, 0.0, 10.0, true), (2.0, 8.0));
        assert_eq!(c4_split_mp_consume(0.0, 0.0, 1.0, true), (1.0, 0.0));
        assert_eq!(c4_split_mp_consume(0.0, 0.0, 60.0, false), (0.0, 60.0));
        assert_eq!(c4_split_mp_consume(0.0, 0.0, 0.0, true), (0.0, 0.0));
        assert_eq!(c4_split_mp_consume(-1.0, -2.0, -5.0, true), (0.0, 0.0));
        assert_eq!(c4_split_mp_consume(f64::NAN, f64::INFINITY, f64::NAN, true), (0.0, 0.0));
    }

    #[test]
    fn cast_break_scales_with_max_hp_level_crit_magic_and_cancel_add() {
        assert_eq!(c4_cast_break_chance_pct(0.0, 500.0, 40, 40, 20, 1.0, 0.0), 0.0);
        assert_eq!(c4_cast_break_chance_pct(50.0, 0.0, 40, 40, 20, 1.0, 0.0), 0.0);
        assert_eq!(c4_cast_break_chance_pct(f64::NAN, 500.0, 40, 40, 20, 1.0, 0.0), 0.0);
        assert_eq!(c4_cast_break_chance_pct(50.0, f64::NAN, 40, 40, 20, 1.0, 0.0), 0.0);

        // Positive/negative controls around threshold = target_lv + MEN*0.125 - attacker_lv.
        // At equal lv=20 and MEN=24, threshold = 3.0.
        assert_eq!(c4_cast_break_chance_pct(1.0, 100.0, 20, 20, 24, 1.0, 0.0), 5.0);
        assert_eq!(c4_cast_break_chance_pct(3.0, 100.0, 20, 20, 24, 1.0, 0.0), 5.0);
        assert_eq!(c4_cast_break_chance_pct(4.0, 100.0, 20, 20, 24, 1.0, 0.0), 8.0);
        assert_eq!(c4_cast_break_chance_pct(50.0, 500.0, 50, 40, 20, 1.0, 0.0), 5.0);
        assert_eq!(c4_cast_break_chance_pct(50.0, 500.0, 40, 40, 20, 1.0, 0.0), 20.0);
        assert_eq!(c4_cast_break_chance_pct(50.0, 500.0, 40, 50, 20, 1.0, 0.0), 20.0);
        // Higher MEN raises threshold and prevents scaling past 5%.
        assert_eq!(c4_cast_break_chance_pct(4.0, 100.0, 20, 20, 40, 1.0, 0.0), 5.0);

        // 50% maxHp caps at 98%; cancel_mul/cancel_add scale and subtract damage before trunc.
        assert_eq!(c4_cast_break_chance_pct(250.0, 500.0, 40, 40, 20, 1.0, 0.0), 98.0);
        assert_eq!(c4_cast_break_chance_pct(250.0, 500.0, 40, 40, 20, 0.5, 0.0), 50.0);
        assert_eq!(c4_cast_break_chance_pct(250.0, 500.0, 40, 40, 20, 1.0, -100.0), 60.0);
        assert_eq!(c4_cast_break_chance_pct(250.0, 500.0, 40, 40, 20, 1.0, -250.0), 5.0);
        assert_eq!(c4_cast_break_chance_pct(50.0, 500.0, 40, 40, 20, 1.0, -18.0), 12.0);
        assert_eq!(c4_cast_break_chance_pct(50.0, 500.0, 40, 40, 20, f64::NAN, f64::NAN), 20.0);
        // Attacker far above target with tiny damage enters ratio*200 branch (floor=2).
        assert_eq!(c4_cast_break_chance_pct(1.0, 100.0, 20, 30, 24, 1.0, 0.0), 2.0);
        // Tiny hit from Lv1 on Lv60 stays at 5.0% floor branch.
        assert_eq!(c4_cast_break_chance_pct(5.0, 1500.0, 60, 1, 20, 1.0, 0.0), 5.0);

        assert!(c4_cast_break_rolls(50.0, 500.0, 40, 40, 20, 1.0, 0.0, 0.0));
        assert!(!c4_cast_break_rolls(50.0, 500.0, 40, 40, 20, 1.0, 0.0, -1.0));
        assert!(c4_cast_break_rolls(50.0, 500.0, 40, 40, 20, 1.0, 0.0, 19.99));
        assert!(!c4_cast_break_rolls(50.0, 500.0, 40, 40, 20, 1.0, 0.0, 20.0));
        assert!(!c4_cast_break_rolls(250.0, 500.0, 40, 40, 20, 1.0, -250.0, 50.0));
        assert!(!c4_cast_break_rolls(0.0, 500.0, 40, 40, 20, 1.0, 0.0, 0.0));
        assert!(!c4_cast_break_rolls(500.0, 500.0, 40, 40, 20, 1.0, 0.0, f64::NAN));
    }

    #[test]
    fn skill_reflect_never_reflects_friendly_skills_and_splits_magic_physic() {
        assert!(!c4_skill_reflect_applies_bucket(false, 1, 100.0, 100.0, 0.0, 0.0));
        assert!(!c4_skill_reflect_applies_bucket(false, 0, 100.0, 100.0, 0.0, 0.0));
        assert!(c4_skill_reflect_applies_bucket(true, 1, 0.0, 30.0, 0.0, 29.9));
        assert!(!c4_skill_reflect_applies_bucket(true, 1, 100.0, 30.0, 0.0, 30.0));
        assert!(c4_skill_reflect_applies_bucket(true, 0, 30.0, 0.0, 0.0, 29.9));
        assert!(!c4_skill_reflect_applies_bucket(true, 0, 30.0, 100.0, 0.0, 30.0));
        assert!(!c4_skill_reflect_applies_bucket(true, 1, 0.0, 0.0, 0.0, 0.0));
        assert!(!c4_skill_reflect_applies_bucket(true, 1, 0.0, 0.0, 0.0, -1.0));
        assert!(!c4_skill_reflect_applies_bucket(true, 1, 100.0, f64::NAN, 0.0, 0.0));
        assert!(!c4_skill_reflect_applies_bucket(true, 1, 0.0, 50.0, 0.0, f64::NAN));
        assert!(c4_skill_reflect_applies_bucket(true, 1, 0.0, 150.0, 0.0, 99.9));
        // 3rd bucket ("other" / song / dance) isolated from phys/magic.
        assert!(c4_skill_reflect_applies_bucket(true, 2, 0.0, 0.0, 40.0, 39.9));
        assert!(!c4_skill_reflect_applies_bucket(true, 2, 100.0, 100.0, 40.0, 40.0));
        assert!(!c4_skill_reflect_applies_bucket(false, 2, 0.0, 0.0, 100.0, 0.0));
    }

    #[test]
    fn resurrect_offer_guard_replaces_only_when_better_or_expired() {
        assert!(should_replace_resurrect_offer(None, 20.0, 1000));
        let cur = PendingResurrectOffer {
            requester_id: 1,
            restore_pct: 60.0,
            expires_at_ms: 5000,
        };
        assert!(!should_replace_resurrect_offer(Some(&cur), 40.0, 2000));
        assert!(!should_replace_resurrect_offer(Some(&cur), 60.0, 2000));
        assert!(should_replace_resurrect_offer(Some(&cur), 60.1, 2000));
        assert!(should_replace_resurrect_offer(Some(&cur), 10.0, 5000));
        assert!(should_replace_resurrect_offer(Some(&cur), 10.0, 6000));
        assert!(!should_replace_resurrect_offer(Some(&cur), f64::NAN, 2000));
    }
}
