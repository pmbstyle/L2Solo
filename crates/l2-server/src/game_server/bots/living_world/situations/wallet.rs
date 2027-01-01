//! A retained JS wishSections object may also contain facts owned by other
//! decisions. Touch just the thresholds taken or armed by this purchase.
use super::*;
use l2_bot_economy_core::decision_sections::{
    AffordKind, AffordThreshold, MoneyBaseline, money_crossings, unspent,
};
use serde_json::Map;

const KEY: &str = "wishSections";

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Watch {
    // Zero means no edge in this direction. No JSON decode in the common case.
    up: f64,
    down: f64,
}
pub(super) fn read(stats: &Map<String, Value>) -> MoneyBaseline {
    let Some(row) = stats.get(KEY) else {
        return MoneyBaseline::default();
    };
    let positive = |v: &Value| v.as_f64().filter(|x| *x > 0.);
    let a = &row["affordAt"];
    MoneyBaseline {
        afford_at: positive(&a["at"]).map(|at| AffordThreshold {
            at,
            kind: AffordKind::from_str_lossy(a["kind"].as_str()),
        }),
        bag_at: positive(&row["bagAt"]),
        funded_at: positive(&row["fundedAt"]),
    }
}
impl Watch {
    pub(super) fn restore(stats: &Map<String, Value>) -> Self {
        Self::for_plan(read(stats))
    }
    fn for_plan(b: MoneyBaseline) -> Self {
        Self {
            up: b
                .afford_at
                .map(|a| a.at)
                .into_iter()
                .chain(b.bag_at)
                .reduce(f64::min)
                .unwrap_or(0.),
            down: b.funded_at.unwrap_or(0.),
        }
    }
}
impl BotState {
    pub(in crate::game_server::bots::living_world) fn arm_money(
        &mut self,
        b: MoneyBaseline,
        at: Option<i64>,
    ) {
        self.decisions.cash = Watch::for_plan(b);
        let v = self
            .extra_stats
            .entry(KEY)
            .or_insert_with(|| Value::Object(Map::new()));
        if !v.is_object() {
            *v = Value::Object(Map::new());
        }
        let row = v.as_object_mut().expect("wallet row is a JSON object");
        if let Some(at) = at {
            row.insert("at".into(), Value::from(at));
        }
        if let Some(a) = b.afford_at {
            row.insert("affordAt".into(), json!({"at":a.at,"kind":a.kind.as_str()}));
        } else {
            row.remove("affordAt");
        }
        for (key, amount) in [("bagAt", b.bag_at), ("fundedAt", b.funded_at)] {
            if let Some(x) = amount {
                row.insert(key.into(), Value::from(x));
            } else {
                row.remove(key);
            }
        }
    }

    /// A fare paid from the allocation reduces the amount still due at the
    /// shop. Debits from unrelated money must still be heard as out_of_money.
    pub(in crate::game_server::bots::living_world) fn rebase_funding(
        &mut self,
        funded: Option<f64>,
    ) {
        if self.decisions.cash.down > 0. {
            let mut b = read(&self.extra_stats);
            b.funded_at = funded.filter(|x| *x > 0.);
            self.arm_money(b, None);
        }
    }
    pub(in crate::game_server::bots::living_world) fn check_money(
        &mut self,
        t: &mut Trace,
        now: i64,
    ) {
        let w = self.decisions.cash;
        let bag = self.adena.max(0) as f64;
        // The counter debit already excludes store escrow. Do not let a clan
        // deposit wake a personal purchase or cover a lost allocation.
        if (w.up == 0. || bag < w.up)
            && (w.down == 0.
                || (bag >= w.down
                    && !self.extra_stats.contains_key("marketErrand")
                    && !self.extra_stats.contains_key("marketErrands")))
        {
            return;
        }
        let wallet = (bag - economy::clan_credit(self)).max(0.);
        if (w.up == 0. || wallet < w.up) && wallet >= w.down {
            return;
        }
        let b = read(&self.extra_stats);
        for reason in money_crossings(wallet, Some(&b), None) {
            let event = match reason {
                "goal_affordable:focus" => Event::CanBuyFocus,
                "goal_affordable:potions" => Event::CanBuyPotions,
                "out_of_money" => Event::OutOfMoney,
                _ => continue,
            };
            self.signal(t, event, now);
        }
        self.arm_money(unspent(Some(&b), wallet, None).unwrap_or_default(), None);
    }
}
