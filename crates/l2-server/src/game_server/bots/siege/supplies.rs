//! Two hours of preparation, one new errand per army per review. During
//! staging only flag bearers and engineers may leave for missing reagents.
use super::*;
use assembly::{ASSEMBLE, Army};
use l2_bot_ops_core::bot_roles::{is_caster_role, is_ranged_role};
use l2_bot_party_core::gear_potions::purchase_potion_self_id;
use l2_hot_combat_core::shots::{self, ShotKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::game_server::bots) struct Request {
    pub castle: u32,
    pub start: i64,
    pub clan: i64,
    pub id: u32,
    pub target: i64,
}

impl Army {
    pub(super) fn needs(
        &self,
        b: &BotState,
        member: &assembly::Member,
        critical: bool,
        demands: &mut Vec<Request>,
    ) {
        let Some(p) = b.profile.as_ref() else { return };
        let mut want = |id: u32, count: i64| {
            if id == 0 || count <= 0 {
                return;
            }
            if let Some(r) = demands.iter_mut().find(|r| r.id == id) {
                r.target += count;
            } else {
                demands.push(Request {
                    castle: self.castle,
                    clan: self.clan,
                    start: self.start,
                    id,
                    target: count,
                });
            }
        };
        if self.side == castle::SiegeFaction::Attacker {
            if b.id == self.leader {
                want(2131, 300)
            }
            if member.engineer {
                let attempts = if self.members.iter().filter(|m| m.engineer).count() == 1 {
                    2
                } else {
                    1
                };
                if roster::skill(b, 13).is_some() {
                    want(1459, 300 * attempts);
                    want(2131, 70 * 20 * attempts);
                } else if roster::skill(b, 299).is_some() {
                    want(1460, 120 * attempts);
                    want(2132, 30 * 20 * attempts);
                }
            }
        }
        if critical {
            return;
        }
        want(736, 1);
        let ammo = p.ammo;
        let kind = if is_caster_role(&b.role, Some(i64::from(b.class_id))) {
            ShotKind::Spiritshot
        } else {
            ShotKind::Soulshot
        };
        let free = kind
            .beginner_id()
            .filter(|id| shots::is_compatible(kind, *id, ammo.rank))
            .map_or(0, |id| b.spare(id as u32));
        let actions = if is_ranged_role(&b.role) { 25 } else { 40 };
        let cost = i64::from(shots::weapon_shot_cost(kind, ammo.soul, ammo.spirit));
        want(
            shots::shot_id_for(kind, ammo.rank) as u32,
            cost * actions * 25 - free,
        );
        let potion = purchase_potion_self_id(b.level as f64) as u32;
        let others = [1060, 727, 1061, 1539, 1540]
            .into_iter()
            .filter(|&id| id != potion)
            .map(|id| b.spare(id))
            .sum::<i64>();
        want(potion, 15 - others);
        want(ammo.arrow, 500);
    }
    pub(super) fn supply(&mut self, w: &LoadedWorldData, s: &mut WorldState, now: i64) {
        let left = self.start.saturating_sub(now);
        if left <= 180_000 || self.members.is_empty() || now < self.next_supply {
            return;
        }
        let critical = left <= ASSEMBLE;
        let l = &mut s.sim.living;
        let mut needs = Vec::with_capacity(7);
        for _ in 0..self.members.len() {
            let i = self.supply_cursor % self.members.len();
            self.supply_cursor = (i + 1) % self.members.len();
            let m = &self.members[i];
            if m.deployed
                || (critical
                    && (self.side != castle::SiegeFaction::Attacker
                        || (!m.engineer && m.id != self.leader)))
                || s.char_to_conn.contains_key(&m.id)
                || s.sim.parties.group_for_char(m.id).is_some()
            {
                continue;
            }
            let Some(&idx) = l.by_id.get(&m.id) else {
                continue;
            };
            let b = &l.bots[idx];
            if b.clan_id != self.clan
                || b.phase != "cold"
                || b.dead
                || b.errand.is_some()
                || b.adena <= 0
                || b.karma != 0
                || b.courier.is_some()
                || b.ambition.is_some()
                || b.clan_duty()
                || b.observing_raid.is_some()
                || b.afk_shop.is_some()
                || l.services.booked(b.id)
                || !matches!(b.activity.as_str(), "hunting" | "idle" | "resting")
                || b.party_id.is_some() && l.hunting_party(b.id).is_none()
            {
                continue;
            }
            needs.clear();
            self.needs(b, m, critical, &mut needs);
            if l.prepare_siege(w, idx, &needs, now) {
                self.next_supply = now + 1000;
                return;
            }
        }
        self.next_supply = now + 10_000;
    }
}

impl Director {
    pub(in crate::game_server::bots) fn supply_limit(
        &self,
        b: &BotState,
        cid: u32,
        clan: i64,
        start: i64,
        item: u32,
        now: i64,
    ) -> Option<i64> {
        if clan != b.clan_id || now >= start || b.dead || b.karma > 0 {
            return None;
        }
        let a = self
            .armies
            .iter()
            .find(|a| a.start == start && a.clan == clan && a.castle == cid)?;
        let member = a.members.iter().find(|m| m.id == b.id && !m.deployed)?;
        let mut requests = Vec::with_capacity(7);
        a.needs(b, member, false, &mut requests);
        requests
            .into_iter()
            .find(|r| r.id == item)
            .map(|r| r.target)
    }
}
