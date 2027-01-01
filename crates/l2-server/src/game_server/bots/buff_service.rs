//! Player and background buff purchases share learned skills, recipients,
//! pricing, and real MP. No packet or database access in the quote rules.
use super::{
    buffs::Buff,
    living_world::{BotState, Interaction, LivingWorld, is_seated_bot},
};
use crate::game_server::effects::ActiveEffect;
use l2_bot_ops_core::bot_roles::role_class_id;
use l2_cold_world_core::rates::RateProfile;
use l2_hot_combat_core::EffectKind;
use prices::{Buyer, Prices};

mod background;
mod chat;
pub(in crate::game_server) mod halls;
pub(super) mod nearby;
pub(super) mod npc;
mod orders;
pub(in crate::game_server) use chat::{Quote, request};
pub(super) use chat::request_for;
pub(super) use orders::{interrupt_background, tick};

mod prices;

#[derive(Default)]
pub(in crate::game_server) struct Service {
    bookings: std::collections::HashMap<i64, i64>,
    orders: std::collections::VecDeque<orders::Order>,
    prices: Prices,
    npc_casts: Vec<npc::Launch>,
    sweep: nearby::Sweep,
    pub(super) halls: halls::Halls,
    window: background::Window,
}
impl Service {
    pub(super) fn hourly(&self, b: &BotState) -> i64 {
        self.prices.ten_minutes(b, b.last_resolved_ms).saturating_mul(6)
    }

    pub(super) fn set_rates(&mut self, rates: &RateProfile) {
        self.prices = Prices::for_rates(rates);
    }
}

pub(super) fn provider(b: &BotState) -> bool {
    matches!(b.role.as_str(), "healer" | "buffer")
        && !matches!(
            role_class_id(Some(b.class_id as i64)),
            None | Some(21 | 34 | 49..=52)
        )
        && b.profile
            .as_ref()
            .is_some_and(|p| p.tactics.buffs.iter().any(|s| s.sale_family.is_some()))
}

#[derive(Clone, Copy)]
struct Recipient<'a> {
    role: &'a str,
    shield: bool,
    effects: &'a [ActiveEffect],
    clock: u64,
}

impl Recipient<'_> {
    fn missing(&self, spell: &Buff) -> bool {
        spell.sale_family.is_some()
            && spell.useful(self.role,self.shield,false,self.effects,self.clock)
            // Ordinary support can refresh an almost-expired buff. Paid
            // service never charges for that refresh, even in its final ms.
            && !self.effects.iter().any(|e|
                e.kind==EffectKind::Buff && e.expires_at_ms.is_none_or(|t|t>self.clock)
                && spell.matches(e) &&
                if e.stack_family.is_some() && e.stack_family==spell.template.stack_family {
                    e.stack_order>=spell.template.stack_order
                } else {
                    e.level>=spell.template.level
                }
            )
    }
}

fn select<'a>(
    b: &'a BotState,
    buyer: Recipient<'_>,
    now: u64,
    range: Option<f64>,
) -> Vec<&'a Buff> {
    let mut best: Vec<&Buff> = Vec::new();
    let Some(p) = &b.profile else { return best };
    for spell in &p.tactics.buffs {
        if !b.buffs.can_cast(now, spell.magic) || !b.buffs.available(spell.template.id, now)
            || range.is_some_and(|d| d > spell.range.min(900.))
            || !buyer.missing(spell)
        {
            continue;
        }
        match best.iter_mut().find(|s| s.sale_family == spell.sale_family) {
            Some(slot) if spell.template.level > slot.template.level => *slot = spell,
            Some(_) => {}
            None => best.push(spell),
        }
    }
    best.sort_by_key(|s| s.template.id);
    best
}

#[cfg(test)]
pub(super) mod tests;
