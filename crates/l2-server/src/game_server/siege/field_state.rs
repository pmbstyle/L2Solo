//! Resume a contested battlefield by catalog ID. Object IDs, targets, casts
//! and aggro belong to a single process and are always rebuilt.
//!
//! Capture on the structure tick, never on a hit. Skip unchanged snapshots
//! and retry after writer contention. A clean shutdown also flushes the
//! latest damage between structure ticks.
use super::*;
use crate::persistence::bot_clans::{
    battle::{Battle, Flag, Position},
    castle::SiegeWindow,
};

mod restore;
pub(super) use restore::{castle, guards};
#[cfg(test)]
mod tests;

#[derive(Default)]
pub(in crate::game_server) struct Journal {
    entries: HashMap<u32, Entry>,
}
struct Entry {
    window: SiegeWindow,
    last: Battle,
    restore: bool,
    restore_guards: bool,
    next_ms: u64,
}

fn identity(c: &CastleState) -> SiegeWindow {
    SiegeWindow {
        castle: c.id,
        owner: c.owner_clan_id.unwrap_or(0),
        starts_at: c.starts_at,
        ends_at: c.ends_at,
    }
}

impl Journal {
    pub(super) fn start(&mut self, window: SiegeWindow, field: Option<Battle>) {
        if self
            .entries
            .get(&window.castle)
            .is_some_and(|old| old.window == window)
        {
            return;
        }
        let restore_guards = field
            .as_ref()
            .is_some_and(|b| !b.dead_guards.is_empty() || !b.wounded_guards.is_empty());
        self.entries.insert(
            window.castle,
            Entry {
                window,
                restore: field.is_some(),
                restore_guards,
                last: field.unwrap_or_default(),
                next_ms: 0,
            },
        );
    }
    pub(super) fn end(&mut self, cid: u32) {
        self.entries.remove(&cid);
    }
    pub(super) fn captured(&mut self, cid: u32, owner: i64) {
        if let Some(entry) = self.entries.get_mut(&cid) {
            let mut w = entry.window;
            w.owner = owner;
            self.entries.remove(&cid);
            self.start(w, None);
        }
    }
}

fn snapshot(s: &WorldState, cid: u32) -> Battle {
    let r = &s.npc_world.siege_runtime;
    let mut field = Battle::default();
    for d in r.doors.values().filter(|d| d.castle_id == cid) {
        if d.hp != d.max_hp {
            field.doors.insert(d.door_id, d.hp);
        }
        if d.open != d.default_open {
            field.open_gates.insert(d.door_id, d.open);
        }
    }
    for t in r.towers.values().filter(|t| t.castle_id == cid) {
        if !t.alive {
            field.towers.insert(t.tower_id, 0.);
        } else if let Some(e) = s
            .hot_world
            .get_entity(t.object_id)
            .filter(|e| e.hp < e.max_hp)
        {
            field.towers.insert(t.tower_id, e.hp);
        }
    }
    if let Some(list) = r.artifacts.get(&cid) {
        for (art, def) in list.iter().zip(castle_artifacts_def(cid)) {
            if art.seal_owner_clan_id > 0 {
                field.seals.insert(def.npc_id, art.seal_owner_clan_id);
            }
        }
    }
    let epoch = s.sim.epoch_origin_ms;
    for (&(c, clan), h) in &r.hqs {
        if c != cid {
            continue;
        }
        let entity = h
            .alive
            .then(|| {
                r.hq_by_object_id.iter().find_map(|(&id, &key)| {
                    (key == (cid, clan))
                        .then(|| s.hot_world.get_entity(id))
                        .flatten()
                })
            })
            .flatten();
        if h.alive && entity.is_none() {
            continue;
        }
        field.flags.insert(
            clan,
            Flag {
                position: Position {
                    loc_x: h.x,
                    loc_y: h.y,
                    loc_z: h.z,
                },
                hp: entity.as_ref().map_or(0., |e| e.hp),
                max_hp: entity.as_ref().map_or(0., |e| e.max_hp),
                hit_at: h.hit_at,
                fallen_at: h.fallen_at,
            },
        );
    }
    for g in r.guards.iter().filter(|g| g.castle_id == cid) {
        if g.dead {
            let at = if g.respawn_at_ms == u64::MAX {
                0
            } else {
                epoch.saturating_add(g.respawn_at_ms as i64)
            };
            field.dead_guards.insert(g.slot, at);
        } else if let Some(e) = g
            .object_id
            .and_then(|id| s.hot_world.get_entity(id))
            .filter(|e| e.hp < e.max_hp)
        {
            field.wounded_guards.insert(g.slot, e.hp);
        }
    }
    field
}

pub(in crate::game_server) fn checkpoint(
    s: &mut WorldState,
    store: &Mutex<WorldStore>,
    closing: bool,
) {
    if s.sim.siege_fields.entries.is_empty() {
        return;
    }
    let now = s.now_ms();
    let epoch = s.epoch_now_ms();
    for c in &s.sim.sieges {
        let Some(entry) = s.sim.siege_fields.entries.get(&c.id) else {
            continue;
        };
        if !c.active
            || !s.npc_world.siege_runtime.active_castles.contains(&c.id)
            || !(c.starts_at..c.ends_at).contains(&epoch)
            || !closing && now < entry.next_ms
            || entry.window != identity(c)
            || entry.restore
        {
            continue;
        }
        let mut field = snapshot(s, c.id);
        let entry = s
            .sim
            .siege_fields
            .entries
            .get_mut(&c.id)
            .expect("siege field was initialized");
        // A busy writer may delay the decision to hire guards on boot.
        if entry.restore_guards {
            field.dead_guards.clone_from(&entry.last.dead_guards);
            field.wounded_guards.clone_from(&entry.last.wounded_guards);
        }
        entry.next_ms = now.saturating_add(1000);
        if field == entry.last {
            continue;
        }
        let mut db = if closing {
            let Ok(db) = store.lock() else { continue };
            db
        } else {
            let Ok(db) = store.try_lock() else { continue };
            db
        };
        match db.save_siege_field(entry.window, &field) {
            Ok(()) => entry.last = field,
            Err(err) => {
                eprintln!("l2-server: cannot save castle {} field: {err}", c.id);
                entry.next_ms = now.saturating_add(5000);
            }
        }
    }
}
