//! A hunter is checked at the start of each pull. Re-equip recalculates
//! the usable grade once. The search over rooms reads three bytes per gate.
use super::super::profile::Kit;
use super::*;
use l2_bot_travel_core::spot_index_ground as rule;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Gate {
    #[default]
    Free,
    Island,
    Mines,
    Grade(u8),
    Deep,
    Party,
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::game_server::bots) struct Ground {
    gate: Gate,
    low: u8,
    high: u8,
}

impl Ground {
    pub(in crate::game_server::bots) fn for_area(id: &str, low: i32, high: i32) -> Self {
        let gate = match id {
            "cruma_tower" => Gate::Grade(2),
            "tower_of_insolence" => Gate::Grade(3),
            "antharas_lair" => Gate::Grade(4),
            "elven_ruins" => Gate::Island,
            "mithril_mines" => Gate::Mines,
            _ if id.starts_with("catacomb_") || id.starts_with("necropolis_") => Gate::Deep,
            _ => Gate::Free,
        };
        Self {
            gate,
            low: low.clamp(1, 255) as u8,
            high: high.clamp(1, 255) as u8,
        }
    }
    pub(super) fn from_tags(name: &str, low: i32, high: i32, tags: &[String]) -> Self {
        let facts = rule::ground_name_facts(name);
        if !facts.dangerous && !tags.iter().any(|t| t == "catacomb" || t == "party_required") {
            return Self::default();
        }
        let grade = facts.configured_grade;
        let deep = facts.deep_party || tags.iter().any(|t| t == "catacomb" || t == "deep_party");
        let gate = if let Some(rank) = grade {
            Gate::Grade(rank as u8)
        } else if deep {
            Gate::Deep
        } else {
            Gate::Party
        };
        Self {
            gate,
            low: low.clamp(1, 255) as u8,
            high: high.clamp(1, 255) as u8,
        }
    }
    pub(super) fn ready(&self, level: i32, party: bool, region: &str, grade: u8) -> bool {
        let configured = match self.gate {
            Gate::Free => return true,
            Gate::Mines => return level > 20 || region.is_empty() || region == "dwarf",
            Gate::Island => return level > 20 || region.is_empty() || region == "human",
            _ if party => return true,
            Gate::Grade(g) => Some(g as u32),
            _ => None,
        };
        rule::exceptional_solo_grade(
            Some(self.low.into()),
            None,
            Some(self.high.into()),
            Some(level.into()),
            self.gate == Gate::Deep,
            configured,
        )
        .is_some_and(|rank| u32::from(grade) >= rank)
    }
    pub(in crate::game_server::bots) fn allows(&self, b: &BotState) -> bool {
        self.allows_roster(b, b.party_id.is_some())
    }

    /// Before formation the hunters still have their old party ids.
    pub(in crate::game_server::bots) fn allows_roster(&self, b: &BotState, grouped: bool) -> bool {
        self.ready(
            b.level,
            grouped,
            &b.home_region,
            b.profile.as_ref().map_or(0, |p| p.ground_grade),
        )
    }
}

// A full-body item counts once. Jewellery and unequipped reserves do not
// count. The first worn weapon and the fourth-best armour piece are decisive.
pub(in crate::game_server::bots) fn ground_grade(world: &LoadedWorldData, kit: &Kit) -> u8 {
    qualifying_grade(kit.items.iter().filter(|r| r.equipped).filter_map(|it| {
        let meta = world.static_world.get_item_meta(it.self_id)?;
        Some((
            meta.kind.starts_with("Weapon."),
            it.slot as i32,
            rule::grade_rank(Some(&meta.rank)).min(5) as u8,
        ))
    }))
}
pub(super) fn qualifying_grade(worn: impl IntoIterator<Item = (bool, i32, u8)>) -> u8 {
    let mut weapon = None;
    let mut piece = [0u8; 6];
    for (is_weapon, slot, grade) in worn {
        if is_weapon || matches!(slot, 7 | 14) {
            weapon.get_or_insert(grade);
        }
        if matches!(slot, 6 | 8 | 9 | 10 | 11 | 12 | 15) {
            let count = &mut piece[grade.min(5) as usize];
            *count = count.saturating_add(1);
        }
    }
    let mut n = 0u8;
    for (i, k) in piece.into_iter().enumerate().rev() {
        n = n.saturating_add(k);
        if n >= 4 {
            return weapon.unwrap_or(0).min(i as u8);
        }
    }
    0
}
