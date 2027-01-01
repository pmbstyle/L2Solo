use super::*;
use crate::game_server::perf::elapsed_us;
use l2_bot_party_core::party_loot_pvp::{SOLO_BAG_SLOTS, load_limit};
use l2_bot_travel_core::travel_ways::{TOWNS, landing_town_idx};
use std::time::Instant;

fn scroll_saving(b: &BotState) -> Option<f64> {
    if l2_world_data::restart::closes_towns(b.karma) {
        return Some(0.);
    }
    let from = (b.spot_x, b.spot_y, b.spot_z);
    if from.0 == 0 && from.1 == 0 {
        return None;
    }
    let town = &TOWNS[landing_town_idx(from.0 as f64, from.1 as f64, from.2 as f64)];
    let to = (town.loc_x as i32, town.loc_y as i32, town.loc_z as i32);
    let walk = routes::Route::town(b, from, to, false)?;
    let recall = routes::Route::town(b, from, to, true)?;
    Some(if recall.scroll() {
        (walk.duration - recall.duration).max(0) as f64 / 3_600_000.
    } else {
        0.
    })
}

fn forecast(l: &LivingWorld, w: &LoadedWorldData, b: &BotState, now: i64) -> Option<(Plan, bool)> {
    let shops = &l.suppliers;
    let profile = b.profile.as_ref()?;
    let ammo = profile.ammo;
    let kind = ammo::kind(b, ammo);
    let charges = shots::weapon_shot_cost(kind, ammo.soul, ammo.spirit);
    let shot = shots::shot_id_for(kind, ammo.rank) as u32;
    let potion = purchase_potion_self_id(b.level as f64) as u32;
    let beginner = kind
        .beginner_id()
        .filter(|id| shots::is_compatible(kind, *id, ammo.rank))
        .map(|id| id as u32);
    let held = |id| b.spare(id).max(0);
    let free = beginner.map_or(0, held);
    let paid = held(shot);
    let price = |id| {
        l.hunt_prices
            .price(id)
            .unwrap_or_else(|| shops.replacement(id, &l.market_counters))
            .max(0.)
    };
    let list = |id| {
        let x = shops.workshops.catalog.npc_price_of(id);
        if x.is_finite() && x > 0. {
            x
        } else {
            price(id)
        }
    };
    let (shot_price, healing) = (price(shot), price(potion));
    let verdict = if charges == 0 || b.shot_budget.skips_charges(b) {
        Verdict::Bare
    } else if shot_price > 0. && b.shot_budget.funds(shot, shot_price.ceil() as i64) {
        Verdict::Refill
    } else if (free > 0 && b.shot_budget.loads(shot, true))
        || (paid > 0 && b.shot_budget.loads(shot, false))
    {
        Verdict::Owned
    } else {
        Verdict::Bare
    };
    let charge = verdict != Verdict::Bare;
    let fallback = ammo::Forecast::hourly(
        b.class_id,
        b.id,
        b.level,
        charge,
        kind == ShotKind::BlessedSpiritshot,
    );
    let projection = l.finance.projection(w, b, shops.progression_cap);
    let hour = projection
        .income
        .filter(|n| *n > 0.)
        .unwrap_or_else(|| l.services.hourly(b) as f64)
        .max(0.);
    // Pet availability, arrival, current HP and MP enter their simulation.
    let reusable = profile.tactics.servitors.is_none() && b.mob_id != 0;
    let previous = b
        .provisions
        .as_ref()
        .filter(|p| {
            reusable && p.matches(b, shot, potion) && (p.rates.verdict != Verdict::Bare) == charge
        })
        .and_then(|p| p.encounter);
    let (sample, hit) =
        grounds::earning::supplies::encounter(l, w, b, now, charge, fallback, previous)?;
    let measured = sample.read(b, charge, hour, healing);
    let use_rate = measured.use_rate;
    let potion_use = use_rate.potions + measured.rest_use;
    let (slots, load, limit, maximum) = b.inventory_limits(w)?;
    let (sold, sold_load) = shops
        .clearance
        .after_sale(w, b, slots, load, limit, maximum);
    let stack = |id| w.item_wire.get(&id).map_or(0., |row| row.mass.max(0.));
    let scroll = held(routes::SCROLL) == 0;
    let planned = i64::from(use_rate.shots > 0. && free == 0 && paid == 0)
        + i64::from(potion_use > 0. && held(potion) == 0)
        + i64::from(scroll);
    let total = if b.party_id.is_some() {
        limit as i64
    } else {
        (limit as i64).min(i64::from(SOLO_BAG_SLOTS))
    };
    let supplied = paid as f64 * stack(shot)
        + held(potion) as f64 * stack(potion)
        + free as f64 * beginner.map_or(0., stack);
    let outing = Outing {
        free_slots: total - slots + sold - planned,
        stacks_per_hour: measured.stacks,
        free_load: load_limit(maximum) - load + sold_load + supplied
            - if scroll { stack(routes::SCROLL) } else { 0. },
        drop_load_per_hour: measured.load,
    };
    let hours = outing.hours([(use_rate.shots, stack(shot)), (potion_use, stack(potion))]);
    let loss = if measured.deaths > 0. {
        earning_terms(
            w,
            b,
            shops.progression_cap,
            hour,
            projection.xp_per_hour,
            projection.hours,
        )
        .death_hours
    } else {
        0.
    };
    let rates = Rates {
        shots: shot,
        verdict,
        potion,
        shot_benefit: if use_rate.shots > 0. {
            fallback[3] / use_rate.shots
        } else {
            0.
        },
        potion_benefit: if potion_use > 0. {
            (measured.deaths * loss + measured.rest_saved) / potion_use
        } else {
            0.
        },
        rest_use: measured.rest_use,
        scroll_hours: scroll_saving(b),
        bag_hours: if hours.is_finite() { hours } else { 1. },
        gap_hours: if b
            .extra_stats
            .get("money")
            .and_then(|m| m.get(3)?.as_f64())
            .is_some_and(|v| v > 0.)
        {
            projection.hours
        } else {
            0.
        },
    }
    .rounded();
    let context = Context {
        class: b.class_id,
        level: b.level,
        target: b.mob_id,
        party: b.party_id.is_some(),
        rates: [use_rate.shots, use_rate.potions],
        prices: [
            hour,
            list(shot),
            list(potion),
            healing,
            price(routes::SCROLL),
            shot_price,
        ],
    };
    Some((
        Plan {
            rates,
            context,
            encounter: reusable.then_some(sample),
        },
        hit,
    ))
}

impl LivingWorld {
    pub(in crate::game_server::bots::living_world) fn review_kit(
        &mut self,
        w: &LoadedWorldData,
        index: usize,
        now: i64,
    ) {
        let start = Instant::now();
        let Some((p, hit)) = forecast(self, w, &self.bots[index], now) else {
            return;
        };
        let b = &mut self.bots[index];
        self.work.kit_forecasts += 1;
        self.work.kit_reused += u64::from(hit);
        self.work.kit_restock += u64::from(p.rates.verdict == Verdict::Refill);
        self.work.kit_owned += u64::from(p.rates.verdict == Verdict::Owned);
        self.work.kit_rest += u64::from(p.rates.rest_use > 0.);
        if let Some(q) = &mut b.provisions {
            **q = p;
        } else {
            b.provisions = Some(Box::new(p));
        }
        self.work.kit_us += elapsed_us(start);
    }
}
