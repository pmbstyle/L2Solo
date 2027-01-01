//! JS ClanHall/ColdVisit and BotVisit. Recall reaches the entrance, not
//! the manager. Recheck membership and the residence at each service step.
use super::*;
use crate::game_server::{
    bots::{
        buff_service::halls::{self, Hall},
        buffs, revival,
    },
    clan_hall,
};
const WAIT: i64 = 5_000;
const LIMIT: i64 = 180_000;

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
enum Leg {
    Approach,
    Recover,
    Depart,
}

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub(super) struct Visit {
    hall_id: i64,
    expires: i64,
    leg: Leg,
}

impl Visit {
    pub(super) fn rewind(&mut self, shift: i64) {
        self.expires = self.expires.saturating_sub(shift.max(0));
    }

    pub(super) fn waiting(&self) -> bool {
        self.leg != Leg::Approach
    }
    fn pause(mut self, b: &mut BotState, leg: Leg, now: i64) {
        self.leg = leg;
        let duration = if leg == Leg::Recover { WAIT } else { 1000 };
        depart(
            b,
            here(b),
            Some(Seller::Hall { hall: self }),
            Route {
                via: None,
                duration,
            },
            now,
        );
    }

    fn current(&self, b: &BotState, l: &halls::Halls, now: i64) -> Option<Hall> {
        let h = *l.owners.get(&b.clan_id)?;
        (h.zone.hall_id == self.hall_id
            && halls::eligible(b)
            && h.open(now)
            && !b.dead
            && b.hp > 0.)
            .then_some(h)
    }

    pub(super) fn reached(&self, b: &BotState, goal: Point, now: i64, due: i64) -> bool {
        if self.waiting() {
            now >= due
        } else {
            now >= self.expires || close(b, goal)
        }
    }
}

fn close(b: &BotState, at: Point) -> bool {
    distance(b, at).hypot(f64::from(b.loc_z) - f64::from(at.2)) <= 250.
}

fn relocate(b: &mut BotState, at: Point, now: i64) {
    (b.loc_x, b.loc_y, b.loc_z) = at;
    let town = regional_town(at.0.into(), at.1.into(), at.2.into()).town;
    town.name.clone_into(&mut b.town);
    town.name.clone_into(&mut b.current_region);
    aim(b, at, now);
    reset_bot_resolve_window(b, now);
}

pub(super) fn start(b: &mut BotState, h: Hall, now: i64) -> bool {
    let Some((_, manager)) = h.manager else {
        return false;
    };
    let spawn = h.zone.spawn;
    let town = |p: Point| regional_town(p.0.into(), p.1.into(), p.2.into()).town.name;
    let local = distance(b, spawn) <= 7500. && town(here(b)) == town(spawn);
    if !local {
        relocate(b, spawn, now);
    }
    let hall = Visit {
        hall_id: h.zone.hall_id,
        expires: now.saturating_add(LIMIT),
        leg: Leg::Approach,
    };
    let duration =
        ((distance(b, manager) / 120.).ceil() as i64).max(1) * 1000 + if local { 0 } else { 1200 };
    let started = depart(
        b,
        manager,
        Some(Seller::Hall { hall }),
        Route {
            via: None,
            duration,
        },
        now,
    );
    if started {
        b.buffs.declined = true;
    }
    started
}

fn needs_rest(b: &BotState, h: Hall, now: i64) -> bool {
    let (hp, mp) = h.recovery(b, now);
    (hp > 1. && b.hp < b.max_hp * 0.95)
        || (mp > 1. && b.mp < b.max_mp * 0.95 && is_caster_role(&b.role, Some(b.class_id.into())))
}

pub(super) fn arrive(
    world: &LoadedWorldData,
    l: &mut LivingWorld,
    idx: usize,
    v: Visit,
    elapsed: i64,
    now: i64,
) {
    let b = &mut l.bots[idx];
    let current = v.current(b, &l.services.halls, now);
    let Some((h, npc)) = current
        .and_then(|h| {
            let (npc, at) = h.manager?;
            close(b, at).then_some((h, npc))
        })
        .filter(|_| {
            !l.bot_visibility.is_pve_active(b.id) && !l.bot_visibility.is_retaliating(b.id)
        })
    else {
        l.work.hall_cancellations += 1;
        leave_shop(b, now);
        return;
    };
    if now < v.expires && v.leg == Leg::Approach {
        let (total, first) = l.services.halls.grant(b, h, now);
        if let Some((skill, rank)) = first {
            if b.phase == "hot" {
                // JS Services.buffBot uses a single instant visual for the set.
                l.services.npc_cast(b.id, npc, skill, rank);
            }
            buffs::recompute(b, world);
            l.bot_visibility.invalidate_stats(b.id);
            l.work.hall_blessings += total;
        }
        v.pause(
            b,
            if needs_rest(b, h, now) {
                Leg::Recover
            } else {
                Leg::Depart
            },
            now,
        );
        return;
    }
    if v.leg == Leg::Recover
        && let Some(p) = b.profile.as_ref()
    {
        let (hp, mp) = h.recovery(b, now);
        let amount = elapsed.clamp(0, 30_000) as f64 / 1000.
            * l2_stat_core::regen_state_multiplier(true, false);
        b.hp = (b.hp + amount * p.hp_regen * hp).min(b.max_hp);
        b.mp = (b.mp + amount * p.mp_regen * mp).min(b.max_mp);
        l.work.hall_recoveries += 1;
        if now < v.expires && needs_rest(b, h, now) {
            v.pause(b, Leg::Recover, now);
            return;
        }
    }
    let goal = (b.spot_x, b.spot_y, b.spot_z);
    if !b.spot_id.is_empty() && b.spot_id != "pending" && goal != (0, 0, 0) {
        relocate(b, goal, now);
        done(b, now);
    } else {
        // With no held field the next spot selection must originate in
        // town. Never turn a missing destination into a walk to (0,0,0).
        (b.spot_x, b.spot_y, b.spot_z) = here(b);
        done(b, now);
    }
}

impl LivingWorld {
    pub(in crate::game_server::bots::living_world) fn restart_due(
        &mut self,
        world: &LoadedWorldData,
        now: i64,
        cap: u32,
    ) {
        for bot in &mut self.bots {
            if !bot.dead
                || now < bot.respawn_at_ms
                || bot.awaiting_altar_revive()
                || (bot.activity == "siege" && self.siege.group(bot.id).is_some())
            {
                continue;
            }
            if let Some(h) = self.services.halls.owners.get(&bot.clan_id)
                && halls::eligible(bot)
                && bot.errand.is_none()
            {
                let pct =
                    if clan_hall::service_is_active(h.zone.service_due_at, now.div_euclid(1000)) {
                        h.zone.exp_restore_pct as f64
                    } else {
                        0.
                    };
                revival::restart_in_hall(bot, world, now, cap, pct);
                relocate(bot, h.zone.spawn, now);
                self.work.hall_restarts += 1;
                self.bot_visibility.invalidate_stats(bot.id);
                if self.services.halls.destination(bot, now).is_none() {
                    leave_shop(bot, now);
                }
            } else {
                revival::restart(bot, now);
            }
            self.chatter.revived(bot.id);
        }
    }
}

#[cfg(test)]
mod tests;
