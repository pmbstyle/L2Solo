//! Index live non-raid NPCs once. A species' repeated spawns do not
//! multiply its yield. Draw on the same C4 rate tables as the JS planner.
use super::*;
use l2_cold_world_core::rewards::spoil_success_chance;
use l2_planner_core::{KIND_SPOIL, RatesConfig, eval_drop_yield_world};

pub(super) struct Target<'a> {
    spot: &'a BotSpot,
    specialist: Option<i64>,
}

impl LivingWorld {
    pub(super) fn source_for_order(
        &self,
        w: &LoadedWorldData,
        id: u32,
        members: &[i64],
        allow_harder: bool,
    ) -> Option<Target<'_>> {
        let sites = &self.sources;
        let mut highest = 1;
        let mut count = 0;
        let mut sum = 0;
        let mut specialist = None;
        for &member in members {
            let Some(&i) = self.by_id.get(&member) else {
                continue;
            };
            let b = &self.bots[i];
            highest = highest.max(b.level);
            sum += b.level;
            count += 1;
            if b.phase == "cold"
                && !b.dead
                && adventurer(b)
                && b.activity != "crafting"
                && let Some(skill) = b.spoiler(w)
                && specialist
                    .as_ref()
                    .is_none_or(|&(_, rank, _)| skill.magic_level > rank)
            {
                specialist = Some((member, skill.magic_level, skill.attacker_level));
            }
        }
        if count == 0 {
            return None;
        }
        let average = (f64::from(sum) / f64::from(count)).round();
        let cap = f64::from(highest.saturating_add(self.field_level_gap()));
        let r = sites.rates;
        let rates = RatesConfig {
            drop: r.drop,
            spoil: r.spoil,
            epic_drop: r.epic_drop,
            adena: r.adena,
        };
        sites
            .species(id)
            .filter_map(|s| {
                let spot = self.spots.get(s.spot)?;
                let level = spot.npc_level;
                let possible = level <= cap;
                if !possible && !allow_harder {
                    return None;
                }
                let (member, chance) = if s.kind == KIND_SPOIL {
                    let (member, magic, attacker) = specialist?;
                    (Some(member), spoil_success_chance(attacker, level, magic))
                } else {
                    (None, 1.)
                };
                let rows = w.static_world.get_reward(spot.npc_id)?;
                let amount =
                    eval_drop_yield_world(rows, id, s.kind, level, average, rates).expected_yield;
                let value = amount * chance / spot.npc_max_hp.max(1.);
                (value.is_finite() && value > 0.).then_some((
                    possible,
                    value,
                    Target {
                        spot,
                        specialist: member,
                    },
                ))
            })
            .max_by(|a, b| {
                a.0.cmp(&b.0)
                    .then_with(|| a.1.total_cmp(&b.1))
                    .then_with(|| b.2.specialist.is_some().cmp(&a.2.specialist.is_some()))
                    .then_with(|| b.2.spot.npc_id.cmp(&a.2.spot.npc_id))
            })
            .map(|(_, _, spot)| spot)
    }
}
pub(super) fn target(plan: &mut Value, target: Target<'_>) {
    let spot = target.spot;
    plan["sourceId"] = spot.npc_id.into();
    plan["sourceName"] = spot.npc_name.clone().into();
    plan["sourceSpotId"] = spot.key.clone().into();
    plan["sourceLevel"] = spot.npc_level.into();
    if let Some(id) = target.specialist {
        plan["spoilMemberId"] = id.into();
    }
}
