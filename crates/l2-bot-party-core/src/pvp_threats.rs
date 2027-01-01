//! PvP defense decisions. Only the combat layer can add an attacker.
//! A player's flag, clan and selected target are never evidence of a hit.

pub const MEMORY_MS: u64 = 15_000;
pub const DEFENSE_RADIUS: f64 = 1800.;
pub const MAX_AGGRESSORS: usize = 32;
pub const WAKE_MS: u64 = 750;
const FOCUS_MS: u64 = 2000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Incident {
    pub attacker: i64,
    pub victim: i64,
    pub at: u64,
}

#[derive(Default, Debug)]
pub struct History {
    events: Vec<Incident>,
    wake: Option<u64>,
}

impl History {
    /// Return whether this member needs waking. A coalesced hit still
    /// updates the evidence. Reinsert a repeat at the end as in JS Map.
    pub fn record(&mut self, attacker: i64, victim: i64, at: u64) -> bool {
        if attacker <= 0 || victim <= 0 || attacker == victim {
            return false;
        }
        self.events
            .retain(|e| e.attacker != attacker && at.saturating_sub(e.at) <= MEMORY_MS);
        if self.events.len() == MAX_AGGRESSORS {
            self.events.remove(0);
        }
        self.events.push(Incident {
            attacker,
            victim,
            at,
        });
        if self
            .wake
            .is_some_and(|last| at.saturating_sub(last) < WAKE_MS)
        {
            return false;
        }
        self.wake = Some(at);
        true
    }

    pub fn renew(&mut self, attacker: i64, now: u64) {
        if let Some(e) = self
            .events
            .iter_mut()
            .find(|e| e.attacker == attacker && now.saturating_sub(e.at) <= MEMORY_MS)
        {
            e.at = now;
        }
    }

    pub fn retain(&mut self, now: u64, mut valid: impl FnMut(i64) -> bool) {
        self.events
            .retain(|e| now.saturating_sub(e.at) <= MEMORY_MS && valid(e.attacker))
    }
    pub fn active(&self, now: u64) -> impl Iterator<Item = Incident> + '_ {
        self.events
            .iter()
            .copied()
            .filter(move |e| now.saturating_sub(e.at) <= MEMORY_MS)
    }
    pub fn contains(&self, attacker: i64, now: u64) -> bool {
        self.active(now).any(|e| e.attacker == attacker)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Candidate {
    pub id: i64,
    pub power: f64,
    pub threatens_support: bool,
    pub protected: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Focus {
    target: i64,
    since: u64,
    available: usize,
}
impl Focus {
    pub fn expired(&self, now: u64) -> bool {
        self.target == 0 || now.saturating_sub(self.since) >= FOCUS_MS
    }
    /// BotPvpThreats.focus considers the weakest visible aggressor first.
    /// A current attack on an injured support preempts the shared choice.
    /// A repeat decision does not extend its original two-second hold.
    pub fn choose(
        &mut self,
        candidates: impl IntoIterator<Item = Candidate>,
        now: u64,
    ) -> Option<i64> {
        let mut best = None;
        let mut saves = None;
        let mut still_present = false;
        let mut available = 0;
        for c in candidates {
            if c.protected || c.id <= 0 || !c.power.is_finite() {
                continue;
            }
            available += 1;
            still_present |= c.id == self.target;
            let key = (c.power, c.id);
            if best.is_none_or(|old| key < old) {
                best = Some(key)
            }
            if c.threatens_support && saves.is_none_or(|old| key < old) {
                saves = Some(key)
            }
        }
        let previous = (still_present && available == self.available && !self.expired(now))
            .then_some(self.target);
        let target = saves
            .map(|(_, id)| id)
            .or(previous)
            .or_else(|| best.map(|(_, id)| id));
        if let Some(id) = target {
            if previous != target {
                self.since = now
            }
            self.target = id;
            self.available = available;
        } else {
            *self = Self::default()
        }
        target
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_burst_is_coalesced_but_keeps_the_last_32_actual_attackers() {
        let mut memory = History::default();
        assert!(memory.record(1, 100, 1000));
        assert!(!memory.record(1, 100, 1749));
        assert!(memory.record(2, 100, 1750));
        for i in 3..=32 {
            assert!(!memory.record(i, 100, 1750 + i as u64));
        }
        assert!(!memory.record(1, 101, 1900));
        assert!(!memory.record(33, 100, 2000));
        let attackers = memory.active(2000).collect::<Vec<_>>();
        assert_eq!(attackers.len(), 32);
        assert_eq!(attackers[0].attacker, 3);
        assert_eq!(
            attackers[30],
            Incident {
                attacker: 1,
                victim: 101,
                at: 1900
            }
        );
        assert_eq!(attackers[31].attacker, 33);
        memory.renew(2, 2010);
        assert!(!memory.contains(2, 2010));
        memory.renew(1, 2050);
        memory.retain(17000, |id| id != 33);
        assert_eq!(memory.active(17050).count(), 1);
        memory.renew(1, 17051);
        assert!(!memory.contains(1, 17051));
    }

    #[test]
    fn shared_focus_uses_current_targets_and_does_not_refresh_itself() {
        fn c(id: i64, power: f64) -> Candidate {
            Candidate {
                id,
                power,
                threatens_support: false,
                protected: false,
            }
        }
        let mut f = Focus::default();
        assert_eq!(f.choose([c(3, 1.), c(2, 1.)], 100), Some(2));
        assert_eq!(f.choose([c(3, 1.), c(2, 3.)], 2099), Some(2));
        assert_eq!(f.choose([c(3, 1.), c(2, 3.)], 2100), Some(3));
        let mut danger = c(2, 3.);
        danger.threatens_support = true;
        assert_eq!(f.choose([danger, c(3, 1.)], 2200), Some(2));
        danger.protected = true;
        assert_eq!(f.choose([danger, c(3, 1.)], 2300), Some(3));
        assert_eq!(f.choose([danger], 2400), None);
    }
}
