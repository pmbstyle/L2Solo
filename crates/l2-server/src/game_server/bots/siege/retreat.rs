//! Preserve a failed assault long enough for a genuine rescue. Losing a
//! fight in the courtyard is not itself a reason to delete a registration.
use super::*;
use assembly::Army;
use castle::{SiegeFaction, transport::field};
use l2_siege_core::attack_plan::overwhelmed;

#[derive(Default)]
pub(super) struct Watch {
    seen: Option<i64>,
    overwhelmed_at: Option<i64>,
    retry: i64,
}

impl Army {
    pub fn withdraw_if_lost(
        &mut self,
        s: &mut WorldState,
        store: &Mutex<WorldStore>,
        now: i64,
    ) -> bool {
        if self.side != SiegeFaction::Attacker || now < self.start || now < self.watch.retry {
            return false;
        }
        let rt = &s.npc_world.siege_runtime;
        let Some(c) = s
            .sim
            .sieges
            .iter_mut()
            .find(|c| c.id == self.castle && c.active)
        else {
            return false;
        };
        let l = &s.sim.living;
        let mut leader_deadline = 0;
        let mut outside = 0;
        let observed = self.watch.seen.get_or_insert(now);
        for m in &self.members {
            let bot = l.by_id.get(&m.id).map(|&i| &l.bots[i]).filter(|b| {
                m.deployed
                    && b.activity == "siege"
                    && b.clan_id == self.clan
                    && !s.char_to_conn.contains_key(&b.id)
            });
            if bot.is_some_and(|b| field(self.castle, fight::location(b))) {
                if m.id == self.leader {
                    *observed = now
                }
            } else {
                outside += 1;
                if m.id == self.leader
                    && !m.gathered
                    && bot.is_some()
                    && let Some(t) = m.journey.started
                {
                    leader_deadline = t.saturating_add(travel::LIMIT + 60_000);
                }
            }
        }
        let hq = rt.hqs.get(&(self.castle, self.clan));
        let flag_hp = hq.map(|h| if h.alive { 1. } else { 0. });
        if !overwhelmed(self.members.len(), outside, flag_hp) {
            self.watch.overwhelmed_at = None;
        }
        let reason = if self.breach.withdraw {
            "siege engine stalled without another approach"
        } else if hq.is_none() && now >= observed.saturating_add(600_000).max(leader_deadline) {
            "commander absent"
        } else if overwhelmed(self.members.len(), outside, flag_hp)
            && now - *self.watch.overwhelmed_at.get_or_insert(now) >= 60_000
        {
            "headquarters lost and army dispersed"
        } else {
            return false;
        };
        let former: Vec<_> = rt
            .former_owners
            .get(&self.castle)
            .into_iter()
            .flatten()
            .copied()
            .filter(|&id| id != self.clan)
            .collect();
        // The file may be in use by the checkpoint worker. Leave the
        // formation and observers intact until the transaction has committed.
        let Ok(mut db) = store.try_lock() else {
            return false;
        };
        let Some(clan) = l.clans.iter().find(|cl| cl.id == self.clan) else {
            return false;
        };
        if !enlist::authority(clan)
            .siege_mandate(&db, &clan.members)
            .unwrap_or(false)
        {
            return false;
        }
        let result = db.save_castle_ownership_with_reg_atomic(
            self.castle.into(),
            c.owner_clan_id.unwrap_or(0),
            &former,
            rt.original_owners.get(&self.castle).copied(),
            rt.battle_ends_at.get(&self.castle).copied(),
            false,
            Some(self.clan),
        );
        drop(db);
        if let Err(e) = result {
            self.watch.retry = now + 10_000;
            eprintln!(
                "l2-server: clan {} could not withdraw from siege {}: {e}",
                self.clan, self.castle
            );
            return false;
        }
        c.registrations.retain(|r| r.0 != self.clan);
        let rt = &mut s.npc_world.siege_runtime;
        rt.former_owners.insert(self.castle, former);
        // Only absent and destroyed flags can get here. Their runtime
        // object was already removed by on_siege_npc_killed.
        rt.hqs.remove(&(self.castle, self.clan));
        s.sim.living.push_event(
            "siege",
            format!(
                "Clan {} withdrew from {} ({reason})",
                self.clan,
                castle::castle_name(self.castle)
            ),
            now,
            5,
        );
        true
    }
}
