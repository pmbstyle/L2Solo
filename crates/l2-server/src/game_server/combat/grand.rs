//! GrandBossRuntime. Reactions come from accepted hits and faction calls,
//! including attacks by autonomous actors. All movement, cast releases and
//! aggro effects stay on the owning world thread.
use super::*;
use l2_hot_world_core::EntitySnapshot;
use l2_world_data::spawn::{
    CORE_SELF_ID as CORE, ORFEN_SELF_ID as ORFEN, QUEEN_ANT_SELF_ID as QUEEN,
};
mod casts;
mod movement;

const LARVA: u32 = 12002;
const NURSE: u32 = 12003;
const ROYAL: u32 = 12005;
const RIBA: u32 = 12171;
const HEALER: u32 = 12173;

#[derive(Clone, Copy)]
enum Request {
    Nurse { boss: u32, target: u32 },
    Orfen { boss: u32, attacker: u32 },
    Heal { caster: u32, target: u32 },
    Blow { caster: u32, target: u32 },
    Pull { boss: u32, target: u32 },
    Core { object: u32 },
}

#[derive(Default)]
pub(in crate::game_server) struct Runtime {
    requests: Vec<Request>,
    pending: Vec<casts::Cast>,
    lair: Option<u32>,
    orfen: Option<u32>,
    next_patrol: u64,
    next_queen: u64,
}

fn alive(s: &WorldState, id: u32) -> Option<EntitySnapshot> {
    s.hot_world
        .get_entity(id)
        .filter(|p| p.flags & FLAG_ALIVE != 0 && p.hp > 0.)
}
fn native(s: &WorldState, id: u32, kind: u32) -> Option<EntitySnapshot> {
    let npc = s.npc_world.npcs.get(&id)?;
    if npc.dead || npc.template.self_id != kind {
        return None;
    }
    alive(s, id)
}
fn distance(a: &EntitySnapshot, b: &EntitySnapshot) -> f64 {
    f64::from(a.x - b.x)
        .hypot(f64::from(a.y - b.y))
        .hypot(f64::from(a.z - b.z))
}

pub(super) fn hit(s: &mut WorldState, template: u32, id: u32, attacker: u32, hp: f32, max: f32) {
    let request = match template {
        CORE if hp <= 0. && s.npc_world.raid_objects.contains(&id) => Request::Core { object: id },
        _ if hp <= 0. => return,
        QUEEN | LARVA if s.npc_world.rng.next_f64() < 0.05 => {
            let boss = if template == QUEEN {
                id
            } else {
                let Some(&leader) = s.npc_world.minion_leader_by_npc.get(&id) else {
                    return;
                };
                leader
            };
            Request::Nurse { boss, target: id }
        }
        ORFEN => {
            let owner = s
                .npc_world
                .summons
                .get(&attacker)
                .map_or(attacker, |v| v.owner_char_id as u32);
            Request::Orfen {
                boss: id,
                attacker: owner,
            }
        }
        HEALER if hp < max * 0.5 => Request::Heal {
            caster: id,
            target: id,
        },
        _ => return,
    };
    s.npc_world.grand.requests.push(request);
}

pub(super) fn social(s: &mut WorldState, helper: u32, caller: u32, attacker: u32) -> bool {
    let Some(h) = s.npc_world.npcs.get(&helper) else {
        return false;
    };
    match h.template.self_id {
        HEALER => {
            let Some(c) = s.npc_world.npcs.get(&caller) else {
                return false;
            };
            if c.template.self_id == HEALER
                || !alive(s, caller).is_some_and(|v| v.hp < v.max_hp * 0.5)
            {
                return false;
            }
            let chance = if c.template.self_id == ORFEN {
                0.9
            } else {
                0.1
            };
            if s.npc_world.rng.next_f64() < chance {
                s.npc_world.grand.requests.push(Request::Heal {
                    caster: helper,
                    target: caller,
                });
                return true;
            }
        }
        RIBA if s.npc_world.rng.next_f64() < 0.05 => {
            s.npc_world.grand.requests.push(Request::Blow {
                caster: helper,
                target: attacker,
            });
        }
        _ => {}
    }
    false
}

fn nurse(
    world: &LoadedWorldData,
    s: &mut WorldState,
    boss: u32,
    target: u32,
    now: u64,
    out: &mut Vec<OutboundCmd>,
) {
    if native(s, boss, QUEEN).is_none()
        || (boss != target
            && (native(s, target, LARVA).is_none()
                || s.npc_world.minion_leader_by_npc.get(&target) != Some(&boss)))
    {
        return;
    }
    let nurses = guards(s, boss)
        .filter(|&id| {
            native(s, id, NURSE).is_some()
                && l2_hot_combat_core::can_cast(
                    &super::super::effects::npc_impairments(s, id, now),
                    true,
                )
        })
        .collect::<Vec<_>>();
    if nurses.is_empty() {
        return;
    }
    let idx = ((s.npc_world.rng.next_f64() * nurses.len() as f64) as usize).min(nurses.len() - 1);
    casts::start(
        world,
        s,
        nurses[idx],
        target,
        if boss == target { 4020 } else { 4024 },
        now,
        out,
    );
}

fn guards(s: &WorldState, boss: u32) -> impl Iterator<Item = u32> + '_ {
    s.npc_world
        .minions_by_leader
        .get(&boss)
        .into_iter()
        .flatten()
        .copied()
        .filter(move |id| s.npc_world.minion_leader_by_npc.get(id) == Some(&boss))
}

pub(super) fn tick(
    world: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    s: &mut WorldState,
    now: u64,
    out: &mut Vec<OutboundCmd>,
) {
    if now >= s.npc_world.grand.next_patrol {
        movement::patrol(world, s, now, out);
    }
    if !s.npc_world.grand.pending.is_empty() {
        casts::release(world, store, s, now, out);
    }
    if s.npc_world.grand.requests.is_empty() {
        return;
    }
    // Combat callbacks may emit more requests. Process them next turn.
    let mut requests = std::mem::take(&mut s.npc_world.grand.requests);
    for req in requests.drain(..) {
        match req {
            Request::Nurse { boss, target } => nurse(world, s, boss, target, now, out),
            Request::Orfen { boss, attacker } => {
                let Some(b) = native(s, boss, ORFEN) else {
                    continue;
                };
                if b.hp < b.max_hp * 0.5 && s.npc_world.grand.lair != Some(boss) {
                    if let Some(dest) = world.grand_bosses.orfen_lair {
                        movement::relocate(s, boss, dest, out);
                        s.npc_world.grand.lair = Some(boss);
                    }
                } else if let Some(a) = alive(s, attacker) {
                    let d = distance(&b, &a);
                    if d > 300. && d <= 1000. && s.npc_world.rng.next_f64() < 0.1 {
                        movement::pull(world, store, s, boss, attacker, now, out);
                    }
                }
            }
            Request::Pull { boss, target } => {
                movement::pull(world, store, s, boss, target, now, out)
            }
            Request::Heal { caster, target } => {
                casts::start(world, s, caster, target, 4516, now, out)
            }
            Request::Blow { caster, target } => {
                casts::start(world, s, caster, target, 4067, now, out)
            }
            Request::Core { object } => movement::doors(world, s, object, now, out),
        }
    }
    if s.npc_world.grand.requests.is_empty() {
        s.npc_world.grand.requests = requests;
    }
}

impl Runtime {
    #[inline]
    pub(super) fn casting(&self, id: u32) -> bool {
        self.pending.iter().any(|c| c.caster == id)
    }
}

/// Called on release, never on a rejected cast. The actual caster (including
/// a summon) is pulled. An attack instead identifies the acting player.
pub(in crate::game_server) fn skill_seen(
    world: &LoadedWorldData,
    s: &mut WorldState,
    id: u32,
    skill: u32,
    level: i32,
) {
    let Some(boss) = s.npc_world.grand.orfen else {
        return;
    };
    if !native(s, boss, ORFEN)
        .zip(alive(s, id))
        .is_some_and(|(b, p)| distance(&b, &p) <= 1000.)
    {
        return;
    }
    let Some(def) = world.skill_def(skill) else {
        return;
    };
    let Some(row) = def.resolve_level_def(level) else {
        return;
    };
    let rules = l2_skills_core::skill_rules::resolve_rule(
        skill as i32,
        row.level,
        &def.name,
        row.power,
        f64::from(def.buff),
        def.spell,
        f64::from(def.distance),
    );
    if rules.aggro_points > 0. && s.npc_world.rng.next_f64() < 0.2 {
        s.npc_world
            .grand
            .requests
            .push(Request::Pull { boss, target: id });
    }
}

/// GrandBossRuntime.dropContext. Distance qualifies the main contributor,
/// not the secondary level list. Use current levels where available and
/// recorded levels when a contributor has left the world.
pub(in crate::game_server) fn drop_context(
    s: &WorldState,
    object: u32,
    level: i32,
    last: f64,
) -> (f64, Vec<f64>) {
    let mut main = None::<(f64, u32, f64)>;
    let mut levels = Vec::new();
    let origin = s.hot_world.get_entity(object);
    if let Some(rows) = s.npc_world.npc_damage_contrib.get(&object) {
        for (&id, &(damage, recorded)) in rows {
            let current = s
                .char_to_conn
                .get(&i64::from(id))
                .and_then(|conn| s.sessions.get(conn))
                .and_then(|session| session.actor.as_ref())
                .map(|a| a.level)
                .or_else(|| {
                    super::super::bots::bot_level_and_clan(&s.sim.living, i64::from(id))
                        .map(|v| v.0)
                });
            let lv = current.map(f64::from).unwrap_or(recorded);
            if lv > 0. && lv <= f64::from(level) + 8. {
                levels.push(lv);
            }
            if current.is_some()
                && origin
                    .as_ref()
                    .zip(s.hot_world.get_entity(id))
                    .is_some_and(|(a, b)| distance(a, &b) <= 1600.)
                && main.is_none_or(|(d, prior, _)| damage > d || (damage == d && id < prior))
            {
                main = Some((damage, id, lv));
            }
        }
    }
    (main.map_or(last, |v| v.2), levels)
}

#[cfg(test)]
mod tests;
