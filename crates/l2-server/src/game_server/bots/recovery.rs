//! Healing stock follows the bot across the visible/background boundary.
//! A potion is paid for at use. A periodic dose is never a second purchase.
use super::{aid, living_world::BotState, loot::Bag};
use crate::game_server::{OutboundCmd, WorldState};
use l2_bot_party_core::gear_potions::{
    HOT_TICK_MS, HOT_TICKS, POTIONS, cold_effect_for, select_potion_index, use_threshold,
};
use l2_c4_protocol::game_responses::{encode_magic_skill_launched, encode_skill_started};
use serde::{Deserialize, Serialize};

/// Visible rest owns its own recovery clock, including a healer waiting
/// beside a poisoned leader. Unprofiled actors use the entity's base rates.
pub(super) fn seated_gain(state: &WorldState, idx: usize, seconds: f64) -> (f64, f64) {
    let b = &state.sim.living.bots[idx];
    let (hp, mp) = b.profile.as_ref().map_or_else(
        || {
            state
                .hot_world
                .get_regen(b.id as u32)
                .map_or((0., 0.), |(hp, mp, _)| (hp as f64, mp as f64))
        },
        |p| (p.hp_regen, p.mp_regen),
    );
    let elapsed = seconds * l2_stat_core::regen_state_multiplier(true, false);
    (hp * elapsed, mp * elapsed)
}

// No learned C4 skill has ID zero.
pub(super) const ACTION_LOCK: u32 = u32::MAX;
pub(super) const POTION_REUSE: u32 = 0;
pub(super) const DRINK_MS: i64 = 1_000;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Periodic {
    pub at: i64,
    pub interval: i64,
    pub remaining: u32,
    pub amount: f64,
}

impl Periodic {
    pub fn from_snapshot(
        value: Option<&serde_json::Value>,
        now: i64,
        rewind: i64,
    ) -> Option<Box<Self>> {
        let mut p: Self = serde_json::from_value(value?.clone()).ok()?;
        if p.interval != HOT_TICK_MS as i64
            || !(1..=HOT_TICKS).contains(&p.remaining)
            || !POTIONS
                .iter()
                .any(|v| v.hot && (v.heal / HOT_TICKS as f64 - p.amount).abs() < 1e-6)
        {
            return None;
        }
        // A restart cannot collect every missed pulse at once.
        p.at =
            p.at.saturating_sub(rewind)
                .clamp(now, now.saturating_add(p.interval));
        Some(Box::new(p))
    }

    pub fn tick(slot: &mut Option<Self>, at: i64) -> f64 {
        let Some(effect) = slot.as_mut() else {
            return 0.;
        };
        let amount = effect.advance(at);
        if effect.remaining == 0 {
            *slot = None;
        }
        amount
    }

    fn advance(&mut self,at:i64)->f64 {
        if at < self.at { return 0.; }
        let interval = self.interval.max(1);
        let n = (at.saturating_sub(self.at)/interval)
            .saturating_add(1).min(i64::from(self.remaining));
        self.remaining -= n as u32;
        self.at = self.at.saturating_add(interval.saturating_mul(n));
        self.amount * n as f64
    }
}

mod dots;
pub(super) use dots::Dots;

pub(super) struct Dose {
    item: i32,
    pub heal: f64,
    pub hot: Option<Periodic>,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn drink(
    b: &BotState,
    expenses: &mut Bag,
    hp: f64,
    max: f64,
    at: i64,
    active: bool,
    pvp: bool,
) -> Option<Dose> {
    let mana = b.profile.as_ref()?.tactics.rest_mana;
    let threshold = if pvp {
        0.65
    } else {
        use_threshold(&b.role, mana)
    };
    if hp <= 0. || hp > threshold * max || (!pvp && active) {
        return None;
    }
    let held = POTIONS.map(|p| {
        let id = p.self_id as u32;
        (b.spare(id) + expenses.amount(id)) as f64
    });
    let index = select_potion_index(held, hp, max, &b.role, mana, false, pvp, active)?;
    pay(b, expenses, index, at)
}

fn pay(b: &BotState, expenses: &mut Bag, index: usize, at: i64) -> Option<Dose> {
    let item = POTIONS[index].self_id;
    let effect = cold_effect_for(index, at as f64)?;
    if !expenses.spend(b, item as u32, 1) {
        return None;
    }
    Some(Dose {
        item,
        heal: effect.immediate_heal,
        hot: effect.hot.map(|hot| Periodic {
            at: hot.next_at as i64,
            interval: hot.interval_ms as i64,
            remaining: hot.remaining,
            amount: hot.heal,
        }),
    })
}

/// A solo C4 rest may spend a surplus bottle only if HP holds up the
/// next fight. Keep the whole survival line and every instant PvP dose.
pub(super) fn rest_drink(
    b: &BotState,
    expenses: &mut Bag,
    hp: f64,
    mp: f64,
    at: i64,
    price: impl Fn(u32) -> Option<f64>,
) -> Option<Dose> {
    use l2_bot_ai_core::combat_policy::{
        REST_RESTED_HP, RestPotionDrinkIn, rest_potion_between_fights,
    };
    let profile = b.profile.as_ref()?;
    if b.dead
        || b.party_id.is_some()
        || b.observing_raid.is_some()
        || b.clan_duty()
        || b.activity != "hunting"
        || hp <= 0.
        || REST_RESTED_HP * b.max_hp - hp < POTIONS[0].heal
    {
        return None;
    }
    let hour = b.extra_stats.get("money")?.get(0)?.as_f64()?;
    if hour <= 0. {
        return None;
    }
    let line = match &b.provisions {
        Some(plan) => plan.rest_line(b)?,
        None => 0.,
    };
    let drinks = POTIONS.map(|p| {
        let id = p.self_id as u32;
        let held = if p.hot {
            (b.spare(id) + expenses.amount(id)).max(0)
        } else {
            0
        };
        let price = if held > 0 {
            price(id)
                .filter(|v| *v >= 0. && v.is_finite())
                .unwrap_or(f64::INFINITY)
        } else {
            0.
        };
        RestPotionDrinkIn {
            heal: p.heal,
            price,
            held: held as f64,
        }
    });
    let seated = l2_stat_core::regen_state_multiplier(true, false) / 1000.;
    let i = rest_potion_between_fights(
        hp,
        b.max_hp,
        mp,
        b.max_mp,
        profile.hp_regen * seated,
        profile.mp_regen * seated,
        l2_stat_core::REGEN_TICK_SECONDS * 1000.,
        profile.tactics.sits_for_mana(false),
        hour,
        line,
        &drinks,
    )?;
    pay(b, expenses, i as usize, at)
}

pub(super) fn seated(
    state: &mut WorldState,
    slot: usize,
    hp: f64,
    mp: f64,
    now: u64,
    out: &mut Vec<OutboundCmd>,
) {
    let l = &mut state.sim.living;
    let b = &l.bots[slot];
    if b.buffs.potion.is_some()
        || !b.buffs.available(POTION_REUSE, now)
        || l.bot_visibility.pve.get(&b.id).is_some_and(|p| p.casting())
        || l.bot_visibility.is_retaliating(b.id)
    {
        return;
    }
    let mut expenses = Bag::default();
    let Some(d) = rest_drink(b, &mut expenses, hp, mp, now as i64, |id| l.rest_price(id)) else {
        return;
    };
    let Some(skill) = l2_items_core::item_skills::resolve(d.item) else {
        return;
    };
    let Some(hot) = d.hot else { return };
    let b = &mut l.bots[slot];
    b.spend_bag(expenses);
    b.buffs.reserve(POTION_REUSE, now, DRINK_MS as u64);
    b.buffs.potion = Some(Box::new(hot));
    l.work.supplies_used += 1;
    l.work.visible_rest_drinks += 1;
    let (id, at) = (b.id, (b.loc_x, b.loc_y, b.loc_z));
    animate(state, id, skill, at, out);
}

pub(super) fn visible(state: &mut WorldState, slot: usize, now: u64, out: &mut Vec<OutboundCmd>) {
    let l = &mut state.sim.living;
    let b = &mut l.bots[slot];
    let id = b.id;
    // Hot bot entities have no engine regeneration. Spend one C4 pulse
    // here so the authoritative actor and the hot snapshot never diverge.
    if b.dead || state.char_to_conn.contains_key(&id) {
        return;
    }
    let seconds = l.bot_visibility.natural_regen(id, now);
    let regen = seconds > 0.
        && (b.hp < b.max_hp || b.mp < b.max_mp)
        && matches!(
            b.activity.as_str(),
            "siege" | "party_companion" | "hunting" | "ambition" | "alliance"
        )
        && b.errand.is_none()
        && !b.war_patrol();
    if !regen && !b.buffs.has_pulses() && b.buffs.potion.is_none() && b.hp > b.max_hp * 0.65 {
        return;
    }
    let in_combat = l.bot_visibility.help.injured(id, now as i64)
        || l.bot_visibility.is_retaliating(id)
        || b.activity == "pvp"
        || l.bot_visibility
            .pve
            .get(&id)
            .and_then(|p| p.target_npc_id)
            .is_some_and(|npc| {
                state
                    .npc_world
                    .npcs
                    .get(&npc)
                    .is_some_and(|n| !n.dead && n.combat.is_some())
            });
    let (mut gain, mut mana, credited) = b.buffs.pulse_for(now, id, b.hp, b.max_hp, in_combat);
    if regen && let Some(p) = &b.profile {
        gain += p.hp_regen * seconds;
        mana += p.mp_regen * seconds;
    }
    if let Some(p) = b.buffs.potion.as_mut().filter(|p| p.at <= now as i64) {
        gain += p.amount;
        p.remaining = p.remaining.saturating_sub(1);
        p.at = (now as i64).saturating_add(p.interval);
        if p.remaining == 0 {
            b.buffs.potion = None;
        }
    }
    let pve = l.bot_visibility.pve.get(&id);
    let pvp = l.bot_visibility.is_retaliating(id);
    let can_drink = (pvp
        || pve
            .and_then(|p| p.target_npc_id)
            .is_some_and(|tid| state.npc_world.npcs.get(&tid).is_some_and(|n| !n.dead)))
        && !pve.is_some_and(|p| p.casting())
        && !l.bot_visibility.retaliation_casting(id)
        && b.buffs.can_attack(now)
        && b.buffs.available(POTION_REUSE, now);
    let dose = if can_drink {
        let mut expenses = Bag::default();
        drink(
            b,
            &mut expenses,
            b.hp + gain,
            b.max_hp,
            now as i64,
            b.buffs.potion.is_some(),
            pvp,
        )
        .and_then(|d| {
            let skill = l2_items_core::item_skills::resolve(d.item)?;
            b.spend_bag(expenses);
            b.buffs.reserve(POTION_REUSE, now, DRINK_MS as u64);
            l.work.supplies_used += 1;
            if let Some(hot) = d.hot {
                b.buffs.potion = Some(Box::new(hot));
            }
            gain += d.heal;
            Some((skill, b.loc_x, b.loc_y, b.loc_z))
        })
    } else {
        None
    };
    if let Some((s, x, y, z)) = dose {
        animate(state, id, s, (x, y, z), out);
    }
    if (gain != 0. || mana != 0.)
        && let Some(s) = state.hot_world.get_entity(id as u32)
        && (gain < 0. || mana < 0. || (gain > 0. && s.hp < s.max_hp) || (mana > 0. && s.mp < s.max_mp))
    {
        aid::write_vitals(
            state,
            id as u32,
            f64::from(s.hp) + gain,
            f64::from(s.mp) + mana,
            s.cp as f64,
            out,
        );
        for helper in credited {
            aid::memory::record(
                state,
                helper,
                id as u32,
                super::living_world::Interaction::Healed,
                now as i64,
            );
        }
    }
}

fn animate(
    state: &mut WorldState,
    id: i64,
    s: l2_items_core::item_skills::ItemSkillDef,
    (x, y, z): (i32, i32, i32),
    out: &mut Vec<OutboundCmd>,
) {
    let started = encode_skill_started(
        id as i32,
        id as i32,
        s.skill_id,
        s.level,
        0,
        DRINK_MS as i32,
        x,
        y,
        z,
    );
    let landed = encode_magic_skill_launched(id as i32, s.skill_id, s.level, &[id as i32]);
    super::bot_visibility::broadcast_bot_packet_in_state(state, id, &started, out);
    super::bot_visibility::broadcast_bot_packet_in_state(state, id, &landed, out);
}
