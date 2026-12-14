//! Pure-safe C4 manor seed lookup, sowing/harvesting success chances, and crop yield.

use crate::manor_data::{ManorSeed, MANOR_SEEDS};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HarvestItem {
    pub self_id: i32,
    pub amount: i32,
}

pub fn seed_by_id(seed_id: i32) -> Option<ManorSeed> {
    MANOR_SEEDS
        .binary_search_by_key(&seed_id, |s| s.seed_id)
        .ok()
        .map(|idx| MANOR_SEEDS[idx])
}

pub fn sow_success_chance(seed_id: i32, player_level: i32, target_level: i32) -> i32 {
    let Some(seed) = seed_by_id(seed_id) else {
        return 0;
    };
    let mut chance = if seed.alternative { 20 } else { 90 };
    if target_level < seed.level - 5 {
        chance -= 5;
    }
    if target_level > seed.level + 5 {
        chance -= 5;
    }
    let diff = (player_level - target_level).abs();
    if diff > 5 {
        chance -= 5 * (diff - 5);
    }
    chance.max(1)
}

pub fn harvest_success_chance(player_level: i32, target_level: i32) -> i32 {
    let diff = (player_level - target_level).abs();
    let penalty = if diff > 5 { (diff - 5) * 5 } else { 0 };
    (100 - penalty).max(1)
}

pub fn strong_multiplier(skill_ids: &[i32]) -> i32 {
    let mut mult = 1;
    for &skill_id in skill_ids {
        if (4303..=4310).contains(&skill_id) {
            mult *= skill_id - 4301;
        }
    }
    mult
}

pub fn harvest_items(seed_id: i32, target_level: i32, skill_ids: &[i32]) -> Option<HarvestItem> {
    let seed = seed_by_id(seed_id)?;
    let mut count = strong_multiplier(skill_ids);
    let diff = target_level - (seed.level - 5);
    if diff > 0 {
        count += diff;
    }
    Some(HarvestItem {
        self_id: seed.crop_id,
        amount: count,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_seeds_and_chances_and_strong_mob_yield() {
        assert_eq!(MANOR_SEEDS.len(), 191);
        assert_eq!(sow_success_chance(5016, 10, 10), 90);
        assert_eq!(sow_success_chance(5650, 10, 10), 20);
        assert_eq!(harvest_success_chance(10, 35), 1);
        assert_eq!(
            harvest_items(5650, 10, &[4305]),
            Some(HarvestItem {
                self_id: 5818,
                amount: 9
            })
        );
        // Negative controls for unknown seed ID
        assert!(seed_by_id(999_999).is_none());
        assert_eq!(sow_success_chance(999_999, 10, 10), 0);
        assert!(harvest_items(999_999, 10, &[]).is_none());
    }
}
