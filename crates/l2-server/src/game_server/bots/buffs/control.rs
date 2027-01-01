//! Timed restrictions are shared with player effects. Allocate extra state
//! only for an actor with a restriction, incoming debuff or unfinished pull.
//! The common attack and movement checks never traverse a buff list.
use super::*;
use crate::game_server::bots::recovery::Dots;
use l2_hot_combat_core::EffectImpairments;
use serde::{Deserialize, Serialize};

/// A background enemy has no persistent C4 object. Carry just the remaining
/// clocks when its victim becomes visible or leaves the encounter. These
/// deadlines are absolute until the next import into a relative fight clock.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(in crate::game_server::bots) struct Carry {
    pub disabled: i64,
    pub rooted: i64,
    pub silenced: i64,
    pub dot: Dots,
}

impl Carry {
    fn pending(&self, now: i64) -> bool {
        self.disabled > now || self.rooted > now || self.silenced > now || !self.dot.is_empty()
    }

    pub fn shift(&mut self, offset: i64) {
        for t in [&mut self.disabled, &mut self.rooted, &mut self.silenced] {
            if *t > 0 {
                *t = t.saturating_add(offset).max(0);
            }
        }
        self.dot.shift(offset);
    }
}

#[derive(Default, Clone, Debug)]
pub(super) struct Harm {
    pub(super) carried: Carry,
    impaired: EffectImpairments,
    mask: u32,
    sleeping: bool,
    // Key by application, since an NPC and a character can cast different
    // definitions of the same ID. Object IDs may be reused after a restart.
    npc: Vec<u64>,
}

fn sleep(e: &ActiveEffect) -> bool {
    e.kind == EffectKind::Debuff && (e.key == "sleep" || e.category == "sleep")
}

impl Book {
    pub fn control(&self, now: u64) -> EffectImpairments {
        let Some(h) = &self.harm else {
            return EffectImpairments::default();
        };
        let mut flags = if self.next_expiry.is_some_and(|t| t <= now) {
            effects::compute_impairments(&self.active, now)
        } else {
            h.impaired
        };
        let now = now.min(i64::MAX as u64) as i64;
        flags.disabled |= h.carried.disabled > now;
        flags.rooted |= h.carried.rooted > now;
        flags.silenced |= h.carried.silenced > now;
        flags
    }

    pub fn mask(&self, now: u64) -> u32 {
        use l2_hot_combat_core::abnormal_mask_for_key;
        let Some(h) = &self.harm else {
            return 0;
        };
        let mut mask = if self.next_expiry.is_some_and(|t| t <= now) {
            effects::compute_abnormal_mask(&self.active, now)
        } else {
            h.mask
        };
        let now = now.min(i64::MAX as u64) as i64;
        let c = &h.carried;
        for (until, key) in [
            (c.disabled, "stun"),
            (c.silenced, "silence"),
            (c.rooted, "root"),
        ] {
            if until > now {
                mask |= abnormal_mask_for_key(key);
            }
        }
        mask | c.dot.abnormal_mask()
    }

    pub fn can_move(&self, now: u64) -> bool {
        self.harm.is_none() || l2_hot_combat_core::can_move(&self.control(now))
    }

    pub fn can_attack(&self, now: u64) -> bool {
        self.harm.is_none() || l2_hot_combat_core::can_attack(&self.control(now))
    }

    pub fn can_cast(&self, now: u64, magic: bool) -> bool {
        self.harm.is_none() || l2_hot_combat_core::can_cast(&self.control(now), magic)
    }

    pub fn sleeping(&self) -> bool {
        self.harm.as_ref().is_some_and(|h| h.sleeping)
    }

    /// A background job can skip straight to the release deadline. Ignore
    /// unrelated long buffs when a short stun or root ends first.
    pub fn blocked_until(&self, now: u64, movement: bool) -> u64 {
        let Some(h) = &self.harm else { return now };
        let allowed = if movement {
            l2_hot_combat_core::can_move
        } else {
            l2_hot_combat_core::can_attack
        };
        if allowed(&self.control(now)) {
            return now;
        }
        let mut end = now.max(h.carried.disabled.max(0) as u64);
        if movement {
            end = end.max(h.carried.rooted.max(0) as u64);
        }
        for e in &self.active {
            if let Some(t) = e.expires_at_ms
                && t > end
                && !allowed(&effects::compute_impairments(std::slice::from_ref(e), now))
            {
                end = t;
            }
        }
        end
    }

    pub fn wake(&mut self) -> bool {
        if !self.sleeping() {
            return false;
        }
        let n = self.active.len();
        self.active.retain(|e| !sleep(e));
        self.reindex();
        self.active.len() != n
    }

    pub(super) fn from_npc(&self, entry: &ActiveEffect) -> bool {
        self.harm
            .as_deref()
            .is_some_and(|h| h.npc.contains(&entry.sequence))
    }

    pub fn receive_harm(&mut self, e: ActiveEffect, npc: bool, now: u64) -> bool {
        self.apply_harm(e, npc, now).is_some()
    }

    /// Some reports successful application and whether any numeric stats
    /// changed. A stacked DoT usually needs neither a new profile nor a
    /// vitals packet until it actually ticks.
    pub fn apply_harm(&mut self, mut e: ActiveEffect, npc: bool, now: u64) -> Option<bool> {
        if e.kind != EffectKind::Debuff
            || e.toggle
            || e.expires_at_ms.is_none_or(|t| t <= now)
            || e.hot.is_some()
            || e.mana_hot.is_some()
        {
            return None;
        }
        e.sequence = 0;
        let added_stats = e.has_stats();
        let removed = effects::apply_to_store(&mut self.active, &mut self.sequence, e, now);
        let applied = removed.and_then(|removed| {
            let last = self.active.last().filter(|e| e.sequence == self.sequence)?;
            let h = self.harm.get_or_insert_with(Default::default);
            if npc {
                h.npc.push(self.sequence);
            }
            if last.dot.is_some() {
                h.carried.dot.remove(&last.key);
            }
            Some(added_stats || removed.iter().any(ActiveEffect::has_stats))
        });
        self.reindex();
        applied
    }

    pub(super) fn index_harm(&mut self) {
        let impaired = effects::compute_impairments(&self.active, 0);
        if impaired == EffectImpairments::default()
            && !self.active.iter().any(|e| e.kind == EffectKind::Debuff)
            && self.harm.as_deref().is_none_or(|h| !h.carried.pending(0))
        {
            self.harm = None;
            return;
        }
        let h = self.harm.get_or_insert_with(Default::default);
        h.impaired = impaired;
        h.mask = effects::compute_abnormal_mask(&self.active, 0);
        h.sleeping = self.active.iter().any(sleep);
        h.npc
            .retain(|&seq| self.active.iter().any(|e| e.sequence == seq));
        if let Some(at) = h.carried.dot.next_at() {
            let at = at.max(1) as u64;
            if self.next_pulse == 0 || at < self.next_pulse {
                self.next_pulse = at;
            }
        }
    }

    pub fn carry(&mut self, mut carried: Carry, origin: i64) {
        if !carried.pending(0) {
            return;
        }
        carried.shift(origin);
        self.harm.get_or_insert_with(Default::default).carried = carried;
        self.reindex();
    }

    pub fn carried(&self, now: i64) -> Option<&Carry> {
        self.harm
            .as_ref()
            .map(|h| &h.carried)
            .filter(|c| c.pending(now))
    }

    pub fn take_carried(&mut self, origin: i64) -> Option<Carry> {
        let mut c = std::mem::take(&mut self.harm.as_mut()?.carried);
        self.reindex();
        c.shift(origin.saturating_neg());
        c.pending(0).then_some(c)
    }

    pub(super) fn restore_carry(&mut self, mut c: Carry, now: u64, rewind: u64) {
        c.shift(-(rewind.min(i64::MAX as u64) as i64));
        let now = now.min(i64::MAX as u64) as i64;
        c.dot.resume(now);
        if c.pending(now) {
            self.harm.get_or_insert_with(Default::default).carried = c;
            self.reindex();
        }
    }
}

#[cfg(test)]
mod tests;
