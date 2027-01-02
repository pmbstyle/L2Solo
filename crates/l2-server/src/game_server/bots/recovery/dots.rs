//! One period per effect key. Different poisons and bleeds can coexist,
//! reapplying a key resets its timer, and the last HP belongs to a hit.
//! The empty case allocates nothing.
use super::Periodic;
use l2_cold_world_core::hit_rules::dot_tick_damage;
use serde::{Deserialize, Deserializer, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Dot {
    key: Box<str>,
    source: i64,
    pulse: Periodic,
}

#[derive(Clone, Default, Debug, Serialize)]
#[serde(transparent)]
pub(in crate::game_server::bots) struct Dots(Vec<Dot>);

impl<'de> Deserialize<'de> for Dots {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        // The first engine saved just one timer without a source or a key.
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Input {
            Rows(Vec<Dot>),
            Legacy(Periodic),
        }
        let mut out = Self::default();
        match Option::<Input>::deserialize(d)? {
            Some(Input::Rows(rows)) => {
                for r in rows {
                    out.set(&r.key, r.source, r.pulse);
                }
            }
            Some(Input::Legacy(p)) => out.set("", 0, p),
            None => (),
        }
        Ok(out)
    }
}

impl Dots {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn set(&mut self, key: &str, source: i64, pulse: Periodic) {
        if pulse.remaining == 0
            || pulse.amount <= 0.
            || !pulse.amount.is_finite()
            || pulse.interval <= 0
        {
            return;
        }
        if let Some(old) = self.0.iter_mut().find(|e| e.key.as_ref() == key) {
            old.source = source;
            old.pulse = pulse;
        } else {
            self.0.push(Dot {
                key: key.into(),
                source,
                pulse,
            });
        }
    }

    pub fn abnormal_mask(&self) -> u32 {
        self.0.iter().fold(0, |mask, dot| {
            mask | l2_hot_combat_core::abnormal_mask_for_key(&dot.key)
        })
    }

    pub fn next_at(&self) -> Option<i64> {
        self.0.iter().map(|d| d.pulse.at).min()
    }
    pub fn remove(&mut self, key: &str) {
        self.0.retain(|d| d.key.as_ref() != key);
    }
    /// No burst of missed ticks on restart. An expired poison is never
    /// resurrected, even if its saved counter was still positive.
    pub fn resume(&mut self, now: i64) {
        self.0.retain_mut(|d| {
            let p = &mut d.pulse;
            if p.at < now {
                let missed = now.saturating_sub(p.at) / p.interval;
                p.remaining = p.remaining.saturating_sub(missed.min(i64::from(u32::MAX)) as u32);
                p.at = now;
            }
            p.remaining > 0
        });
    }
    pub fn advance(&mut self, hp: &mut f64, to: i64) {
        self.advance_with(hp, to, |_, _| {});
    }

    pub fn advance_with(&mut self, hp: &mut f64, to: i64, mut dealt: impl FnMut(i64, f64)) {
        if self.0.is_empty() {
            return;
        }
        self.0.retain_mut(|d| {
            let amount = dot_tick_damage(*hp, d.pulse.advance(to), false);
            if amount > 0. {
                *hp -= amount;
                dealt(d.source, amount);
            }
            d.pulse.remaining != 0
        });
    }

    pub fn shift(&mut self, offset: i64) {
        for d in &mut self.0 {
            d.pulse.at = d.pulse.at.saturating_add(offset).max(0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dose(at: i64, n: u32) -> Periodic {
        Periodic {
            at,
            interval: 3000,
            remaining: n,
            amount: 10.,
        }
    }

    #[test]
    fn only_same_key_restarts_and_every_checkpoint_preserves_the_next_tick() {
        let mut d = Dots::default();
        let mut hp = 100.;
        d.set("poison", 3, dose(3000, 4));
        d.set("bleed", 9, dose(3100, 4));
        d.advance(&mut hp, 3000);
        assert_eq!(hp, 90.);
        d.set("bleed", 7, dose(6100, 10));
        d.advance(&mut hp, 5000);
        assert_eq!(hp, 90.);
        d.shift(-5000);
        let mut d: Dots = serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
        d.advance(&mut hp, 1000);
        assert_eq!(hp, 80.);
        d.advance(&mut hp, 1100);
        assert_eq!(hp, 70.);
        d.advance(&mut hp, 1100);
        assert_eq!(hp, 70.);
        d.advance(&mut hp, 60_000);
        assert_eq!(hp, 1.);
        assert!(d.is_empty());
    }

    #[test]
    fn a_legacy_timer_cannot_kill_or_revive_and_invalid_timers_expire() {
        let mut d: Dots =
            serde_json::from_value(serde_json::to_value(dose(3000, 3)).unwrap()).unwrap();
        d.set(
            "bad",
            8,
            Periodic {
                interval: 0,
                ..dose(1, u32::MAX)
            },
        );
        let mut hp = 3.;
        d.advance(&mut hp, 3000);
        assert_eq!(hp, 1.);
        hp = 0.;
        d.advance(&mut hp, i64::MAX);
        assert_eq!(hp, 0.);
        assert!(d.is_empty());
    }
}
