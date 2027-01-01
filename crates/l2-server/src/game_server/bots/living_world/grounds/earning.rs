//! EquipmentIncomeRoute for a solo, unobserved adventurer. Run after
//! urgent errands and between fights. Keep a player's command authoritative.
//! A verdict is a travel order and a forecast, never a simulated reward.
use super::*;
use crate::game_server::perf::elapsed_us;
use l2_bot_economy_core::{
    decision_sections::{drinks_at, income_error},
    spot_economics::{Evaluation, Hour, Reader},
};
use l2_bot_travel_core::persona_pk::understanding;
use l2_cold_world_core::rates::RateProfile;
use l2_hot_combat_core::shots;
use std::collections::{HashMap, HashSet};
use std::time::Instant;

mod combat;
mod income;
pub(in crate::game_server::bots::living_world) mod party;
pub(in crate::game_server::bots::living_world) mod supplies;
mod index;
pub(in crate::game_server::bots::living_world) use index::Index;

const RECHECK: i64 = 12 * 60_000;
const LIMIT: usize = 32;

#[derive(Clone, Copy)]
struct Choice<'a> {
    spot: &'a BotSpot,
    charged: bool,
    estimate: income::Forecast,
    value: Evaluation,
    score: f64,
}

struct Answer<'a> {
    choice: Option<Choice<'a>>,
    best_income: f64,
    error: f64,
    shot: shots::ShotKind,
    checked: u64,
    repelled: u64,
}

use l2_bot_economy_core::kit_rule::round_rate;

impl Answer<'_> {
    fn packet(&self, now: i64) -> Value {
        if let Some(c) = self.choice {
            json!({"spotId":c.spot.key,"shots":c.charged,
                "income":c.value.income,"expected":c.value.expected,"earning":self.best_income,
                "error":self.error,"at":now,"drinks":c.estimate.drinks,
                "shotKind":self.shot.as_str(),"shotsPerHour":round_rate(c.estimate.row.shots),
                "potionsPerHour":round_rate(c.estimate.row.potions)})
        } else {
            json!({"spotId":null,"shots":true,"income":0,"expected":0,"earning":0,"error":0,"at":now,"drinks":false})
        }
    }
}

impl<'a> Answer<'a> {
    fn take(&mut self, c: Choice<'a>) {
        self.best_income = self.best_income.max(c.value.income);
        let replace = self.choice.is_none_or(|prior| {
            c.score > prior.score
                || c.score == prior.score
                    && (c.spot.npc_level, &c.spot.key) < (prior.spot.npc_level, &prior.spot.key)
        });
        if replace {
            self.choice = Some(c);
        }
    }
}

pub(in crate::game_server::bots::living_world) fn local(b: &BotState, s: &BotSpot) -> bool {
    if b.level > 20 {
        return is_mainland_spot(s);
    }
    if s.npc_level > 20. || b.home_region.is_empty() {
        return true;
    }
    let places = l2_bot_ops_core::leveling_routes::derive_starter_regions(s.x.into(), s.y.into());
    places.is_empty() || places.contains(&b.home_region.as_str())
}

pub(in crate::game_server::bots::living_world) fn commanded(b: &BotState) -> bool {
    b.extra_stats
        .get("earning")
        .is_some_and(|e| e["command"] == true)
}

fn eligible(b: &BotState, now: i64) -> bool {
    if !movable(b)
        || b.party_id.is_some()
        || b.level < 2
        || b.kills == 0
        || b.on_ambition()
        || b.order_wait_until_ms > now
        || commanded(b)
    {
        return false;
    }
    if b.reconsider_earning() || b.extra_stats.contains_key("nativeReconsider") {
        return true;
    }
    // EconomyContext.incomeRouteFor opens the search for every solo
    // decision. A funding gap determines how the bot prices its hour,
    // not whether it may reconsider its hunting ground.
    b.extra_stats
        .get("earning")
        .and_then(|v| v.get("at")?.as_i64())
        .is_none_or(|at| now.saturating_sub(at) >= RECHECK)
}

fn choose<'a>(
    l: &'a LivingWorld,
    w: &LoadedWorldData,
    b: &BotState,
    now: i64,
) -> Option<Answer<'a>> {
    let table = &l.earning_index;
    let kit = combat::Kit::new(w, b, now)?;
    let skill = b.spoiler(w).map(|s| s.magic_level);
    let search = income::Search {
        w,
        b,
        kit: &kit,
        table,
        spoil: skill,
    };
    let owner = b.id.to_string();
    let known = b.persona.map(|p| {
        understanding(
            p.drive,
            p.traits.caution,
            p.inclinations.speculation,
            b.id as f64,
        )
    });
    let progress = b.decisions.progress;
    let lifelong = (progress.clock != 0 || progress.lifelong_kills != 0)
        .then_some(progress.lifelong_kills as f64);
    let error = table
        .half_life(b.level)
        .and_then(|life| {
            income_error(
                !l.knowledge_disabled,
                known,
                lifelong,
                Some(b.kills as f64),
                life,
            )
            .ok()
        })
        .unwrap_or(0.);
    let packet = |n: usize| {
        b.extra_stats
            .get("money")
            .and_then(|p| p.get(n)?.as_f64())
            .filter(|n| n.is_finite() && *n > 0.)
    };
    let cost = |id| {
        l.hunt_prices
            .price(id)
            .unwrap_or_else(|| l.suppliers.replacement(id, &l.market_counters))
    };
    let shot_price = cost(kit.shot_id);
    let potion_price = cost(kit.potion_id);
    let owns = b.spare(kit.potion_id).max(0) as f64;
    let own = b.solo_samples(now);
    let find = |key: &str| l.hunt_index.saved(&l.spots, key);
    let mut candidates = Vec::with_capacity(LIMIT);
    let mut ratios = 0.;
    let mut count = 0;
    if let Some(s) = find(&b.spot_id) {
        candidates.push(s);
    }
    for &(key, observed) in &own {
        if let Some(s) = find(key) {
            if let Some(row) = search.forecast(s, kit.charged.is_some())
                && let Some(k) = observed.calibration(row.row.exp)
            {
                ratios += k;
                count += 1;
            }
            if !candidates.iter().any(|h| h.key == key) {
                candidates.push(s);
            }
        }
    }
    let seed = hash64(b.id as u64 ^ ((now / RECHECK) as u64).rotate_left(32));
    let protected = b.level < 5
        && !candidates.is_empty()
        && !b.home_region.is_empty()
        && (b
            .extra_stats
            .get("populationWave")
            .and_then(Value::as_u64)
            .unwrap_or(0)
            > 0);
    if protected {
        candidates.truncate(1);
    } else {
        table.alternatives(b.risk.target(b.level), seed, |i| {
            let s = &l.spots[i];
            if local(b, s)
                && !candidates
                    .iter()
                    .any(|old| old.habitat.field == s.habitat.field && old.npc_id == s.npc_id)
            {
                candidates.push(s);
            }
            candidates.len() < LIMIT
        });
    }
    let mut answer = Answer {
        choice: None,
        best_income: 0.,
        error,
        shot: kit.shot,
        checked: 0,
        repelled: 0,
    };
    let charge = kit.bare.shots_per_hit as i64;
    let free = kit.shot.beginner_id().is_some_and(|id| {
        b.profile
            .as_ref()
            .is_some_and(|p| shots::is_compatible(kit.shot, id, p.ammo.rank))
            && b.spare(id as u32) >= charge
            && b.shot_budget.loads(kit.shot_id, true)
    });
    let can_charge = kit.charged.is_some()
        && (free
            || b.shot_budget.loads(kit.shot_id, false)
                && (b.spare(kit.shot_id) >= charge
                    || (shot_price > 0.
                        && b.adena as f64 >= shot_price * charge as f64
                        && b.shot_budget.funds(kit.shot_id, shot_price.ceil() as i64))));
    let mut estimates = Vec::with_capacity(candidates.len() * 2);
    let (mut xp, mut hour) = (0f64, 0f64);
    let own_field = l.held_from(b);
    for s in candidates {
        if !(-15.0..=8.).contains(&(s.npc_level - f64::from(b.level))) || !local(b, s) {
            continue;
        }
        if !s.habitat.ground.allows(b) || !b.risk.permits(&l.hunt_index,&l.spots,b.level,s) {continue}
        if l.contests.holds.repels(b, s, own_field) {
            answer.repelled += 1;
            continue;
        }
        let danger = b.risk.danger(&s.key);
        let travel = if s.key == b.spot_id {
            0
        } else {
            economy::field_duration(b, s)
        };
        answer.checked += 1;
        let sample = own
            .iter()
            .find(|(id, _)| *id == s.key)
            .map(|(_, sample)| *sample);
        for charged in [true, false] {
            if charged && !can_charge {
                continue;
            }
            let Some(estimate) = search.forecast(s, charged) else {
                continue;
            };
            if estimate.drinks
                && drinks_at(estimate.row.potions.ceil(), owns, potion_price) > b.adena as f64
            {
                continue;
            }
            xp = xp.max(estimate.row.exp);
            hour = hour.max(estimate.row.adena + estimate.row.loot);
            estimates.push((s, charged, estimate, sample, danger, travel));
        }
    }
    // Use one common band for all rows. The place the hunter currently
    // stands must not set the comparison hour. Also works before the first
    // measured hour, and when the previous hour made a loss.
    let terms = economy::earning_terms(w, b, l.suppliers.progression_cap, hour, xp, 0.5);
    let money_price = packet(1).unwrap_or(0.) * packet(0).unwrap_or(hour) / hour.max(1.);
    let reader = Reader {
        owner: &owner,
        terms,
        exp_hour: xp,
        money_price,
        error,
        calibration: if count > 0 { ratios / count as f64 } else { 1. },
        shot_price,
        potion_price,
        hunters: 1,
    };
    for (s, charged, estimate, sample, danger, travel) in estimates {
        let value = reader.value(
            &s.key,
            estimate.row,
            if charged { sample } else { None },
            danger,
        );
        let Some(score) = value.score(travel) else {
            continue;
        };
        answer.take(Choice {
            spot: s,
            charged,
            estimate,
            value,
            score,
        });
    }
    Some(answer)
}

impl LivingWorld {
    pub(in crate::game_server::bots::living_world) fn review_earning(
        &mut self,
        w: &LoadedWorldData,
        idx: usize,
        now: i64,
        room: &mut usize,
    ) -> bool {
        let b = &self.bots[idx];
        if *room == 0
            || self.earning_index.mobs.is_empty()
            || !eligible(b, now)
            || self.bot_visibility.is_tracked(b.id)
            || self.bot_visibility.is_retaliating(b.id)
            || self.services.booked(b.id)
        {
            return false;
        }
        *room -= 1;
        let started = Instant::now();
        let Some(answer) = choose(self, w, b, now) else {
            return false;
        };
        let target = answer
            .choice
            .filter(|c| c.spot.key != b.spot_id)
            .and_then(|c| self.hunt_index.saved(&self.spots, &c.spot.key));
        let (checked,repelled) = (answer.checked,answer.repelled);
        let none = answer.choice.is_none();
        let packet = answer.packet(now);
        self.work.earning_reviews += 1;
        self.work.spot_repelled += repelled;
        self.work.earning_candidates += checked;
        self.work.earning_unavailable += u64::from(none);
        self.work.earning_us += elapsed_us(started);
        let b = &mut self.bots[idx];
        b.decided(&mut self.trace, situations::EARNING, "earning", |b| {
            let mut row=json!({"answer":packet["spotId"].as_str().unwrap_or("none")});
            if let Some(prev)=b.extra_stats.get("earning").and_then(|v|v["spotId"].as_str()) {
                row["was"]=Value::from(prev);
            }
            row
        });
        if target.is_some() {
            b.signal(&mut self.trace, situations::Event::EarningMoved, now);
        }
        b.extra_stats.insert("earning".into(), packet);
        b.extra_stats.remove("nativeReconsider");
        economy::ShotBudget::sync_field(b);
        if let Some(s) = target {
            economy::travel_to_field(b, s, now);
            self.work.earning_moves += 1;
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests;
