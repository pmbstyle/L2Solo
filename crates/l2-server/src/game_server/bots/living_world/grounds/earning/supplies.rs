//! Cache the result of a fight and its drop distribution, never a
//! purchase. Re-evaluate the personal earning override, cost of rest,
//! current prices, remaining space and money at every supply review.
use super::*;
use l2_bot_ai_core::combat_policy::rest_potion_stock_use;
use l2_bot_economy_core::kit_rule::{Usage, round_rate};
use l2_cold_world_core::{
    rates::deep_blue_rule,
    rewards::{expected_npc_reward, spoil_success_chance},
};
use l2_spot_eval_core::expected_spot_stacks_per_hour_from_world;

#[derive(Debug, Default, Clone, Copy)]
pub(in crate::game_server::bots::living_world) struct Consumption {
    pub use_rate: Usage,
    pub stacks: f64,
    pub load: f64,
    pub deaths: f64,
    pub rest_use: f64,
    pub rest_saved: f64,
}

#[derive(Debug, Default, Clone, Copy)]
pub(in crate::game_server::bots::living_world) struct Encounter {
    // Spacing can vary between two packs of the same species.
    spacing: f64,
    field: usize,
    base: Consumption,
    kph: f64,
    rest_s: f64,
    lost_hp: f64,
    lost_mp: f64,
    heal: f64,
}

impl Encounter {
    pub fn read(self, b: &BotState, charge: bool, hour: f64, potion_price: f64) -> Consumption {
        let mut ret = self.base;
        if b.party_id.is_none() {
            if self.rest_s > 0.
                && let Some(p) = b.profile.as_ref()
            {
                let tick = l2_stat_core::REGEN_TICK_SECONDS;
                let seated = l2_stat_core::regen_state_multiplier(true, false) * tick;
                (ret.rest_use, ret.rest_saved) = rest_potion_stock_use(
                    self.rest_s,
                    self.kph,
                    self.lost_hp,
                    self.lost_mp,
                    self.heal,
                    potion_price,
                    hour,
                    b.max_hp,
                    p.hp_regen * seated,
                    p.mp_regen * seated,
                    tick * 1000.,
                    p.tactics.sits_for_mana(false),
                    l2_bot_party_core::gear_potions::HOT_MS,
                );
            }
            if let Some(p) = b.extra_stats.get("earning")
                && (b.spot_id.is_empty() || p["spotId"].as_str() == Some(b.spot_id.as_str()))
                && let (Some(sh), Some(po)) =
                    (p["shotsPerHour"].as_f64(), p["potionsPerHour"].as_f64())
            {
                ret.use_rate = Usage {
                    shots: sh,
                    potions: po,
                };
            }
        }
        ret.use_rate.shots = if charge {
            round_rate(ret.use_rate.shots)
        } else {
            0.
        };
        ret.use_rate.potions = round_rate(ret.use_rate.potions);
        ret
    }
}

pub(in crate::game_server::bots::living_world) fn encounter(
    l: &LivingWorld,
    w: &LoadedWorldData,
    b: &BotState,
    now: i64,
    charge: bool,
    fallback: [f64; 4],
    previous: Option<Encounter>,
) -> Option<(Encounter, bool)> {
    let s = l.hunt_index.saved(&l.spots, &b.spot_id)?;
    if s.npc_id != b.mob_id {
        return None;
    }
    if let Some(sample) = previous
        && sample.spacing == s.spacing
        && sample.field == s.habitat.field
    {
        return Some((sample, true));
    }
    let table = &l.earning_index;
    let target = table.mobs.get(&s.npc_id)?;
    let kit = combat::Kit::new(w, b, now)?;
    let spoil = b.spoiler(w).map(|sk| sk.magic_level);
    let search = income::Search {
        w,
        b,
        kit: &kit,
        table,
        spoil,
    };
    let raw = search.forecast(s, charge);
    let mut sample = Encounter {
        field: s.habitat.field,
        spacing: s.spacing,
        kph: fallback[2],
        ..Default::default()
    };
    let ret = &mut sample.base;
    if let Some(f) = raw {
        sample.kph = f.row.kills;
        ret.use_rate = Usage {
            shots: f.row.shots,
            potions: f.row.potions,
        };
        ret.deaths = f.row.deaths;
        ret.load = f.load;
        sample.rest_s = f.cycle.rest_s;
        sample.lost_hp = f.cycle.hp_lost_per_kill;
        sample.lost_mp = f.cycle.mp_lost_per_kill;
        sample.heal = kit.bare.potion_heal;
    } else {
        ret.use_rate = Usage {
            shots: fallback[0],
            potions: fallback[1],
        };
    }
    if let Some(id) = target.rewards {
        let level = f64::from(b.level);
        let rates = &table.rates;
        let chance = spoil.map_or(0., |magic| spoil_success_chance(level, s.npc_level, magic));
        if raw.is_none() {
            // Party prey may be too dangerous in the solo simulator.
            let reward = expected_npc_reward(&w.static_world, id, s.npc_level, level, rates);
            ret.load = sample.kph * (reward.load + reward.spoil_load * chance);
        }
        ret.stacks = expected_spot_stacks_per_hour_from_world(
            &w.static_world,
            sample.kph,
            &[s.npc_id.into(), 1.],
            rates.drop,
            rates.spoil * chance,
            deep_blue_rule(s.npc_level, level).chance_multiplier,
            1.,
        );
    }
    Some((sample, false))
}
