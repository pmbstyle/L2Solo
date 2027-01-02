//! A siege skirmish shares the paid PvP loop. Only the director may
//! initiate a fight against another bot. A pending launch stays bound
//! to the original character, even when the next order changes.
use super::*;
use crate::game_server::{siege as castle, toggle_skills};

impl BotVisibility {
    pub(in crate::game_server::bots) fn skirmish(
        &mut self,
        id: i64,
        target: Option<i64>,
        now: i64,
    ) {
        let Some(enemy) = target else {
            if let Some(entry) = self.retaliation.get(&id)
                && entry.siege
                && entry.pending.is_none()
            {
                let due = entry.next_action_ms;
                self.retaliation.remove(&id);
                let p = self.pve.entry(id).or_default();
                p.next_action_ms = p.next_action_ms.max(due);
            }
            return;
        };
        let p = self.pve.get(&id);
        if p.is_some_and(|p| p.casting()) {
            return;
        }
        let due = p.map_or(0, |p| p.next_action_ms);
        let now = now.max(0) as u64;
        let r = self
            .retaliation
            .entry(id)
            .or_insert_with(|| BotRetaliation {
                attacker_char_id: enemy,
                next_action_ms: due.max(now.saturating_add(BOT_RETALIATE_DELAY_MS)),
                expires_at_ms: now.saturating_add(BOT_RETALIATE_IDLE_MS),
                pending: None,
                siege: true,
            });
        if !r.siege {
            return;
        }
        r.attacker_char_id = enemy;
        r.expires_at_ms = now.saturating_add(BOT_RETALIATE_IDLE_MS)
    }

    pub(in crate::game_server::bots) fn end_siege(&mut self, id: i64) {
        if self.retaliation.get(&id).is_some_and(|r| r.siege) {
            self.retaliation.remove(&id);
        }
    }

    pub(in crate::game_server::bots) fn focus(&self, id: i64) -> Option<i64> {
        self.retaliation.get(&id).map(|r| r.attacker_char_id)
    }
}

pub(super) fn target(s: &WorldState, from: i64, to: i64, siege: bool) -> Option<&PlayerActorView> {
    let v = &s.sim.living.bot_visibility;
    let view = if let Some(conn) = s.char_to_conn.get(&to) {
        let session = s.sessions.get(conn)?;
        if session.phase != ConnPhase::InWorld
            || !session.known_bots.contains(&from)
            || (siege && toggle_skills::is_fake_dead(session))
        {
            return None;
        }
        session.actor.as_ref()?
    } else if siege && v.tracked.contains_key(&to) {
        &v.views.get(&to)?.view
    } else {
        return None;
    };
    if view.char_id != to {
        return None;
    }
    if siege {
        let l = &s.sim.living;
        let bot = l.bots.get(*l.by_id.get(&from)?)?;
        if bot.activity != "siege" || !s.sim.config.sieges.bot_sieges {
            return None;
        }
        let a = s.hot_world.get_entity(from as u32)?;
        let b = s.hot_world.get_entity(to as u32)?;
        let target_clan = if s.char_to_conn.contains_key(&to) {
            view.clan_id
        } else {
            let b = &l.bots[*l.by_id.get(&to)?];
            if b.dead || b.activity != "siege" {
                return None;
            }
            b.clan_id
        };
        if !castle::siege_enemies(
            s,
            bot.clan_id,
            a.x.into(),
            a.y.into(),
            a.z.into(),
            target_clan,
            b.x.into(),
            b.y.into(),
            b.z.into(),
        ) {
            return None;
        }
    }
    Some(view)
}
