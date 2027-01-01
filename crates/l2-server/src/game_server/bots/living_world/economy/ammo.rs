//! Every refill, whether from a shop or a clan, uses the weapon's actual
//! grade and charge. Do not strand an open stack to change the grade of
//! spiritshots on a caster before its next earning review.
use super::*;
mod forecast;
use crate::persistence::bot_clans::warehouse::supplies::Refill;
pub(in crate::game_server::bots) use forecast::Budget;
pub(super) use forecast::Forecast;

pub(in crate::game_server::bots::living_world) fn kind(b: &BotState, ammo: crate::game_server::bots::loot::Ammunition) -> ShotKind {
    if !forecast::spirit(b.class_id) {
        return ShotKind::Soulshot;
    }
    let unit = i64::from(ammo.spirit.max(1));
    let held = |k: ShotKind| b.spare(shots::shot_id_for(k, ammo.rank) as u32) >= unit;
    if held(ShotKind::BlessedSpiritshot) {
        return ShotKind::BlessedSpiritshot;
    }
    if held(ShotKind::Spiritshot)
        || ShotKind::Spiritshot.beginner_id().is_some_and(|id| {
            shots::is_compatible(ShotKind::Spiritshot, id, ammo.rank) && b.spare(id as u32) >= unit
        })
    {
        return ShotKind::Spiritshot;
    }
    let ordinary = shots::shot_id_for(ShotKind::Spiritshot, ammo.rank) as u32;
    if b.shot_budget.choice(ordinary).unwrap_or_else(|| {
        b.extra_stats
            .get("earning")
            .is_some_and(|x| x["shotKind"] == "blessedSpiritshot")
    }) {
        ShotKind::BlessedSpiritshot
    } else {
        ShotKind::Spiritshot
    }
}

impl BotState {
    /// Personal stock, pending consumption, and deliveries already accepted
    /// all count. Free shots do not require Adena, but still occupy real
    /// backpack slots and must stay below the first load penalty.
    pub(in crate::game_server::bots::living_world) fn clan_refill(
        &self,
        w: &LoadedWorldData,
        id: u32,
    ) -> Option<Refill> {
        let [_, need, ..] = Need::current(self)?;
        if need.id != id || need.minimum <= 0 || need.missing <= 0 {
            return None;
        }
        let incoming = self
            .extra_stats
            .get("acceptedIncoming")
            .and_then(|v| v.get(id.to_string()))
            .and_then(Value::as_i64)
            .unwrap_or(0)
            .max(0);
        let personal = storage::available(self, id).max(0);
        let covered = personal.saturating_add(incoming);
        if covered >= need.minimum {
            return None;
        }
        let held = self.spare(id);
        if held < 0 {
            return None;
        }
        let requested = capacity(w, self, id, need.missing - covered);
        (requested > 0).then_some(Refill {
            clan: self.clan_id,
            item: id,
            held,
            requested,
        })
    }
}

pub(super) fn capacity(w: &LoadedWorldData, b: &BotState, id: u32, want: i64) -> i64 {
    if want <= 0 {
        return 0;
    }
    let Some(wire) = w.item_wire.get(&id) else {
        return 0;
    };
    let Some((_, load, _, max_load)) = b.inventory_limits(w) else {
        return 0;
    };
    let mut qty = want;
    if wire.mass > 0. {
        qty = qty.min((((max_load * 0.5).ceil() - 1. - load) / wire.mass).floor() as i64);
    }
    if qty <= 0 || !b.can_receive(w, id, qty, wire.stackable) {
        return 0;
    }
    qty
}
