//! Situational class skills from PartyClassTactics.selfAction. PvP and
//! hunting use the same learned rank, cast clock and effect book.
use super::*;
use crate::game_server::bots::{bot_visibility::threats, buffs::Buff, living_world::BotState};
use l2_bot_party_core::hot_tactics_pvp::tactics_self_action_candidates;

#[derive(Clone, Copy)]
struct Fight {
    active: u32,
    raid: bool,
    anchored: bool,
}

fn ready(b: &BotState, s: &EntitySnapshot) -> bool {
    s.hp > 0.
        && s.hp < s.max_hp * 0.85
        && b.profile.as_ref().is_some_and(|p| p.tactics.class_stance)
}

pub(in crate::game_server::bots::hot_bot_combat) fn pvp(
    w: &LoadedWorldData,
    db: &Arc<Mutex<WorldStore>>,
    s: &mut WorldState,
    i: usize,
    now: u64,
    out: &mut Vec<OutboundCmd>,
) -> bool {
    let b = &s.sim.living.bots[i];
    if !b.profile.as_ref().is_some_and(|p| p.tactics.class_stance) {
        return false;
    }
    let Some(me) = member(s, b.id, b.id) else {
        return false;
    };
    if !ready(b, &me) {
        return false;
    }
    let active = threats::pressure(s, b.id, now);
    active > 0
        && cast(
            w,
            db,
            s,
            i,
            me,
            Fight {
                active,
                raid: false,
                anchored: true,
            },
            now,
            out,
        )
}

// Only two pressure levels affect the choice. Visit the local grid only
// when the low-HP branch can change the skill. Don't count idle neighbours
// or monsters engaged by a different party.
fn multiple(s: &mut WorldState, me: &EntitySnapshot, primary: u32) -> bool {
    let id = i64::from(me.entity_id);
    s.aoi_scratch_ids.clear();
    s.aoi_grid
        .query_radius_into(me.x.into(), me.y.into(), 900., &mut s.aoi_scratch_ids);
    s.aoi_scratch_ids.iter().copied().any(|other| {
        if other == primary {
            return false;
        }
        let Some(combat) = s
            .npc_world
            .npcs
            .get(&other)
            .filter(|m| !m.dead)
            .and_then(|m| m.combat)
        else {
            return false;
        };
        may_assist(s, id, combat.target_id.into())
            && s.hot_world.get_entity(other).is_some_and(|t| {
                t.flags & FLAG_ALIVE != 0
                    && (me.x - t.x).hypot(me.y - t.y).hypot(me.z - t.z) <= 900.
            })
    })
}

#[allow(clippy::too_many_arguments)]
pub(in crate::game_server::bots::hot_bot_combat) fn pve(
    w: &LoadedWorldData,
    db: &Arc<Mutex<WorldStore>>,
    s: &mut WorldState,
    i: usize,
    me: &EntitySnapshot,
    target: &EntitySnapshot,
    raid: bool,
    in_reach: bool,
    now: u64,
    out: &mut Vec<OutboundCmd>,
) -> bool {
    let b = &s.sim.living.bots[i];
    if !ready(b, me) || target.hp <= 0. || target.flags & FLAG_ALIVE == 0 || b.courier.is_some() {
        return false;
    }
    let tank = b.role == "tank";
    let can_lock = me.hp < me.max_hp * 0.45 && b.buffs.available(110, now) && (tank || raid);
    let pressure = if tank {
        !raid && in_reach && can_lock
    } else {
        me.hp <= me.max_hp * 0.30
            && (b.buffs.available(139, now) || b.buffs.available(176, now))
            && !b.buffs.active.iter().any(|a| {
                a.stack_family.as_deref() == Some("OrcBuff")
                    && a.expires_at_ms.is_none_or(|t| t > now)
            })
    };
    let active = if pressure && multiple(s, me, target.entity_id) {
        2
    } else {
        1
    };
    // UD blocks movement. A raid alone qualifies, but the tank has to be
    // in weapon range with an unobstructed hit first.
    let anchored = in_reach
        && (!can_lock
            || (!raid && active < 2)
            || s.geodata.has_line_of_sight(point(me), point(target)));
    cast(
        w,
        db,
        s,
        i,
        *me,
        Fight {
            active,
            raid,
            anchored,
        },
        now,
        out,
    )
}

enum Action {
    Roar(Restore),
    Stance(Buff, f64),
}

fn choose(s: &WorldState, i: usize, me: &EntitySnapshot, fight: Fight, now: u64) -> Option<Action> {
    let l = &s.sim.living;
    let b = &l.bots[i];
    let plan = &b.profile.as_ref()?.tactics;
    let has_ud = plan.buffs.iter().any(|a| a.template.id == 110);
    for c in tactics_self_action_candidates(
        &b.role,
        b.class_id as f64,
        me.hp.into(),
        me.max_hp.into(),
        fight.active,
        fight.raid,
        has_ud,
        fight.anchored,
    ) {
        let Some(spell) = plan
            .buffs
            .iter()
            .find(|a| a.self_only && a.template.id == c.skill_id)
        else {
            continue;
        };
        if !b.buffs.available(c.skill_id, now)
            || !b.buffs.can_cast(now, spell.magic)
            || l.bot_visibility.orders.preference(b.id, b.id, c.skill_id) == Some(false)
            || l.bot_visibility
                .orders
                .overlay(b.id)
                .is_some_and(|p| p.excluded.contains(&spell.template.key))
            || b.buffs.active.iter().any(|a| {
                let t = &spell.template;
                a.expires_at_ms.is_none_or(|t| t > now)
                    && (a.id == t.id
                        || a.key == t.key
                        || (a.stack_family.is_some()
                            && a.stack_family == t.stack_family
                            && (t.stack_family.as_deref() == Some("OrcBuff")
                                || a.stack_order >= t.stack_order)))
            })
        {
            continue;
        }
        let cost = spell.cost_for(b);
        if (me.mp as f64 - cost) / (me.max_mp as f64).max(1.) < c.reserve_ratio {
            continue;
        }
        if c.skill_id == 121 {
            // One cast for both halves of Battle Roar, including its HP gain.
            let Some(mut heal) = plan.restores.iter().copied().find(|h| h.id == 121) else {
                continue;
            };
            heal.cost = cost;
            return Some(Action::Roar(heal));
        }
        return Some(Action::Stance(spell.clone(), cost));
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn cast(
    w: &LoadedWorldData,
    db: &Arc<Mutex<WorldStore>>,
    s: &mut WorldState,
    i: usize,
    me: EntitySnapshot,
    fight: Fight,
    now: u64,
    out: &mut Vec<OutboundCmd>,
) -> bool {
    match choose(s, i, &me, fight, now) {
        Some(Action::Roar(spell)) => cast_heal(w, db, s, i, me.entity_id.into(), spell, now, out),
        Some(Action::Stance(spell, cost)) => buffs::stance(w, db, s, i, spell, cost, me, now, out),
        None => false,
    }
}

#[cfg(test)]
mod tests;
