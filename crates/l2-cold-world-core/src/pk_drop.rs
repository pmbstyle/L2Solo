#![forbid(unsafe_code)]

//! C4 PK death-drop policy matching `PkDropPolicy.js`: a chaotic character
//! (karma > 0) with at least 5 PKs rolls a configured drop chance, then each
//! eligible inventory item drops on its own chance (50% in the bag, 10% for a
//! worn weapon, 40% for other worn gear) until 10 items have dropped.

use crate::rng::ColdRng;

/// `PkDropPolicy.MIN_PK`: minimum PK count before a death can drop items.
pub const PK_DROP_MIN_PK: i32 = 5;
/// `PkDropPolicy.DROP_CHANCE`: default `KarmaRateDrop` roll (70%).
pub const PK_DROP_DEFAULT_CHANCE: f64 = 0.7;
/// `PkDropPolicy.MAX_DROPS`: maximum items dropped by one death.
pub const PK_DROP_MAX_DROPS: usize = 10;
/// C4 item ids excluded from PK drops in the policy (`57` Adena, `5575`).
pub const PK_DROP_EXCLUDED_IDS: [u32; 2] = [57, 5575];
/// C4 beginner shot ids restricted from dropping (`C4BeginnerShots`).
pub const PK_DROP_BEGINNER_SHOT_IDS: [u32; 2] = [5789, 5790];
/// C4 hero jewelry ids (6611..=6621) excluded from PK drops.
pub const PK_DROP_HERO_ID_RANGE: std::ops::RangeInclusive<u32> = 6611..=6621;

/// `PkDropPolicy.enabled`: karma > 0 and at least 5 PKs.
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

/// `PkDropPolicy.dropChance`: a configured `General.pkDeathDropChance` in
/// `[0, 1]` wins; anything else falls back to the C4 default 70%.
#[inline]
pub fn pk_drop_configured_chance(configured: f64) -> f64 {
    if configured.is_finite() && (0.0..=1.0).contains(&configured) {
        configured
    } else {
        PK_DROP_DEFAULT_CHANCE
    }
}

/// `PkDropPolicy.chance`: bag item 50%, worn weapon 10%, other worn gear 40%.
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

/// `PkDropPolicy.rollPlan`: the first draw decides whether anything drops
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
        assert!(pk_drop_enabled(1, 5));
        assert!(pk_drop_enabled(240, 5));
        assert!(!pk_drop_enabled(0, 5));
        assert!(!pk_drop_enabled(240, 4));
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
        assert!(pk_death_drop_allowed(240, 5, PkDeathDropContext::default()));
        assert!(!pk_death_drop_allowed(240, 4, PkDeathDropContext::default()));
        assert!(!pk_death_drop_allowed(0, 5, PkDeathDropContext::default()));
        // Pre-cutover Die.js: active siege / arena-duel skips the drop.
        let siege = PkDeathDropContext {
            siege_or_arena: true,
            ..Default::default()
        };
        assert!(!pk_death_drop_allowed(240, 5, siege));
        // C4 PvP-zone guard: a playable killer in a PvP zone skips the drop.
        let pvp = PkDeathDropContext {
            pvp_zone_with_playable_killer: true,
            ..Default::default()
        };
        assert!(!pk_death_drop_allowed(240, 5, pvp));
        // C4 either-direction clan-war guard only applies with no karma; the karma
        // branch still rolls.
        let war = PkDeathDropContext {
            clan_war_either_direction: true,
            ..Default::default()
        };
        assert!(pk_death_drop_allowed(240, 5, war));
        assert!(!pk_death_drop_allowed(0, 5, war));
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

        // At most 10 items drop even when every chance succeeds.
        let many = vec![PkDropCandidate { equipped: false, is_weapon: false }; 15];
        let rolls = vec![0.0; 16];
        let mut rng = SliceRng::new(&rolls, 0.0);
        let picked = roll_pk_drop_plan(&many, 1.0, &mut rng);
        assert_eq!(picked, (0..10).collect::<Vec<_>>());
        // The loop stops at 10 drops and does not draw for later candidates.
        assert_eq!(rng.used(), 11);
    }
}
