//! The authoritative world commits these transitions. Workers read the
//! starting state, but cannot clear a newer wakeup from another action.
use super::super::trace::Trace;
use super::*;
pub(super) use l2_bot_economy_core::situations::*;
use serde::ser::SerializeMap;

mod experience;
mod fights;
mod outcomes;
mod rebuff;
pub(in crate::game_server::bots) use rebuff::Source as Rebuff;
#[cfg(test)]
mod tests;
mod wallet;

#[derive(Clone, Copy, Debug, Default)]
pub(in crate::game_server::bots) struct Decisions {
    pub(super) mind: Mind,
    seq: u64,
    // Hot actions and committed background rounds use the same edge detector.
    previous_lines: Option<u8>,
    cash: wallet::Watch,
    pub(super) progress: l2_bot_economy_core::progress::Progress,
    buffed: Option<bool>,
    outcomes: outcomes::Outcomes,
}

fn names(mask: u8) -> String {
    let mut text = String::new();
    for (bit, key) in DECISIONS {
        if mask & bit == 0 {
            continue;
        }
        if !text.is_empty() {
            text.push(',');
        }
        text.push_str(key);
    }
    text
}

impl Decisions {
    /// Older native saves used fightsWon to price the income error. Keep
    /// that history once, without replacing a deliberate JS zero.
    pub(super) fn restore_life(stats: &mut serde_json::Map<String, Value>, won: u64) -> Self {
        let legacy = !stats.contains_key("lifelongKills");
        let mut state = Self::restore(stats);
        if legacy {
            state.progress.lifelong_kills = won;
        }
        state
    }
    pub(super) fn restore(stats: &mut serde_json::Map<String, Value>) -> Self {
        let take = |v: Option<Value>| v.and_then(|v| v.as_u64());
        let seq = take(stats.remove("situationSeq")).unwrap_or_default();
        let woken = take(stats.remove("woken"))
            .and_then(|v| u8::try_from(v).ok())
            .unwrap_or(FIRST)
            & ALL;
        let waiting = take(stats.remove("waiting")).unwrap_or_default() as u16 & planes(ALL);
        let offer = stats
            .remove("offerWake")
            .filter(|v| v["seq"] == seq && woken & BUILD != 0)
            .and_then(|v| u32::try_from(v["itemId"].as_u64()?).ok())
            .unwrap_or(0);
        Self {
            mind: Mind {
                woken,
                waiting,
                offer,
            },
            seq,
            outcomes: outcomes::Outcomes::restore(stats.remove("nativeOutcomes")),
            cash: wallet::Watch::restore(stats),
            progress: experience::restore(stats),
            buffed: take(stats.remove("buffed")).map(|n| n != 0),
            previous_lines: take(stats.remove("nativePreviousLines"))
                .filter(|&n| n <= 8)
                .map(|n| n as u8),
        }
    }
    pub(super) fn encode<M: SerializeMap>(&self, m: &mut M) -> Result<(), M::Error> {
        self.outcomes.encode(m)?;
        experience::encode(&self.progress, m)?;
        if let Some(v) = self.buffed {
            m.serialize_entry("buffed", &u8::from(v))?;
        }
        if let Some(lines) = self.previous_lines {
            m.serialize_entry("nativePreviousLines", &lines)?;
        }
        if self.mind.woken != FIRST {
            m.serialize_entry("woken", &self.mind.woken)?;
        }
        if self.mind.waiting != 0 {
            m.serialize_entry("waiting", &self.mind.waiting)?;
        }
        if self.seq != 0 {
            m.serialize_entry("situationSeq", &self.seq)?;
        }
        if self.mind.offer > 0 {
            #[derive(serde::Serialize)]
            #[serde(rename_all = "camelCase")]
            struct Offer {
                seq: u64,
                item_id: u32,
            }
            m.serialize_entry(
                "offerWake",
                &Offer {
                    seq: self.seq,
                    item_id: self.mind.offer,
                },
            )?;
        }
        Ok(())
    }
}

impl BotState {
    pub(in crate::game_server::bots) fn before_stock_debit(
        &mut self,
        expenses: &super::super::loot::Bag,
    ) {
        if self.decisions.previous_lines.is_none()
            && !expenses.edits.is_empty()
            && let Some(plan) = self.provisions.as_ref()
            && expenses
                .edits
                .iter()
                .any(|e| e.amount < 0 && plan.uses(e.self_id))
        {
            self.decisions.previous_lines = plan.lines(self);
        }
    }
    pub(super) fn check_stock(&mut self, t: &mut Trace, now: i64) {
        if let Some(old) = self.decisions.previous_lines
            && let Some(current) = self.provisions.as_ref().and_then(|q| q.lines(self))
        {
            self.decisions.previous_lines = None;
            supply_changes(old, current, |event| self.signal(t, event, now));
        }
    }
    fn thinking(&self) -> Context {
        Context {
            member: self.party_id.is_some(),
            craft: Context::crafts_line(self.class_id),
            earning: self.extra_stats.contains_key("earning"),
            build: self.extra_stats.contains_key("nativePurchase")
                || self.extra_stats.contains_key("wishSections"),
        }
    }
    pub(super) fn at_work(&self) -> Place {
        if self.phase == "hot" {
            Place::body(&self.activity)
        } else {
            Place::of(
                self.phase == "cold",
                &self.activity,
                self.extra_stats.contains_key("tradeMeeting"),
                None,
            )
        }
    }
    fn wake_review(&mut self, change: Change, now: i64) {
        if change.woke & (EARNING | BUILD | GEAR) != 0 {
            self.prompt_review(now);
        }
    }
    pub(super) fn prompt_review(&mut self, now: i64) {
        // Keep the regular admission queue and combat guards. A whole
        // party or town may hear one event, so stagger the next review.
        if !self.dead && self.next_review_ms > now {
            self.next_review_ms = self
                .next_review_ms
                .min(now.saturating_add(500 + (hash64(self.id as u64) % 1500) as i64));
        }
    }
    pub(super) fn signal(&mut self, t: &mut Trace, event: Event, now: i64) {
        self.raise_at(t, event, self.at_work(), 0, now);
    }
    pub(super) fn raise_at(
        &mut self,
        t: &mut Trace,
        event: Event,
        place: Place,
        item: u32,
        now: i64,
    ) {
        if matches!(event, Event::Town | Event::OwnTown) && self.afk_shop.is_some() {
            self.extra_stats.insert("nativeLineVisit".into(), Value::Bool(true));
        }
        // The initial mask already contains BUILD and EARNING. A fresh
        // stock or cash edge still interrupts an outstanding saving delay.
        if matches!(
            event,
            Event::LowShots
                | Event::ShotsOut
                | Event::LowPotions
                | Event::CanBuyFocus
                | Event::CanBuyPotions
                | Event::OutOfMoney
                | Event::BagFull
        ) {
            self.prompt_review(now);
        }
        let change = self
            .decisions
            .mind
            .raise(self.thinking(), event, place, item);
        if !change.changed {
            return;
        }
        self.decisions.seq = self.decisions.seq.saturating_add(1);
        self.wake_review(change, now);
        t.record(self.id, "raise", || {
            let mut row = json!({"name":event.name(),"place":place.name(),
            "woke":names(change.woke),"waits":names(flatten(change.waits))});
            if item > 0 {
                row["itemId"] = item.into();
            }
            row
        });
    }
    pub(super) fn hear_stop(&mut self, t: &mut Trace, place: Place, now: i64) {
        if self.decisions.mind.waiting == 0 {
            return;
        }
        let change = self.decisions.mind.stop(self.thinking(), place);
        if !change.changed {
            return;
        }
        self.wake_review(change, now);
        t.record(
            self.id,
            "stop",
            || json!({"place":place.name(),"woke":names(change.woke)}),
        );
    }
    pub(super) fn decided(
        &mut self,
        t: &mut Trace,
        bit: u8,
        caller: &'static str,
        answer: impl FnOnce(&Self) -> Value,
    ) {
        let woken = self.decisions.mind.decide(self.thinking(), bit) != 0;
        t.record(self.id, "decided", || {
            let mut fields = answer(self);
            fields["decision"] = Value::from(names(bit));
            fields["caller"] = Value::from(caller);
            fields["how"] = Value::from(if woken { "taken" } else { "unwoken" });
            fields
        });
    }
    pub(super) fn reconsider_earning(&self) -> bool {
        self.decisions.mind.woken & EARNING != 0
    }
    pub(super) fn leave_group(&mut self, t: &mut Trace, now: i64) {
        self.extra_stats.remove("nativeClanHelpParty");
        self.extra_stats.remove("partyOutleveled");
        self.decisions.mind.clear(STAY);
        self.signal(t, Event::PartyLeft, now);
        self.risk.forget("party_left");
    }
}

impl BotState {
    pub(in crate::game_server::bots) fn death_event(
        &mut self,
        t: &mut Trace,
        now: i64,
        level: i32,
        killer: impl FnOnce() -> String,
    ) {
        t.record(
            self.id,
            "death",
            || json!({"killer":killer(),"level":level,"spot":self.spot_id}),
        );
        self.signal(t, Event::Died, now);
    }
}
