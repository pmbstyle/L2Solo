#![forbid(unsafe_code)]

//! C4 PK death-drop policy:
//!
//! * Canonical C4 karma-scaled chaotic drop curve (`C4_PK_DROP_DEFAULT_CHANCE`,
//!   `pk_drop_karma_bag_pct`, `pk_drop_karma_weapon_pct`,
//!   `pk_drop_karma_item_chance`, `roll_pk_drop_plan_for_karma`): a chaotic
//!   character (`karma > 0`, `pk >= 6`) rolls each eligible item directly
//!   against `bag = clamp((karma * 30) / 2480 - 5, 1, 30)%` (bag and equipped
//!   non-weapon gear) or `weapon = max(1, bag / 3)%` (equipped weapon), scaled
//!   by `0.25` on battlefield deaths, up to 5 drops.
//! * Legacy pre-cutover compatibility constants/helpers (`PK_DROP_DEFAULT_CHANCE`,
//!   `pk_drop_configured_chance`, `pk_drop_item_chance`, `roll_pk_drop_plan`)
//!   are retained for pinned historical conformance vectors.

use crate::rng::ColdRng;

/// Minimum PK count before a chaotic death can drop items (canonical C4: 6).
pub const PK_DROP_MIN_PK: i32 = 6;
/// Canonical C4 global PK drop gate (no separate 70% roll; each item rolls its
/// own karma-scaled rate).
pub const C4_PK_DROP_DEFAULT_CHANCE: f64 = 1.0;
/// Legacy `PkDropPolicy.DROP_CHANCE`: historical default `KarmaRateDrop` roll (70%).
pub const PK_DROP_DEFAULT_CHANCE: f64 = 0.7;
/// Maximum items dropped by one chaotic death (canonical C4: 5).
pub const PK_DROP_MAX_DROPS: usize = 5;
/// C4 karma-drop curve numerator (`(karma * 30) / 2480 - 5`).
const PK_DROP_KARMA_NUMERATOR: i64 = 30;
/// C4 karma-drop curve divisor (`(karma * 30) / 2480 - 5`).
const PK_DROP_KARMA_DIVISOR: i64 = 2480;
/// C4 karma-drop curve offset (`(karma * 30) / 2480 - 5`).
const PK_DROP_KARMA_OFFSET: i64 = 5;
/// C4 karma-drop battlefield multiplier (25% of open-field rate).
const PK_DROP_BATTLEFIELD_SCALE: f64 = 0.25;
/// C4 item ids excluded from PK drops in the policy (`57` Adena, `5575`).
pub const PK_DROP_EXCLUDED_IDS: [u32; 2] = [57, 5575];
/// C4 beginner shot ids restricted from dropping (`C4BeginnerShots`).
pub const PK_DROP_BEGINNER_SHOT_IDS: [u32; 2] = [5789, 5790];
/// C4 hero jewelry ids (6611..=6621) excluded from PK drops.
pub const PK_DROP_HERO_ID_RANGE: std::ops::RangeInclusive<u32> = 6611..=6621;

/// Canonical C4 PK drop gate: karma > 0 and at least 6 PKs.
#[inline]
pub fn pk_drop_enabled(karma: i32, pk: i32) -> bool {
    karma > 0 && pk >= PK_DROP_MIN_PK
}

/// Death-context guards for the karma PK item-drop branch.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PkDeathDropContext {
    /// Pre-cutover JS `Die.js`: an active siege or arena/duel participant skips
    /// the drop (`!siege && !duelForActor(actor)`; `PkDeathDrop.drop` also
    /// refuses ephemeral arena sessions).
    pub siege_or_arena: bool,
    /// C4 `L2PcInstance.onDieDropItem`: a PvP-zone death with a playable killer
    /// (`(!isInsideZone(ZONE_PVP) || pk == null)`) skips the drop.
    pub pvp_zone_with_playable_killer: bool,
    /// C4 `onDieDropItem`: a playable killer in an either-direction clan war
    /// (killer's clan `isAtWarWith` the victim's clan OR the victim's clan
    /// `isAtWarWith` the killer's clan; the C4 guard is an OR, not only mutual
    /// declarations) returns before any drop while the victim has no karma.
    /// The karma branch itself requires `karma > 0`, so this guard only applies
    /// to the deferred non-karma NPC-kill branch; it is modelled so the criteria
    /// stay complete.
    pub clan_war_either_direction: bool,
}

/// `PkDropPolicy.enabled` combined with the death-context exemptions.
#[inline]
pub fn pk_death_drop_allowed(karma: i32, pk: i32, guards: PkDeathDropContext) -> bool {
    if guards.siege_or_arena || guards.pvp_zone_with_playable_killer {
        return false;
    }
    if guards.clan_war_either_direction && karma <= 0 {
        return false;
    }
    pk_drop_enabled(karma, pk)
}

/// Legacy `PkDropPolicy.dropChance`: a configured `General.pkDeathDropChance` in
/// `[0, 1]` wins; anything else falls back to the historical default 70%.
#[inline]
pub fn pk_drop_configured_chance(configured: f64) -> f64 {
    if configured.is_finite() && (0.0..=1.0).contains(&configured) {
        configured
    } else {
        PK_DROP_DEFAULT_CHANCE
    }
}

/// Canonical C4 `General.pkDeathDropChance` sanitizer: a finite value in
/// `[0, 1]` wins; anything else falls back to `C4_PK_DROP_DEFAULT_CHANCE` (1.0).
#[inline]
pub fn c4_pk_drop_configured_chance(configured: f64) -> f64 {
    if configured.is_finite() && (0.0..=1.0).contains(&configured) {
        configured
    } else {
        C4_PK_DROP_DEFAULT_CHANCE
    }
}

/// Canonical C4 chaotic drop-rate percentage for bag items and equipped
/// non-weapon gear: `clamp((karma * 30) / 2480 - 5, 1, 30)`.
#[inline]
pub const fn pk_drop_karma_bag_pct(karma: i32) -> i32 {
    let k = if karma > 0 { karma as i64 } else { 0 };
    let r = (k * PK_DROP_KARMA_NUMERATOR) / PK_DROP_KARMA_DIVISOR - PK_DROP_KARMA_OFFSET;
    if r < 1 {
        1
    } else if r > 30 {
        30
    } else {
        r as i32
    }
}

/// Canonical C4 chaotic drop-rate percentage for an equipped weapon:
/// `max(1, min(30, (karma * 30) / 2480 - 5) / 3)`.
#[inline]
pub const fn pk_drop_karma_weapon_pct(karma: i32) -> i32 {
    let wep = pk_drop_karma_bag_pct(karma) / 3;
    if wep < 1 {
        1
    } else {
        wep
    }
}

/// Canonical C4 chaotic per-item drop probability in `[0.0, 0.30]`, scaled by
/// `0.25` on battlefield deaths (`https://l2hub.info/c4/items`). Bag items and
/// equipped non-weapon gear use [`pk_drop_karma_bag_pct`]; equipped weapons use
/// [`pk_drop_karma_weapon_pct`].
#[inline]
pub fn pk_drop_karma_item_chance(
    karma: i32,
    equipped: bool,
    is_weapon: bool,
    battlefield: bool,
) -> f64 {
    let pct = if equipped && is_weapon {
        pk_drop_karma_weapon_pct(karma)
    } else {
        pk_drop_karma_bag_pct(karma)
    };
    let rate = f64::from(pct) / 100.0;
    if battlefield {
        rate * PK_DROP_BATTLEFIELD_SCALE
    } else {
        rate
    }
}

/// Legacy `PkDropPolicy.chance`: bag item 50%, worn weapon 10%, other worn gear 40%.
#[inline]
pub fn pk_drop_item_chance(equipped: bool, is_weapon: bool) -> f64 {
    if !equipped {
        0.5
    } else if is_weapon {
        0.1
    } else {
        0.4
    }
}

/// A concrete inventory item checked against `PkDropPolicy.eligible`.
#[derive(Debug, Clone, Copy)]
pub struct PkDropItemInfo<'a> {
    pub self_id: u32,
    pub kind: &'a str,
    pub amount: i64,
    pub is_quest: bool,
    pub is_shadow: bool,
    pub is_hero: bool,
    pub is_starter: bool,
    pub is_newbie: bool,
    pub droppable: bool,
    pub pet_locked: bool,
}

impl PkDropItemInfo<'_> {
    /// `PkDropPolicy.eligible`: the item may be dropped on PK death.
    pub fn eligible(&self) -> bool {
        let id = self.self_id;
        if id == 0 || PK_DROP_EXCLUDED_IDS.contains(&id) {
            return false;
        }
        if self.is_starter || PK_DROP_BEGINNER_SHOT_IDS.contains(&id) {
            return false;
        }
        if self.is_hero || PK_DROP_HERO_ID_RANGE.contains(&id) {
            return false;
        }
        if self.is_quest || self.is_shadow || self.is_newbie || !self.droppable || self.pet_locked {
            return false;
        }
        let kind = self.kind.to_ascii_lowercase();
        if kind.contains("quest") || kind.contains("shadow") || kind.contains("hero") {
            return false;
        }
        self.amount > 0
    }
}

/// A candidate that passed `PkDropItemInfo::eligible` and enters the roll.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PkDropCandidate {
    pub equipped: bool,
    pub is_weapon: bool,
}

/// Canonical C4 chaotic drop roll: when `drop_chance < 1.0`, draws one global
/// gate roll first (`rng() < drop_chance`); at the canonical default `1.0`, rolls
/// each eligible candidate directly against [`pk_drop_karma_item_chance`] in
/// inventory order until `PK_DROP_MAX_DROPS` items have dropped. Returns
/// candidate indexes in inventory order.
pub fn roll_pk_drop_plan_for_karma<R: ColdRng>(
    candidates: &[PkDropCandidate],
    karma: i32,
    battlefield: bool,
    drop_chance: f64,
    rng: &mut R,
) -> Vec<usize> {
    let mut drops = Vec::new();
    if candidates.is_empty() || !drop_chance.is_finite() || drop_chance <= 0.0 {
        return drops;
    }
    if drop_chance < 1.0 && rng.next_f64() >= drop_chance {
        return drops;
    }
    for (index, candidate) in candidates.iter().enumerate() {
        if drops.len() >= PK_DROP_MAX_DROPS {
            break;
        }
        let chance =
            pk_drop_karma_item_chance(karma, candidate.equipped, candidate.is_weapon, battlefield);
        if rng.next_f64() < chance {
            drops.push(index);
        }
    }
    drops
}

/// Legacy `PkDropPolicy.rollPlan`: the first draw decides whether anything drops
/// (`rng() < dropChance`); each candidate then draws its own chance in
/// inventory order until `MAX_DROPS` items have dropped. Returns candidate
/// indexes in inventory order.
pub fn roll_pk_drop_plan<R: ColdRng>(
    candidates: &[PkDropCandidate],
    drop_chance: f64,
    rng: &mut R,
) -> Vec<usize> {
    let mut drops = Vec::new();
    if candidates.is_empty() {
        return drops;
    }
    if rng.next_f64() >= drop_chance {
        return drops;
    }
    for (index, candidate) in candidates.iter().enumerate() {
        if drops.len() >= PK_DROP_MAX_DROPS {
            break;
        }
        let chance = pk_drop_item_chance(candidate.equipped, candidate.is_weapon);
        if rng.next_f64() < chance {
            drops.push(index);
        }
    }
    drops
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::SliceRng;

    fn info<'a>(kind: &'a str) -> PkDropItemInfo<'a> {
        PkDropItemInfo {
            self_id: 1001,
            kind,
            amount: 1,
            is_quest: false,
            is_shadow: false,
            is_hero: false,
            is_starter: false,
            is_newbie: false,
            droppable: true,
            pet_locked: false,
        }
    }

    #[test]
    fn eligibility_mirrors_pk_drop_policy() {
        assert!(info("Weapon.Sword").eligible());
        assert!(info("Other.Potion").eligible());
        // Excluded ids: Adena, 5575, beginner shots, hero jewelry.
        for id in [57, 5575, 5789, 5790, 6611, 6621] {
            let mut item = info("Other.None");
            item.self_id = id;
            assert!(!item.eligible(), "id {id} must never drop");
        }
        // Quest, shadow, hero, starter, newbie, non-droppable and pet-locked.
        let mut item = info("Other.Quest");
        assert!(!item.eligible());
        item = info("Weapon.Sword");
        item.is_quest = true;
        assert!(!item.eligible());
        item = info("Weapon.Sword");
        item.is_starter = true;
        assert!(!item.eligible());
        item = info("Weapon.Sword");
        item.is_hero = true;
        assert!(!item.eligible());
        item = info("Armor.Shadow");
        assert!(!item.eligible());
        item = info("Armor.Hero");
        assert!(!item.eligible());
        item = info("Weapon.Sword");
        item.is_shadow = true;
        assert!(!item.eligible());
        item = info("Weapon.Sword");
        item.is_newbie = true;
        assert!(!item.eligible());
        item = info("Weapon.Sword");
        item.droppable = false;
        assert!(!item.eligible());
        item = info("Weapon.Sword");
        item.pet_locked = true;
        assert!(!item.eligible());
        item = info("Weapon.Sword");
        item.amount = 0;
        assert!(!item.eligible());
        item = info("Weapon.Sword");
        item.self_id = 0;
        assert!(!item.eligible());
    }

    #[test]
    fn drop_chance_and_item_chances_match_policy() {
        assert!(pk_drop_enabled(1, 6));
        assert!(pk_drop_enabled(240, 6));
        assert!(!pk_drop_enabled(0, 6));
        assert!(!pk_drop_enabled(240, 5));
        assert_eq!(pk_drop_configured_chance(0.7), 0.7);
        assert_eq!(pk_drop_configured_chance(0.0), 0.0);
        assert_eq!(pk_drop_configured_chance(1.0), 1.0);
        assert_eq!(pk_drop_configured_chance(-0.1), 0.7);
        assert_eq!(pk_drop_configured_chance(1.1), 0.7);
        assert_eq!(pk_drop_configured_chance(f64::NAN), 0.7);
        assert_eq!(pk_drop_item_chance(false, true), 0.5);
        assert_eq!(pk_drop_item_chance(false, false), 0.5);
        assert_eq!(pk_drop_item_chance(true, true), 0.1);
        assert_eq!(pk_drop_item_chance(true, false), 0.4);
    }

    #[test]
    fn death_drop_guards_follow_js_and_available_c4_guards() {
        assert!(pk_death_drop_allowed(240, 6, PkDeathDropContext::default()));
        assert!(!pk_death_drop_allowed(240, 5, PkDeathDropContext::default()));
        assert!(!pk_death_drop_allowed(0, 6, PkDeathDropContext::default()));
        // Pre-cutover Die.js: active siege / arena-duel skips the drop.
        let siege = PkDeathDropContext {
            siege_or_arena: true,
            ..Default::default()
        };
        assert!(!pk_death_drop_allowed(240, 6, siege));
        // C4 PvP-zone guard: a playable killer in a PvP zone skips the drop.
        let pvp = PkDeathDropContext {
            pvp_zone_with_playable_killer: true,
            ..Default::default()
        };
        assert!(!pk_death_drop_allowed(240, 6, pvp));
        // C4 either-direction clan-war guard only applies with no karma; the karma
        // branch still rolls.
        let war = PkDeathDropContext {
            clan_war_either_direction: true,
            ..Default::default()
        };
        assert!(pk_death_drop_allowed(240, 6, war));
        assert!(!pk_death_drop_allowed(0, 6, war));
    }

    #[test]
    fn roll_plan_draws_global_roll_then_thresholds_in_order() {
        let candidates = [
            PkDropCandidate { equipped: false, is_weapon: false }, // 0.5
            PkDropCandidate { equipped: true, is_weapon: true },   // 0.1
            PkDropCandidate { equipped: true, is_weapon: false },  // 0.4
        ];
        // Global roll 0.69 < 0.7 (drops allowed), then 0.49<0.5 drop, 0.10<0.1 false,
        // 0.39<0.4 drop.
        let mut rng = SliceRng::new(&[0.69, 0.49, 0.10, 0.39], 1.0);
        assert_eq!(roll_pk_drop_plan(&candidates, 0.7, &mut rng), vec![0, 2]);
        assert_eq!(rng.used(), 4);

        // Global roll 0.70 fails and consumes only that one draw.
        let mut rng = SliceRng::new(&[0.70, 0.0, 0.0, 0.0], 1.0);
        assert!(roll_pk_drop_plan(&candidates, 0.7, &mut rng).is_empty());
        assert_eq!(rng.used(), 1);

        // Empty inventory consumes no draw.
        let mut rng = SliceRng::new(&[0.0], 1.0);
        assert!(roll_pk_drop_plan(&[], 0.7, &mut rng).is_empty());
        assert_eq!(rng.used(), 0);

        // At most 5 items drop even when every chance succeeds.
        let many = vec![PkDropCandidate { equipped: false, is_weapon: false }; 15];
        let rolls = vec![0.0; 16];
        let mut rng = SliceRng::new(&rolls, 0.0);
        let picked = roll_pk_drop_plan(&many, 1.0, &mut rng);
        assert_eq!(picked, (0..5).collect::<Vec<_>>());
        // The loop stops at 5 drops and does not draw for later candidates.
        assert_eq!(rng.used(), 6);
    }

    #[test]
    fn c4_karma_rate_curve_and_roll_plan_match_canonical_formula() {
        assert_eq!(C4_PK_DROP_DEFAULT_CHANCE, 1.0);
        assert_eq!(c4_pk_drop_configured_chance(0.4), 0.4);
        assert_eq!(c4_pk_drop_configured_chance(-0.1), 1.0);
        assert_eq!(c4_pk_drop_configured_chance(1.5), 1.0);
        assert_eq!(c4_pk_drop_configured_chance(f64::NAN), 1.0);

        for (karma, exp_bag, exp_wep) in [
            (0, 1, 1),
            (1, 1, 1),
            (500, 1, 1),
            (1000, 7, 2),
            (1500, 13, 4),
            (2480, 25, 8),
            (3000, 30, 10),
            (10_000, 30, 10),
        ] {
            assert_eq!(pk_drop_karma_bag_pct(karma), exp_bag, "bag pct at karma={karma}");
            assert_eq!(pk_drop_karma_weapon_pct(karma), exp_wep, "weapon pct at karma={karma}");
            assert!((pk_drop_karma_item_chance(karma, false, false, false) - f64::from(exp_bag) / 100.0).abs() < 1e-12);
            assert!((pk_drop_karma_item_chance(karma, false, true, false) - f64::from(exp_bag) / 100.0).abs() < 1e-12);
            assert!((pk_drop_karma_item_chance(karma, true, false, false) - f64::from(exp_bag) / 100.0).abs() < 1e-12);
            assert!((pk_drop_karma_item_chance(karma, true, true, false) - f64::from(exp_wep) / 100.0).abs() < 1e-12);
            // Battlefield scales both rates by 0.25.
            assert!((pk_drop_karma_item_chance(karma, false, false, true) - f64::from(exp_bag) / 400.0).abs() < 1e-12);
            assert!((pk_drop_karma_item_chance(karma, true, true, true) - f64::from(exp_wep) / 400.0).abs() < 1e-12);
        }

        // Large karma stays bounded at 30%/10% without i32 overflow.
        assert_eq!(pk_drop_karma_bag_pct(i32::MAX), 30);
        assert_eq!(pk_drop_karma_weapon_pct(i32::MAX), 10);

        let candidates = [
            PkDropCandidate { equipped: false, is_weapon: false }, // 25% at karma 2480
            PkDropCandidate { equipped: true, is_weapon: true },   // 8%
            PkDropCandidate { equipped: true, is_weapon: false },  // 25%
        ];
        // Positive control: canonical default 1.0 skips global gate draw and rolls each item directly.
        let mut rng = SliceRng::new(&[0.249, 0.08, 0.249], 1.0);
        assert_eq!(roll_pk_drop_plan_for_karma(&candidates, 2480, false, 1.0, &mut rng), vec![0, 2]);
        assert_eq!(rng.used(), 3);

        // Negative control: battlefield 0.25x lowers 25% -> 6.25% and 8% -> 2%.
        let mut rng = SliceRng::new(&[0.0625, 0.019, 0.0624], 1.0);
        assert_eq!(roll_pk_drop_plan_for_karma(&candidates, 2480, true, 1.0, &mut rng), vec![1, 2]);
        assert_eq!(rng.used(), 3);

        // Negative control: configured global gate < 1.0 rejects on first draw.
        let mut rng = SliceRng::new(&[0.5, 0.0, 0.0, 0.0], 1.0);
        assert!(roll_pk_drop_plan_for_karma(&candidates, 2480, false, 0.5, &mut rng).is_empty());
        assert_eq!(rng.used(), 1);

        // Zero configured chance consumes no draws.
        let mut rng = SliceRng::new(&[0.0], 0.0);
        assert!(roll_pk_drop_plan_for_karma(&candidates, 2480, false, 0.0, &mut rng).is_empty());
        assert_eq!(rng.used(), 0);

        // Max-5 cap enforced without extra draws.
        let many = vec![PkDropCandidate { equipped: false, is_weapon: false }; 10];
        let rolls = vec![0.0; 10];
        let mut rng = SliceRng::new(&rolls, 0.0);
        assert_eq!(roll_pk_drop_plan_for_karma(&many, 3000, false, 1.0, &mut rng), vec![0, 1, 2, 3, 4]);
        assert_eq!(rng.used(), 5);
    }
}
