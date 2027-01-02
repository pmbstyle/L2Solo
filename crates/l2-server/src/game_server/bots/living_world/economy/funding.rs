//! Member funds for a clan errand. Native characters keep the combat
//! reserve. Migrated wallets can also hold funded wishes and treasury cash.
use super::*;
use l2_bot_economy_core::price_belief::{self as pricing, SpendableInput, SpendableOptions};

pub(super) const PACKET_CAPACITY: usize =
    pricing::MONEY_QUEUE + (pricing::MONEY_ROW_STRIDE + 1) * pricing::MONEY_ROWS + 2;

pub(super) fn packet<'a>(
    money: &Value,
    buffer: &'a mut [f64; PACKET_CAPACITY],
) -> Option<&'a [f64]> {
    let rows = money.as_array()?;
    let slice = buffer.get_mut(..rows.len())?;
    for (x, row) in slice.iter_mut().zip(rows) {
        *x = row.as_f64()?;
    }
    Some(slice)
}

pub(in crate::game_server::bots::living_world) fn clan_credit(b: &BotState) -> f64 {
    let mut held = Vec::new();
    let items = b
        .extra_stats
        .get("marketErrands")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .chain(b.extra_stats.get("marketErrand"));
    for v in items {
        let (Some(town), Some(id), Some(at)) =
            (v["town"].as_str(), v["selfId"].as_u64(), v["at"].as_i64())
        else {
            continue;
        };
        if id == 0
            || town.is_empty()
            || v["purpose"] != "clan"
            || v["amount"].as_i64().unwrap_or(0) <= 0
            || b.last_resolved_ms.saturating_sub(at) >= 30 * 60 * 1000
        {
            continue;
        }
        let part = v["tag"]["clanPart"].as_f64().unwrap_or(0.).max(0.);
        // JS retains one copy per purpose, town and item. marketErrand
        // is the lead row, also mirrored in the combined itinerary.
        if let Some((_, _, prior)) = held.iter_mut().find(|(t, i, _)| *t == town && *i == id) {
            *prior = part;
        } else if held.len() < 8 {
            held.push((town, id, part));
        }
    }
    held.iter().map(|row| row.2).sum()
}

impl Suppliers {
    pub(in crate::game_server::bots::living_world) fn help_budget(
        &self,
        b: &BotState,
        item_id: u32,
    ) -> Option<i64> {
        self.funded_budget(
            b,
            SpendableOptions {
                item_id,
                ..Default::default()
            },
        )
    }

    pub(in crate::game_server::bots::living_world) fn order_budget(
        &self,
        b: &BotState,
    ) -> Option<i64> {
        self.funded_budget(
            b,
            SpendableOptions {
                free: true,
                ..Default::default()
            },
        )
    }

    // Companion terms have infinite priority. The row id only affects
    // debiting the packet at payment, so price a whole town in one pass.
    pub(super) fn companion_budget(&self, b: &BotState) -> Option<i64> {
        b.extra_stats.get("money")?.as_array()?;
        self.funded_budget(b, pricing::companion_terms(0))
    }

    fn funded_budget(&self, b: &BotState, options: SpendableOptions) -> Option<i64> {
        let available = gear::budget(self, b)?.max(0);
        if !b.extra_stats.contains_key("money")
            && !b.extra_stats.contains_key("marketErrand")
            && !b.extra_stats.contains_key("marketErrands")
        {
            return Some(available);
        }
        let mut buffer = [0.; PACKET_CAPACITY];
        let money_packet = match b.extra_stats.get("money") {
            Some(money) => Some(packet(money, &mut buffer)?),
            None => None,
        };
        if !options.free && !money_packet.is_some_and(pricing::has_money) {
            return None;
        }
        let credit = clan_credit(b);
        let escrow = b
            .afk_shop
            .as_ref()
            .filter(|s| s.store_type == 3)
            .map_or(0, |s| s.escrow_adena);
        let input = SpendableInput {
            adena: b.adena as f64,
            escrow: escrow as f64,
            clan_credit: credit,
            money_packet,
            operating_reserve: b.adena.saturating_sub(available) as f64,
            raid_budget: None,
            options,
        };
        Some(
            (pricing::payable_core(&input, 0.) as i64)
                .min(available.saturating_sub(credit as i64))
                .max(0),
        )
    }
}
