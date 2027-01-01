//! ShotStock.decidedKind / usePolicy. The reference spot table is a build
//! input, never loaded by the game. Only its break-even prices are kept.
//! Reviews price one grade against the current market. Attacks and purchase
//! checks compare integers without reading the board or deserializing stats.
use super::*;
use l2_bot_ops_core::bot_roles::{ActorRoleInput, infer_role, kit_class_id, role_class_id};
use serde::Deserialize;
use std::sync::LazyLock;

#[derive(Deserialize)]
struct Table {
    lines: HashMap<i64, u32>,
    profiles: Vec<Profile>,
    #[cfg(test)]
    casters: Vec<u32>,
}
#[derive(Deserialize)]
struct Profile {
    scale: f64,
    rows: HashMap<u32, Vec<Ceilings>>,
    #[cfg(test)]
    examples: Vec<Example>,
}

// Ordinary vs bare, blessed vs bare, blessed faster than ordinary.
// -1 denotes no XP gain. A zero limit still permits a free beginner charge.
#[derive(Deserialize, Clone, Copy)]
struct Ceilings(i32, i32, u8);
static TABLE: LazyLock<Table> = LazyLock::new(|| {
    serde_json::from_str(include_str!("yield.json")).expect("compiled shot yield table")
});

#[derive(Clone, Copy)]
pub(in super::super) struct Forecast {
    profile: &'static Profile,
    factor: f64,
}
impl Default for Forecast {
    fn default() -> Self {
        Self::new(1.)
    }
}
impl Forecast {
    pub(in super::super) fn new(adena: f64) -> Self {
        let scale = adena.max(0.);
        let profile = TABLE
            .profiles
            .iter()
            .min_by(|a, b| (a.scale - scale).abs().total_cmp(&(b.scale - scale).abs()))
            .expect("shot yield rate");
        Self {
            profile,
            factor: scale / profile.scale,
        }
    }
    fn line(class: u32, id: i64, level: i32) -> Option<u32> {
        let class = role_class_id(Some(class.into()))?;
        let kit = kit_class_id(&ActorRoleInput {
            class_id: Some(class),
            level: Some(f64::from(level)),
            bot_character_id: Some(id),
        });
        TABLE
            .lines
            .get(&(class * 100 + kit.unwrap_or_default()))
            .copied()
    }
    pub(in super::super) fn hourly(
        class: u32,
        id: i64,
        level: i32,
        charged: bool,
        blessed: bool,
    ) -> [f64; 4] {
        type Rows = HashMap<u32, Vec<[[f64; 4]; 3]>>;
        static USAGE: LazyLock<Rows> = LazyLock::new(|| {
            serde_json::from_str(include_str!("consumption.json"))
                .expect("compiled kit consumption")
        });
        let index = if !charged {
            0
        } else if blessed {
            2
        } else {
            1
        };
        Self::line(class, id, level)
            .and_then(|line| USAGE.get(&line)?.get(level.clamp(1, 78) as usize - 1))
            .map_or([0.; 4], |r| r[index])
    }
    fn ceilings(self, class: u32, id: i64, level: i32) -> Option<Ceilings> {
        let line = &Self::line(class, id, level)?;
        let &Ceilings(plain, blessed, faster) = self
            .profile
            .rows
            .get(line)?
            .get(level.clamp(1, 78) as usize - 1)?;
        let scale = |v| {
            if v < 0 {
                -1
            } else {
                (f64::from(v) * self.factor).floor() as i32
            }
        };
        Some(Ceilings(scale(plain), scale(blessed), faster))
    }
}

pub(super) fn spirit(class: u32) -> bool {
    let actor = ActorRoleInput {
        class_id: Some(class.into()),
        level: None,
        bot_character_id: None,
    };
    is_caster_role(infer_role(&actor), actor.class_id)
}

impl Ceilings {
    fn blessed(self, price: f64) -> bool {
        self.2 != 0 && price.is_finite() && price > 0. && price <= f64::from(self.1)
    }
}

/// The item ID binds this answer to both weapon grade and shot family.
/// Explicit raid supplies and clan requisitions have separate budgets.
#[derive(Clone, Copy, Debug, Default)]
pub(in crate::game_server::bots) struct Budget {
    class: u32,
    level: i32,
    grade: u8,
    ordinary: u32,
    blessed: u32,
    buy: [i32; 2],
    load: [bool; 2],
    prefer_blessed: bool,
    // Cached held answer for the current solo field. Never parse stats in
    // the attack loop. A group, clan or raid follows its own supply rules.
    bare: bool,
}
impl Budget {
    fn bare_field(b: &BotState) -> bool {
        b.extra_stats.get("earning").is_some_and(|held| {
            held["command"] != true
                && held["shots"] == false
                && !b.spot_id.is_empty()
                && held["spotId"].as_str() == Some(b.spot_id.as_str())
        })
    }

    pub(in crate::game_server::bots) fn skips_charges(self, b: &BotState) -> bool {
        self.bare
            && b.party_id.is_none()
            && b.observing_raid.is_none()
            && !b.clan_duty()
            && b.activity == "hunting"
    }

    pub(in crate::game_server::bots::living_world) fn sync_field(b: &mut BotState) {
        b.shot_budget.bare = Self::bare_field(b);
    }

    fn stamp(b: &BotState) -> Self {
        Self {
            class: b.class_id,
            bare: Self::bare_field(b),
            level: b.level,
            grade: b
                .profile
                .as_ref()
                .map_or(255, |p| shots::shot_grade_flag(p.ammo.rank)),
            ..Self::default()
        }
    }
    pub(in crate::game_server::bots::living_world) fn current(self, b: &BotState) -> bool {
        self.class == b.class_id
            && self.level == b.level
            && self.grade
                == b.profile
                    .as_ref()
                    .map_or(255, |p| shots::shot_grade_flag(p.ammo.rank))
    }
    pub(super) fn choice(self, ordinary: u32) -> Option<bool> {
        (ordinary == self.ordinary && ordinary != 0).then_some(self.prefer_blessed)
    }
    pub(in crate::game_server::bots::living_world) fn funds(self, item: u32, price: i64) -> bool {
        if item == 0 || self.ordinary == 0 {
            return true;
        }
        let slot = if item == self.ordinary {
            0
        } else if item == self.blessed {
            1
        } else {
            return true;
        };
        price > 0 && price <= i64::from(self.buy[slot]) && self.load[slot]
    }
    pub(in crate::game_server::bots) fn loads(self, item: u32, beginner: bool) -> bool {
        if self.ordinary == 0 {
            return true;
        }
        let slot = if item == self.ordinary {
            0
        } else if item == self.blessed {
            1
        } else {
            return true;
        };
        if beginner {
            self.buy[slot] >= 0
        } else {
            self.load[slot]
        }
    }
}

impl Suppliers {
    pub(in crate::game_server::bots::living_world) fn review_shots(
        &self,
        w: &LoadedWorldData,
        b: &mut BotState,
        market: &MarketCountersEngine,
    ) {
        b.shot_budget = Budget::stamp(b);
        let Some(p) = &b.profile else { return };
        let is_magic = spirit(b.class_id);
        let kind = if is_magic {
            ShotKind::Spiritshot
        } else {
            ShotKind::Soulshot
        };
        let ammo = p.ammo;
        if shots::weapon_shot_cost(kind, ammo.soul, ammo.spirit) == 0 {
            return;
        }
        let Some(caps) = self.shot_forecast.ceilings(b.class_id, b.id, b.level) else {
            return;
        };
        let ordinary = shots::shot_id_for(kind, ammo.rank) as u32;
        let blessed = if is_magic {
            shots::shot_id_for(ShotKind::BlessedSpiritshot, ammo.rank) as u32
        } else {
            0
        };
        let usable = |id, limit: i32| {
            w.item_wire
                .get(&id)
                .is_some_and(|m| (m.price * 0.5).floor().max(1.) <= f64::from(limit))
        };
        let prefer_blessed =
            is_magic && caps.2 != 0 && { caps.blessed(self.replacement(blessed, market)) };
        b.shot_budget = Budget {
            ordinary,
            blessed,
            buy: [caps.0, caps.1],
            load: [usable(ordinary, caps.0), usable(blessed, caps.1)],
            prefer_blessed,
            ..b.shot_budget
        };
    }
}

#[cfg(test)]
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Example {
    class_id: u32,
    character_id: i64,
    level: i32,
    quote: f64,
    blessed: bool,
}

#[test]
fn class_and_kit_branch_match_js_on_both_sides_of_the_blessed_price_limit() {
    for class in 0..=57 {
        assert_eq!(
            spirit(class),
            TABLE.casters.contains(&class),
            "class {class}"
        );
    }
    for p in &TABLE.profiles {
        let f = Forecast::new(p.scale);
        for ex in &p.examples {
            let c = f.ceilings(ex.class_id, ex.character_id, ex.level).unwrap();
            assert_eq!(
                spirit(ex.class_id) && c.blessed(ex.quote),
                ex.blessed,
                "x{} class {} id {} lvl {} quote {}",
                p.scale,
                ex.class_id,
                ex.character_id,
                ex.level,
                ex.quote
            );
        }
    }
}

#[test]
fn free_beginner_held_and_purchased_stacks_have_distinct_costs() {
    let limit = Budget {
        ordinary: 2509,
        blessed: 3947,
        buy: [0, 23],
        load: [false, true],
        prefer_blessed: true,
        ..Budget::default()
    };
    assert!(limit.loads(2509, true));
    assert!(!limit.loads(2509, false));
    assert!(!limit.funds(2509, 1));
    assert!(limit.funds(3947, 23));
    assert!(!limit.funds(3947, 24));
    assert!(limit.funds(736, 5000));
    assert_eq!(limit.choice(2510), None);
    let none = Budget {
        buy: [-1, -1],
        load: [false, false],
        ..limit
    };
    assert!(!none.loads(2509, true));
}
