//! A single typed forecast for the shop, warehouse and field. Only the
//! slow review simulates an encounter. A stock read uses the current bag
//! and wallet, including uncommitted item edits. No JSON reads on attacks.
use super::*;
use l2_bot_economy_core::kit_rule::{self as rule, Counter, Kit, Outing, Rates, Usage, Verdict};
use serde::{Deserialize, Serialize, ser::SerializeMap};
mod review;
mod spending;
pub(super) use spending::allowed;

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct Context {
    class: u32,
    level: i32,
    target: u32,
    party: bool,
    #[serde(rename = "use")]
    rates: [f64; 2],
    /// Hour, shot list price, potion list price, estimated potion, scroll and shot.
    prices: [f64; 6],
}

#[derive(Debug, Clone)]
pub(in crate::game_server::bots) struct Plan {
    context: Context,
    rates: Rates,
    // Transient and valid only during the lifetime of a combat profile.
    encounter: Option<grounds::earning::supplies::Encounter>,
}

impl Plan {
    pub(in crate::game_server::bots) fn invalidate_encounter(&mut self) {
        self.encounter = None;
    }

    pub(in crate::game_server::bots) fn rest_line(&self, b: &BotState) -> Option<f64> {
        (self.context.level == b.level
            && self.context.class == b.class_id
            && self.context.target == b.mob_id
            && !self.context.party)
            .then(|| self.context.rates[1].ceil())
    }
    pub(super) fn bag_hours(&self) -> f64 {
        self.rates.bag_hours
    }
    pub(super) fn set_horizon(&mut self, hours: f64) {
        self.rates.gap_hours = rule::round_rate(hours);
    }

    pub(in crate::game_server::bots::living_world) fn restore(
        stats: &mut serde_json::Map<String, Value>,
    ) -> Option<Box<Self>> {
        let native = stats.remove("nativeKit")?;
        let row = stats.remove("kitRates")?;
        let context: Context = serde_json::from_value(native).ok()?;
        let row: [f64; 9] = serde_json::from_value(row).ok()?;
        let rates = Rates::decode(&row)?;
        if context
            .prices
            .into_iter()
            .chain(context.rates)
            .any(|n| !n.is_finite() || n < 0.)
        {
            return None;
        }
        Some(Box::new(Self {
            context,
            rates,
            encounter: None,
        }))
    }

    pub(in crate::game_server::bots::living_world) fn encode<M: SerializeMap>(
        &self,
        m: &mut M,
    ) -> Result<(), M::Error> {
        // Rates are already rounded at review. Never re-run formatting per checkpoint.
        m.serialize_entry("kitRates", &self.rates.as_row())?;
        m.serialize_entry("nativeKit", &self.context)
    }

    fn matches(&self, b: &BotState, shot: u32, potion: u32) -> bool {
        self.context.class == b.class_id
            && self.context.level == b.level
            && self.context.target == b.mob_id
            && self.context.party == b.party_id.is_some()
            && self.rates.shots == shot
            && self.rates.potion == potion
    }

    // Capture only the first debit in a round. Loot or another purchase
    // in the same transaction can replace the last charge.
    pub(in crate::game_server::bots) fn uses(&self, id: u32) -> bool {
        id == self.rates.shots || id == self.rates.potion || matches!(id, 5789 | 5790)
    }
    pub(in crate::game_server::bots) fn lines(&self, b: &BotState) -> Option<u8> {
        use l2_bot_economy_core::decision_sections::{SupplyInput, lines_of, supply_of};
        let ammo = b.profile.as_ref()?.ammo;
        let kind = ammo::kind(b, ammo);
        let beginner = kind
            .beginner_id()
            .filter(|id| shots::is_compatible(kind, *id, ammo.rank))
            .map_or(0, |id| b.spare(id as u32).max(0));
        let [shots_per_hour, potions_per_hour] = self.context.rates;
        let row = self.rates.as_row();
        let supplies = supply_of(&SupplyInput {
            kit_rates: Some(&row),
            shots_per_hour,
            potions_per_hour,
            shot_id: self.rates.shots as f64,
            shot_inventory_amount: b.spare(self.rates.shots) as f64,
            shot_beginner_amount: beginner as f64,
            potion_id: self.rates.potion as f64,
            potion_inventory_amount: b.spare(self.rates.potion) as f64,
        });
        Some(lines_of(&supplies) as u8)
    }

    fn stocks(&self, b: &BotState, beginner: i64) -> Kit {
        let mut rates = self.rates;
        if b.shot_budget.skips_charges(b) {
            rates.verdict = Verdict::Bare;
        }
        let [shots, potions] = self.context.rates;
        let [hour, list_shots, list_potions, potion, scroll, shot] = self.context.prices;
        let bag = rule::Bag {
            shots: Counter {
                held: b.spare(rates.shots).saturating_add(beginner),
                estimate: shot,
                list: list_shots,
            },
            potions: Counter {
                held: b.spare(rates.potion),
                estimate: potion,
                list: list_potions,
            },
            scrolls: Counter {
                held: b.spare(routes::SCROLL),
                estimate: scroll,
                list: scroll,
            },
            wallet: (b.adena as f64 - funding::clan_credit(b)).max(0.),
            hour,
            closed: l2_world_data::restart::closes_towns(b.karma),
        };
        rule::read(Some(rates), Usage { shots, potions }, bag)
    }
}

pub(super) fn read(b: &BotState) -> Option<Kit> {
    let plan = b.provisions.as_ref()?;
    let ammo = b.profile.as_ref()?.ammo;
    let kind = ammo::kind(b, ammo);
    let shot = shots::shot_id_for(kind, ammo.rank) as u32;
    if !plan.matches(b, shot, purchase_potion_self_id(b.level as f64) as u32) {
        return None;
    }
    let beginner = kind
        .beginner_id()
        .filter(|id| shots::is_compatible(kind, *id, ammo.rank))
        .map_or(0, |id| b.spare(id as u32).max(0));
    Some(plan.stocks(b, beginner))
}

pub(super) fn needs(b: &BotState, shot: u32, potion: u32, beginner: i64) -> Option<[Need; 3]> {
    let plan = b.provisions.as_ref()?.as_ref();
    if !plan.matches(b, shot, potion) {
        return None;
    }
    let kit = plan.stocks(b, beginner);
    let need = |id, r: rule::Stock| Need {
        id,
        missing: r.missing(),
        minimum: r.below_line(),
    };
    Some([
        need(shot, kit.shots),
        need(potion, kit.potions),
        need(routes::SCROLL, kit.scrolls),
    ])
}

#[cfg(test)]
mod tests;
