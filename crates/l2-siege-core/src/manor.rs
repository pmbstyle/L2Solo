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
    // C4 patch notes: up to +/-5 levels from the seed level is free, then the
    // success chance drops by 5% for every further level of difference.
    if target_level < seed.level - 5 {
        chance -= 5 * ((seed.level - 5) - target_level);
    }
    if target_level > seed.level + 5 {
        chance -= 5 * (target_level - (seed.level + 5));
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
        // Strong Type skills: s_d2..s_dh map to 4303..=4311.
        if (4303..=4311).contains(&skill_id) {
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
        assert_eq!(MANOR_SEEDS.len(), 190);
        assert_eq!(sow_success_chance(5016, 10, 10), 90);
        assert_eq!(sow_success_chance(5650, 10, 10), 20);
        // Seed-vs-target band is -5% per level outside the +/-5 band (not a flat -5).
        assert_eq!(sow_success_chance(5016, 10, 6), 90);
        assert_eq!(sow_success_chance(5016, 10, 5), 90);
        assert_eq!(sow_success_chance(5016, 4, 4), 85);
        assert_eq!(sow_success_chance(5016, 0, 0), 65);
        assert_eq!(sow_success_chance(5016, 20, 20), 65);
        assert_eq!(sow_success_chance(5016, 10, 20), 40);
        // Player-vs-target difference keeps its scaled -5%/level penalty.
        assert_eq!(sow_success_chance(5016, 20, 10), 65);
        assert_eq!(harvest_success_chance(10, 35), 1);
        assert_eq!(
            harvest_items(5650, 10, &[4305]),
            Some(HarvestItem {
                self_id: 5818,
                amount: 9
            })
        );
        assert_eq!(strong_multiplier(&[4303]), 2);
        assert_eq!(strong_multiplier(&[4303, 4304]), 6);
        assert_eq!(strong_multiplier(&[4311]), 10);
        assert_eq!(strong_multiplier(&[4305, 4311]), 40);
        assert_eq!(strong_multiplier(&[4312]), 1);
        let seed_6734 = seed_by_id(6734).expect("C4 Goddard Lv70 seed");
        assert_eq!(
            (seed_6734.level, seed_6734.crop_id, seed_6734.alternative),
            (70, 6549, true)
        );
        assert_eq!((seed_6734.seed_limit, seed_6734.crop_limit), (439, 167));
        let seed_5016 = seed_by_id(5016).expect("C4 Gludio Lv10 seed");
        assert_eq!((seed_5016.seed_limit, seed_5016.crop_limit), (8100, 9000));
        // Extra pre-cutover non-C4 seeds are not part of the C4 manor catalog.
        assert!(seed_by_id(5045).is_none());
        assert!(seed_by_id(5679).is_none());
        // Negative controls for unknown seed ID
        assert!(seed_by_id(999_999).is_none());
        assert_eq!(sow_success_chance(999_999, 10, 10), 0);
        assert!(harvest_items(999_999, 10, &[]).is_none());
    }
}
