//! Translate the expected C4 fight into the same hourly columns as
//! SpotValueTable.value. Use the exact NPC reward mapping of the kill.
use super::*;
use l2_cold_world_core::rewards::{
    expected_npc_reward, mob_experience_rewards, spoil_success_chance,
};
use l2_spot_eval_core::simulate_expected_fight;

#[derive(Clone, Copy)]
pub(super) struct Forecast {
    pub row: Hour,
    pub drinks: bool,
    pub load: f64,
    pub cycle: l2_spot_eval_core::FightEvalResult,
}

pub(super) struct Search<'a> {
    pub w: &'a LoadedWorldData,
    pub b: &'a BotState,
    pub kit: &'a combat::Kit,
    pub table: &'a Index,
    pub spoil: Option<f64>,
}

impl Search<'_> {
    pub(super) fn forecast(&self, spot: &BotSpot, charged: bool) -> Option<Forecast> {
        self.portion(spot, charged, 1.)
    }

    // The party estimator assigns damage, not rewards, in proportion
    // to sustained DPS. Keep spell costs, pack pressure and overkill.
    pub(super) fn portion(&self, spot: &BotSpot, charged: bool, damage_share: f64) -> Option<Forecast> {
        let target = self.table.mobs.get(&spot.npc_id)?;
        let actor = if charged {
            self.kit.charged.as_ref()?
        } else {
            &self.kit.bare
        };
        let unit = l2_spot_eval_core::MobSpec {
            max_hp: target.mob.max_hp * damage_share,
            ..target.mob
        };
        let (outcome, per_trip) = cycle(spot, actor, &unit)?;
        let walk = ((spot.spacing - actor.reach).max(0.) / self.kit.speed).max(0.45) / per_trip;
        let kph = 3600. / (outcome.fight_s + outcome.rest_s + walk);
        let level = self.b.level as f64;
        let rates = &self.table.rates;
        let (exp, _) = mob_experience_rewards(spot.npc_exp, spot.npc_sp, level, spot.npc_level);
        let r = target
            .rewards
            .map(|id| expected_npc_reward(&self.w.static_world, id, spot.npc_level, level, rates))
            .unwrap_or_default();
        let chance = self.spoil.map_or(0., |magic| {
            spoil_success_chance(level, spot.npc_level, magic)
        });
        let spoil = r.spoil * chance;
        let load = (r.load + r.spoil_load * chance) * kph;
        let margin = self.b.max_hp
            * (1.
                - l2_bot_party_core::gear_potions::use_threshold(
                    &self.b.role,
                    actor.sits_for_mana,
                ));
        let drinks = outcome.potions_per_kill > 0. && outcome.taken_per_kill * 1.5 >= margin;
        let row = Hour {
            kills: kph,
            exp: exp * rates.exp * kph,
            adena: r.adena * kph,
            loot: (r.drop + spoil) * kph,
            shots: outcome.shots_per_kill * kph,
            potions: outcome.potions_per_kill * kph,
            deaths: outcome.deaths_per_hour * kph / outcome.kph,
            production: spot.habitat.production,
        };
        (row.kills.is_finite() && row.kills > 0. && row.exp > 0.).then_some(Forecast {
            row,
            drinks,
            load,
            cycle: outcome,
        })
    }
}

/// Each row is a share of encounters, not a share of kills. Weight the
/// per-kill columns by kills and pay the walk only once per encounter.
/// A species may have different neighbours in two cells of the same map.
fn cycle(
    spot: &BotSpot,
    actor: &l2_spot_eval_core::BotCombatSpec,
    unit: &l2_spot_eval_core::MobSpec,
) -> Option<(l2_spot_eval_core::FightEvalResult, f64)> {
    let Some(table) = &spot.habitat.pulls else {
        let f = simulate_expected_fight(actor, unit);
        return (f.survived && f.kph > 0.).then_some((f, 1.));
    };
    let mut total = l2_spot_eval_core::FightEvalResult::default();
    let mut encounters = 0.;
    let mut kills = 0.;
    for &(n, weight) in &table.weights {
        let size = n.round().max(1.);
        if size > l2_spot_eval_core::MAX_PULL_SIZE as f64 || weight <= 0. {
            continue;
        }
        let mob = l2_spot_eval_core::MobSpec {
            pull_size: size as u16,
            ..*unit
        };
        let f = simulate_expected_fight(actor, &mob);
        if !f.survived || f.kph <= 0. {
            continue;
        }
        let k = weight * size;
        encounters += weight;
        kills += k;
        total.fight_s += k * f.fight_s;
        total.rest_s += k * f.rest_s;
        total.taken_per_kill += k * f.taken_per_kill;
        total.hp_lost_per_kill += k * f.hp_lost_per_kill;
        total.mp_lost_per_kill += k * f.mp_lost_per_kill;
        total.shots_per_kill += k * f.shots_per_kill;
        total.potions_per_kill += k * f.potions_per_kill;
        total.deaths_per_hour += k * f.deaths_per_hour / f.kph;
    }
    if kills <= 0. {
        return None;
    }
    total.survived = true;
    total.fight_s /= kills;
    total.rest_s /= kills;
    total.taken_per_kill /= kills;
    total.hp_lost_per_kill /= kills;
    total.mp_lost_per_kill /= kills;
    total.shots_per_kill /= kills;
    total.potions_per_kill /= kills;
    total.kph = 3600. / (total.fight_s + total.rest_s).max(0.1);
    total.deaths_per_hour *= total.kph / kills;
    Some((total, kills / encounters))
}
