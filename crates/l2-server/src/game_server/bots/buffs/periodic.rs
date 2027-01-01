//! Keep the unspent pulses of a timed skill with the recipient across
//! actor activation, death, restarts and a change of party.
use super::*;
use l2_hot_combat_core::effects::PeriodicTick;
use serde::{Deserialize, Serialize};

type Timer = (u32, u64);
type Timers = (Option<Timer>, Option<Timer>);

/// The fifth field was previously just an optional pair of healing timers.
/// A tagged object makes damage unambiguous, including when the source
/// despawns or the final tick has already fired.
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
pub(super) enum Schedule {
    Support(Timers),
    Hostile { npc: bool, ticks: Timers },
}

/// Retain the original four-field encoding for stat buffs.
#[derive(Serialize, Deserialize)]
pub(super) struct SavedEffect(
    pub u32,
    pub i32,
    pub u32,
    pub u64,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub Option<Schedule>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub Option<f64>,
);

impl SavedEffect {
    pub(super) fn new(e: &ActiveEffect, end: u64, credit: Option<f64>, npc: bool) -> Self {
        let timer = |p: PeriodicTick| (p.remaining, p.next_at_ms);
        let timers = if e.kind == EffectKind::Debuff {
            Some(Schedule::Hostile {
                npc,
                ticks: (e.dot.map(timer), e.mana_dot.map(timer)),
            })
        } else if e.hot.is_some() || e.mana_hot.is_some() {
            Some(Schedule::Support((e.hot.map(timer), e.mana_hot.map(timer))))
        } else {
            None
        };
        Self(
            e.id,
            e.level,
            e.source_id,
            end,
            timers,
            credit.filter(|_| e.hot.is_some()),
        )
    }
}

pub(super) fn restore_timers(e: &mut ActiveEffect, timers: Option<Timers>, now: u64, rewind: u64) {
    let (hp, mp) = timers.unwrap_or_default();
    let slots = if e.kind == EffectKind::Debuff {
        [(&mut e.dot, hp), (&mut e.mana_dot, mp)]
    } else {
        [(&mut e.hot, hp), (&mut e.mana_hot, mp)]
    };
    for (slot, saved) in slots {
        let Some((remaining, at)) = saved.filter(|(n, _)| *n > 0) else {
            *slot = None;
            continue;
        };
        if let Some(t) = slot {
            t.remaining = t.remaining.min(remaining);
            t.next_at_ms = at
                .saturating_sub(rewind)
                .clamp(now, now.saturating_add(t.interval_ms));
        }
    }
}

fn advance(slot: &mut Option<PeriodicTick>, now: u64, end: u64) -> f64 {
    let Some(p) = slot
        .as_mut()
        .filter(|p| p.remaining > 0 && p.next_at_ms <= now.min(end))
    else {
        return 0.;
    };
    let (gain, more) = p.fire(now);
    if !more {
        *slot = None;
    }
    gain
}

impl Book {
    pub(super) fn reindex(&mut self) {
        if !self.help_hp.is_empty() {
            self.help_hp.retain(|v| {
                self.active
                    .iter()
                    .any(|e| e.sequence == v.0 && e.hot.is_some())
            });
        }
        self.next_expiry = effects::next_expiry_ms(&self.active);
        // Cache the deadline on effect changes. Searching all effects for
        // all buyers on every market pass dominates crowded field ticks.
        self.covered_until = self
            .active
            .iter()
            .filter(|e| {
                e.kind == l2_hot_combat_core::EffectKind::Buff
                    && !e.toggle
                    && l2_bot_ai_planning_core::clan_quest_buffs::is_buff_rebuffable(
                        Some(&e.key),
                        None,
                        None,
                    )
            })
            .filter_map(|e| e.expires_at_ms)
            .max()
            .unwrap_or(0);
        if self.covered_until != 0 {
            self.declined = false;
        }
        self.next_pulse = self
            .active
            .iter()
            .flat_map(|e| [e.hot, e.mana_hot, e.dot, e.mana_dot])
            .flatten()
            .map(|p| p.next_at_ms)
            .min()
            .unwrap_or_default();
        self.index_harm();
    }
    pub fn has_pulses(&self) -> bool {
        self.next_pulse != 0
    }

    /// The effects service fires the last interval before expiry. No catch-up
    /// burst after a pause. Never apply a channel beyond its own deadline.
    #[cfg(test)]
    pub fn pulse(&mut self, now: u64) -> (f64, f64) {
        let (hp, mp, _) = self.pulse_for(now, 0, 0., f64::INFINITY, false);
        (hp, mp)
    }

    pub fn pulse_for(
        &mut self,
        now: u64,
        id: i64,
        before: f64,
        max: f64,
        combat: bool,
    ) -> (f64, f64, Vec<u32>) {
        let mut helped = Vec::new();
        if self.next_pulse == 0 || now < self.next_pulse {
            return (0., 0., helped);
        }
        let (mut hp, mut mp) = (0., 0.);
        if let Some(h) = &mut self.harm {
            let mut value = before;
            h.carried
                .dot
                .advance(&mut value, now.min(i64::MAX as u64) as i64);
            hp = value - before;
        }
        for e in &mut self.active {
            let end = e.expires_at_ms.unwrap_or(u64::MAX);
            if e.kind == EffectKind::Debuff {
                let loss = advance(&mut e.dot, now, end);
                hp -= l2_cold_world_core::hit_rules::dot_tick_damage(before + hp, loss, false);
                mp -= advance(&mut e.mana_dot, now, end);
                continue;
            }
            let remaining = before + hp;
            let due = e
                .hot
                .is_some_and(|p| p.remaining > 0 && p.next_at_ms <= now.min(end));
            let gain = advance(&mut e.hot, now, end).min((max - remaining).max(0.));
            hp += gain;
            mp += advance(&mut e.mana_hot, now, end);
            if !due || e.source_id == 0 || i64::from(e.source_id) == id {
                continue;
            }
            let i = self.help_hp.iter().position(|v| v.0 == e.sequence);
            if !combat || gain <= 0. || remaining <= 0. || remaining >= max * 0.4 {
                if let Some(i) = i {
                    self.help_hp.swap_remove(i);
                }
                continue;
            }
            let contributed = gain + i.map_or(0., |i| self.help_hp.swap_remove(i).1);
            if contributed >= max * 0.05 {
                helped.push(e.source_id);
            } else if e.hot.is_some() {
                self.help_hp.push((e.sequence, contributed));
            }
        }
        self.reindex();
        (hp, mp, helped)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game_server::teleport::tests::setup_runtime;

    #[test]
    fn only_actual_healing_during_combat_accumulates_across_a_checkpoint() {
        let (_dir, runtime) = setup_runtime();
        let w = &runtime.world_data;
        let mut book = Book::default();
        let rule = resolve_rule(1229, 1, "Chant of Life", 12., 15000., true, 1000.);
        let mut e =
            effects::landed_effect_from_rule(w, 1229, 1, "Chant of Life", 15000., &rule, 5000)
                .unwrap();
        e.source_id = 321;
        assert!(book.receive(e, 5000));
        assert_eq!(book.pulse_for(6000, 7, 30., 400., true), (12., 0., vec![]));
        assert_eq!(book.pulse_for(6000, 7, 42., 400., true), (0., 0., vec![]));
        let save = book.snapshot(6100).unwrap();
        let mut restored = Book::restore(w, Some(&save), 6300, 0);
        assert_eq!(
            restored.pulse_for(7000, 7, 42., 400., true),
            (12., 0., vec![321])
        );
        assert_eq!(
            restored.pulse_for(8000, 7, 54., 400., true),
            (12., 0., vec![])
        );
        assert_eq!(
            restored.pulse_for(9000, 7, 66., 400., false),
            (12., 0., vec![])
        );
        assert_eq!(
            restored.pulse_for(10000, 7, 78., 400., true),
            (12., 0., vec![])
        );
        assert_eq!(
            restored.pulse_for(11000, 7, 160., 400., true),
            (12., 0., vec![])
        );
        assert_eq!(
            restored.pulse_for(12000, 7, 398., 400., true),
            (2., 0., vec![])
        );
        assert_eq!(
            restored.pulse_for(13000, 321, 30., 100., true),
            (12., 0., vec![])
        );
        assert!(restored.help_hp.is_empty());
    }

    #[test]
    fn chant_survives_checkpoint_without_replaying_paid_ticks_or_catching_up() {
        let (_dir, runtime) = setup_runtime();
        let w = &runtime.world_data;
        let mut book = Book::default();
        let rule = resolve_rule(1229, 1, "Chant of Life", 12., 15000., true, 1000.);
        let mut e =
            effects::landed_effect_from_rule(w, 1229, 1, "Chant of Life", 15000., &rule, 5000)
                .unwrap();
        e.source_id = 321;
        assert!(book.receive(e, 5000));
        assert_eq!(book.pulse(5999), (0., 0.));
        assert_eq!(book.pulse(6000), (12., 0.));
        assert_eq!(book.pulse(6000), (0., 0.));
        assert_eq!(book.pulse(9000), (12., 0.));
        let save = book.snapshot(9100).unwrap();
        let mut earlier = Book::restore(w, Some(&save), 1100, 8000);
        assert_eq!(earlier.active[0].expires_at_ms, Some(12000));
        assert_eq!(earlier.pulse(1999), (0., 0.));
        assert_eq!(earlier.pulse(2000), (12., 0.));
        let mut book = Book::restore(w, Some(&save), 9900, 0);
        let e = &book.active[0];
        assert_eq!(
            (e.id, e.level, e.source_id, e.hot.unwrap().remaining),
            (1229, 1, 321, 13)
        );
        assert_eq!(book.pulse(9999), (0., 0.));
        assert_eq!(book.pulse(10000), (12., 0.));
        let mut dead = book.clone();
        dead.on_death(10500);
        assert_eq!(dead.pulse(11000), (0., 0.));
        for i in 11..=20 {
            assert_eq!(book.pulse(i * 1000), (12., 0.));
        }
        assert_eq!(book.pulse(21000), (0., 0.));
        assert!(book.expire(21000));
        assert!(Book::restore(w, Some(&save), 21000, 0).active.is_empty());
        let legacy = serde_json::json!([[[1068, 2, 321, 50000]], [[28, 30000]]]);
        let b = Book::restore(w, Some(&legacy), 10000, 0);
        assert_eq!(b.active.len(), 1);
        assert!(!b.has_pulses() && !b.available(28, 20000));
        assert_eq!(b.snapshot(10000).unwrap(), legacy);
        let earlier = Book::restore(w, Some(&legacy), 1000, 9000);
        assert!(!earlier.available(28, 20999));
        assert!(earlier.available(28, 21000));
    }
}
