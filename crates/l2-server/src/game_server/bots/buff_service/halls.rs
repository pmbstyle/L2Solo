//! Free support depends on current ownership, a live manager and paid
//! functions. Project the same residence data as players, once per world
//! step. Neither a hunter nor an in-flight order needs a store lock.
use super::{BotState, Buff, Recipient, is_seated_bot};
use crate::data_loader::LoadedWorldData;
use crate::game_server::{
    WorldState, clan_hall, simulation::ClanHallRegenZone,
    skill_requirements::GearRequirementContext,
};
use l2_skills_core::skill_rules::resolve_rule;
use std::collections::HashMap;

type Point = (i32, i32, i32);

#[derive(Clone, Copy)]
pub(in crate::game_server::bots) struct Hall {
    pub zone: ClanHallRegenZone,
    pub manager: Option<(u32, Point)>,
}

impl Hall {
    pub fn open(&self, now: i64) -> bool {
        self.manager.is_some()
            && clan_hall::service_is_active(self.zone.service_due_at, now.div_euclid(1000))
    }
    pub fn recovery(&self, b: &BotState, now: i64) -> (f64, f64) {
        let (hp, mp) = clan_hall::regen_pcts_for_zone(
            &self.zone,
            b.loc_x,
            b.loc_y,
            b.loc_z,
            now.div_euclid(1000),
        );
        use l2_hot_combat_core::effects::residence_regen_rate;
        (residence_regen_rate(1., hp, 0.), residence_regen_rate(1., mp, 0.))
    }
}

#[derive(Default)]
pub(in crate::game_server::bots) struct Halls {
    pub owners: HashMap<i64, Hall>,
    tiers: HashMap<i64, Vec<Buff>>,
}

pub(in crate::game_server) fn refresh(world: &LoadedWorldData, state: &mut WorldState) {
    let sim = &mut state.sim;
    let halls = &mut sim.living.services.halls;
    halls.owners.clear();
    if sim.clan_hall_regen_zones.is_empty() {
        return;
    }
    halls.compile(world);
    for (&owner, &zone) in &sim.clan_hall_regen_zones {
        let Some(def) = world.clan_halls.iter().find(|h| h.id == zone.hall_id) else {
            continue;
        };
        // AOI contains the spawned object, including manager replacement
        // after a reload. Do not trust just a template or an old object ID.
        let p = zone.spawn;
        state.aoi_scratch_ids.clear();
        state
            .aoi_grid
            .query_radius_into(p.0.into(), p.1.into(), 1800., &mut state.aoi_scratch_ids);
        let manager = state
            .aoi_scratch_ids
            .iter()
            .filter_map(|id| {
                let n = state.npc_world.npcs.get(id)?;
                if n.dead || !def.manager_ids.contains(&n.template.self_id) {
                    return None;
                }
                let body = state.hot_world.get_entity(*id)?;
                Some((
                    n.template.self_id,
                    (
                        body.x.round() as i32,
                        body.y.round() as i32,
                        body.z.round() as i32,
                    ),
                ))
            })
            .min();
        halls.owners.insert(owner, Hall { zone, manager });
    }
}

pub(in crate::game_server::bots) fn eligible(b: &BotState) -> bool {
    b.clan_id > 0
        && b.karma == 0
        && b.party_id.is_none()
        && !is_seated_bot(b)
        && b.observing_raid.is_none()
        && !b.account.starts_with("bot_craft_")
        && !matches!(
            b.activity.as_str(),
            "party_companion" | "pvp" | "raid" | "siege" | "pk_hunting" | "crafting"
        )
        && ![
            "clanPartyObjective",
            "clanGoal",
            "supplyErrand",
            "marketReturn",
            "craftReturn",
            "warehouseWorkflow",
            "mammonReturn",
            "partyMarketReturn",
            "clanAllianceQuest",
            "pvpEncounter",
        ]
        .iter()
        .any(|k| {
            b.extra_stats
                .get(*k)
                .is_some_and(|v| !v.is_null() && v.as_bool() != Some(false))
        })
}

fn needs(b: &BotState, spell: &Buff, clock: u64) -> bool {
    let shield = b
        .profile
        .as_ref()
        .is_some_and(|p| p.stats.shield_p_def > 0.);
    if spell.template.key == "bless_shield" && !shield {
        return false;
    }
    Recipient {
        role: &b.role,
        shield,
        effects: &b.buffs.active,
        clock,
    }
    .missing(spell)
}

impl Halls {
    pub fn compile(&mut self, world: &LoadedWorldData) {
        if !self.tiers.is_empty() {
            return;
        }
        let gear = GearRequirementContext {
            weapon_mask: 0,
            weapon_kind: String::new(),
            has_shield: false,
        };
        for (&tier, list) in &world.clan_hall_support {
            let buffs = list
                .iter()
                .filter_map(|entry| {
                    let def = world.skill_def(entry.id)?;
                    let lv = def.level_defs.iter().find(|lv| lv.level == entry.level)?;
                    let rule = resolve_rule(
                        entry.id as i32,
                        lv.level,
                        &def.name,
                        lv.power,
                        def.buff.into(),
                        def.spell,
                        def.distance.into(),
                    );
                    Buff::compile(entry.id, def, lv, &rule, &gear, 0, 0, 0.)
                })
                .collect();
            self.tiers.insert(tier, buffs);
        }
    }
    pub fn destination(&self, b: &BotState, at: i64) -> Option<Hall> {
        if self.owners.is_empty() || b.clan_id <= 0 {
            return None;
        }
        let hall = *self.owners.get(&b.clan_id)?;
        let now = at.max(0) as u64;
        if !hall.open(at)
            || !b.can_renew(now)
            || b.dead
            || b.hp <= 0.
            || b.errand.is_some()
            || !matches!(b.activity.as_str(), "hunting" | "resting" | "idle")
            || b.hunt.as_ref().is_some_and(|h| h.engaged())
            || !eligible(b)
            || b.guide_available(at)
        {
            return None;
        }
        self.tiers
            .get(&hall.zone.support_level)?
            .iter()
            .any(|skill| needs(b, skill, now))
            .then_some(hall)
    }
    pub fn grant(&self, b: &mut BotState, hall: Hall, at: i64) -> (u64, Option<(u32, i32)>) {
        let mut total = 0;
        let mut first = None;
        let now = at.max(0) as u64;
        if let Some((npc, _)) = hall.manager
            && let Some(list) = self.tiers.get(&hall.zone.support_level)
        {
            b.buffs.expire(now);
            for skill in list {
                if needs(b, skill, now) && b.buffs.land(skill, npc.into(), now) {
                    total += 1;
                    first.get_or_insert((skill.template.id, skill.template.level));
                }
            }
        }
        (total, first)
    }
}
