//! One paid action per cast. A fight owns its pace even if the hunt is
//! checkpointed while a heal is in flight. A new target starts a new sample.
use super::*;
use crate::game_server::bots::tactics::{
    Restore,
    healing::{Pace, Patient},
};

impl Fighter<'_> {
    fn patient(&self) -> Patient<'_> {
        Patient {
            profile: self.p,
            hp: self.delta.hp,
            max_hp: self.delta.max_hp,
            mp: self.delta.mp,
            max_mp: self.delta.max_mp,
        }
    }

    fn can_heal(&self, at: i64) -> bool {
        self.p.tactics.heals_solo
            && self.delta.hp > 0.
            && self.clock.silenced <= at
            && self.clock.disabled <= at
            && l2_hot_combat_core::can_cast(&self.control(at), true)
    }

    fn wait_for(&self, h: &Restore, at: i64) -> Option<i64> {
        let now = self.absolute(at);
        if h.covered(&self.book().active, now) {
            return None;
        }
        let book = self
            .book()
            .cooldown
            .iter()
            .find(|(i, _)| *i == h.id)
            .map_or(0, |&(_, end)| end.saturating_sub(now) as i64);
        Some((cooldown(&self.clock.reuse, h.id) - at).max(book))
    }

    pub(super) fn self_heal(&self, target: &mut Target, at: i64) -> Option<Restore> {
        if !self.p.tactics.heals_solo {
            return None;
        }
        let Some(start) = target.pace.as_deref() else {
            target.pace = Some(Box::new(Pace::new(at, self.delta.hp, target.hp)));
            return None;
        };
        if !self.can_heal(at) || self.delta.hp >= self.delta.max_hp {
            return None;
        }
        self.patient()
            .fight(*start, at, target.hp, |h| self.wait_for(h, at))
    }

    /// Wait only at a rest boundary. Re-evaluate after the wait because
    /// regeneration, damage or a pending potion can change the answer.
    pub(super) fn recover_before_pull(&mut self, at: i64, rest: bool) -> Option<i64> {
        if self.delta.hp >= self.delta.max_hp || !self.can_heal(at) {
            return None;
        }
        let busy = (self.clock.ready - at).max(0);
        let (h, wait) = self
            .patient()
            .between(rest, |h| Some(self.wait_for(h, at)?.max(busy)))?;
        if wait > 0 {
            return Some(at.saturating_add(wait));
        }
        self.start_heal(h, self.bot.id, at);
        self.delta.fight.between_heals += 1;
        Some(at)
    }

    pub(super) fn start_heal(&mut self, h: Restore, recipient: i64, at: i64) {
        let shot = if h.boost {
            self.delta.fight.expenses.charge_hunt(self.bot, true)
        } else {
            Default::default()
        };
        self.delta.hp -= h.hp_cost;
        self.delta.mp -= h.cost;
        self.clock.ready = at + h.delay(shot);
        set_cooldown(&mut self.clock.reuse, h.id, at + h.reuse);
        self.delta.fight.heals += 1;
        self.delta.fight.skills += 1;
        self.clock.cast = Some(casts::Paid::new(h.id, h.level, recipient, shot));
    }
}
