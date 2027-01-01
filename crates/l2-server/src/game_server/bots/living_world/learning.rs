//! Personal return from real cold fights. The resolver can yield mid-cast
//! or after a bounded number of actions, so slices are accumulated through
//! a win, death or retreat. No extra inventory pass on a normal hit.
use super::*;
use l2_bot_party_core::hunt_combat as rules;
use rules::{EffRowIn, HuntClockOut, StayOut};
use serde::{Deserialize, Serialize};

mod evidence;
mod market;
mod wire;
pub(super) use market::Prices;
#[cfg(test)]
mod tests;

#[derive(Clone, Debug, Default)]
pub(in crate::game_server::bots) struct Journal {
    rows: Vec<EffRowIn>,
    clock: HuntClockOut,
    stay: Option<StayOut>,
    // Only the unfinished fight is native. Completed rows use JS keys.
    pending: Pending,
    context: Option<Context>,
    skip_gap: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Pending {
    spot: String,
    roster: u64,
    ms: i64,
    cost: f64,
}
#[derive(Clone, Debug)]
struct Context {
    class: u32,
    level: i32,
    rates: [f64; 4],
    keys: [String; 2],
    equipped: Box<[(u32, i16)]>,
}
impl Context {
    fn new(bot: &BotState, rates: [f64; 4]) -> Self {
        let class = bot.class_id.to_string();
        let items: Box<[_]> = bot
            .profile
            .iter()
            .flat_map(|p| Self::gear(&p.kit))
            .collect();
        let mut equipped: Vec<_> = items.iter().map(|(id, e)| format!("{id}:{e}")).collect();
        let keys = ["solo", "party"].map(|mode| {
            rules::efficiency_signature(
                &class,
                bot.level.into(),
                mode,
                rates[0],
                rates[1],
                rates[2],
                rates[3],
                &mut equipped,
            )
        });
        Self {
            class: bot.class_id,
            level: bot.level,
            rates,
            keys,
            equipped: items,
        }
    }
    fn gear(kit: &Kit) -> impl Iterator<Item = (u32, i16)> + '_ {
        kit.items
            .iter()
            .filter(|r| r.equipped && r.amount > 0)
            .map(|r| (r.self_id, r.enchant))
    }
    fn matches(&self, b: &BotState) -> bool {
        self.class == b.class_id && self.level == b.level
    }
}

impl Journal {
    pub(super) fn pause(&mut self) {
        // As in nextClock, a visible interval or restart is not travel time.
        self.skip_gap = true;
        self.pending.ms = 0;
        self.pending.cost = 0.;
    }
    pub(in crate::game_server::bots) fn refresh_kit(&mut self, kit: &Kit) {
        // Updating a timed buff rebuilds combat stats but leaves the JS
        // earning signature unchanged. Compare worn items without allocation.
        if self
            .context
            .as_ref()
            .is_some_and(|c| Context::gear(kit).ne(c.equipped.iter().copied()))
        {
            self.context = None;
        }
    }
}

#[derive(Default)]
pub(super) struct Slice {
    ms: i64,
    stamp: u64,
    roster: Option<Arc<str>>,
    done: bool,
    exp: i64,
    adena: i64,
    wins: u64,
    cost: f64,
}
impl Slice {
    pub(super) fn read(b: &BotState, d: &mut BotDelta, prices: &Prices) -> Self {
        let f = &mut d.fight;
        if b.spot_id.is_empty() || b.observing_raid.is_some() || b.clan_duty() {
            return Self::default();
        }
        Self {
            ms: f.played_ms,
            stamp: f.roster_key,
            roster: f.roster.take(),
            done: d.kills > 0 || f.died || f.retreated,
            exp: d.exp.saturating_sub(b.exp),
            adena: d.adena.saturating_sub(b.adena).max(0),
            wins: d.kills,
            cost: prices.consumed(&f.expenses),
        }
    }

    pub(super) fn apply(self, bot: &mut BotState, loot: f64, r: &RateProfile, now: i64) {
        // A lethal release exactly at the boundary can take zero new
        // milliseconds. Close its pending wind-up without inventing a tick.
        if self.ms <= 0 && !(self.done && bot.learning.as_ref().is_some_and(|j| j.pending.ms > 0)) {
            return;
        }
        let mut journal = bot.learning.take().unwrap_or_default();
        let run = &mut journal.pending;
        if run.roster != self.stamp || run.spot != bot.spot_id {
            run.roster = self.stamp;
            run.spot.clone_from(&bot.spot_id);
            run.ms = 0;
            run.cost = 0.;
        }
        run.ms = run.ms.saturating_add(self.ms);
        run.cost += self.cost;
        if self.done && run.ms > 0 {
            journal.finish(bot, self, loot, r, now);
        }
        bot.learning = Some(journal);
    }
}

impl Journal {
    fn finish(&mut self, b: &BotState, s: Slice, loot: f64, r: &RateProfile, at: i64) {
        let now = at as f64;
        let rates = [r.exp, r.adena, r.drop, r.spoil];
        if self
            .context
            .as_ref()
            .is_some_and(|c| !c.matches(b) || c.rates != rates)
        {
            self.context = None;
        }
        let c = self.context.get_or_insert_with(|| Context::new(b, rates));
        let party = s.roster.is_some();
        let key = &c.keys[usize::from(party)];
        let opposite = &c.keys[usize::from(!party)];
        let purchase = b.extra_stats.get("lastBuffServicePurchase");
        let paid = rules::buff_purchase_cost(
            purchase
                .and_then(|p| p.get("at")?.as_f64())
                .unwrap_or_default(),
            purchase
                .and_then(|p| p.get("price")?.as_f64())
                .unwrap_or_default(),
            self.clock.at,
            now,
        );
        let costs = std::mem::take(&mut self.pending.cost) + paid;
        let ms = std::mem::take(&mut self.pending.ms) as f64;
        let clock = &self.clock;
        self.clock = rules::next_clock(
            clock.at,
            clock.cycle_ms,
            clock.on_spot,
            clock.total,
            0.,
            now,
            ms,
            if std::mem::take(&mut self.skip_gap) {
                now
            } else {
                0.
            },
        );
        let result = rules::record_efficiency(
            &self.rows,
            key,
            opposite,
            &b.spot_id,
            ms,
            s.exp as f64,
            s.adena as f64,
            loot,
            costs,
            s.wins as f64,
            s.roster.as_deref(),
            now,
        );
        let mut index = 0;
        self.rows.retain(|_| {
            let keep = result.kept_indices.contains(&index);
            index += 1;
            keep
        });
        if let Some(n) = result.next {
            self.rows.insert(
                0,
                EffRowIn {
                    spot_id: n.spot_id,
                    signature: n.signature,
                    at: n.at,
                    samples: f64::from(n.samples),
                    exp: n.exp,
                    cycle_ms: n.cycle_ms,
                    adena: n.adena,
                    loot: n.loot,
                    costs: n.costs,
                    kills: n.kills,
                    party_roster: n.party_roster,
                },
            );
        }
        let last = self.stay.as_ref();
        self.stay = rules::stay_of(
            party,
            Some(&b.spot_id),
            s.wins as f64,
            s.adena as f64,
            loot,
            costs,
            ms,
            last.and_then(|x| x.spot_id.as_deref()),
            last.map_or(0., |x| x.kills),
            last.map_or(0., |x| x.net),
            last.map_or(0., |x| x.ms),
            last.is_some_and(|x| x.judged),
            last.is_some(),
        );
    }
}

impl BotState {
    pub(super) fn resume_learning(&mut self, r: &RateProfile) {
        if let Some(mut j) = self.learning.take() {
            if !j.rows.is_empty() {
                let c = Context::new(self, [r.exp, r.adena, r.drop, r.spoil]);
                j.rows.retain(|row| c.keys.contains(&row.signature));
                j.context = Some(c);
            }
            self.learning = Some(j);
        }
    }
    pub(in crate::game_server::bots) fn paid_for_buffs(
        &mut self,
        price: i64,
        seller: i64,
        now: i64,
    ) {
        if price > 0 {
            self.extra_stats.insert(
                "lastBuffServicePurchase".into(),
                json!({"price":price,"at":now,"providerId":seller}),
            );
        }
    }
}
