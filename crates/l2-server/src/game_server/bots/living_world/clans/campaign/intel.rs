//! A clan can route an expedition only to a witnessed position. Nobody
//! reads the enemy roster to discover its position, even after a restart.
use super::*;
use crate::game_server::WorldState;
use serde::{Deserialize, Serialize};
const RANGE: i32 = 900;
const CAP: usize = 12;
const KEY: &str = "nativeWarIntel";

type Cell = (i32, i32);
pub(super) type Point = (i32, i32, i32);
pub(super) fn loc(b: &BotState) -> Point {
    (b.loc_x, b.loc_y, b.loc_z)
}

pub(super) fn near(a: Point, b: Point) -> bool {
    a.2.abs_diff(b.2) <= 200
        && a.0.abs_diff(b.0) <= RANGE as u32
        && a.1.abs_diff(b.1) <= RANGE as u32
        && (a.0 - b.0).pow(2) + (a.1 - b.1).pow(2) <= RANGE * RANGE
}
fn cell(p: Point) -> Cell {
    (p.0.div_euclid(RANGE), p.1.div_euclid(RANGE))
}
#[derive(Default)]
pub(super) struct Grid {
    cells: Vec<Option<Cell>>,
    slots: HashMap<Cell, Vec<usize>>,
}
impl Grid {
    pub(super) fn track(&mut self, i: usize, b: &BotState) {
        let wants = b.clan_id > 0
            && !b.dead
            && b.hp > 0.
            && !b.spot_id.is_empty()
            && matches!(
                b.activity.as_str(),
                "hunting" | "pvp" | "grouped" | "resting"
            );
        let key = wants.then(|| cell(loc(b)));
        let old = self.cells.get(i).copied().flatten();
        if key == old {
            return;
        }
        if let Some(c) = old
            && let Some(slots) = self.slots.get_mut(&c)
        {
            slots.retain(|&v| v != i);
            if slots.is_empty() {
                self.slots.remove(&c);
            }
        }
        if self.cells.len() <= i {
            self.cells.resize(i + 1, None);
        }
        self.cells[i] = key;
        if let Some(c) = key {
            self.slots.entry(c).or_default().push(i);
        }
    }
    pub(super) fn around(&self, p: Point) -> impl Iterator<Item = usize> + '_ {
        let (x, y) = cell(p);
        (x - 1..=x + 1)
            .flat_map(move |a| (y - 1..=y + 1).map(move |b| (a, b)))
            .filter_map(|c| self.slots.get(&c))
            .flatten()
            .copied()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(super) struct Sighting {
    pub enemy_clan_id: i64,
    pub spot_id: String,
    pub observer_id: i64,
    pub at: i64,
    pub loc: Point,
    pub enemy_ids: Vec<i64>,
}
impl Sighting {
    pub(super) fn fresh(&self, now: i64, ttl: i64) -> bool {
        self.at <= now
            && now.saturating_sub(self.at) < ttl
            && self.enemy_clan_id > 0
            && self.observer_id > 0
            && !self.spot_id.is_empty()
            && (1..=18).contains(&self.enemy_ids.len())
    }
}
fn record(
    rows: &mut Vec<Sighting>,
    observer: &BotState,
    clan: i64,
    id: i64,
    position: Point,
    now: i64,
) {
    if clan <= 0 || observer.clan_id == clan || !near(loc(observer), position) {
        return;
    }
    if let Some(row) = rows
        .iter_mut()
        .find(|r| r.enemy_clan_id == clan && r.spot_id == observer.spot_id)
    {
        if row.at != now {
            row.at = now;
            row.observer_id = observer.id;
            row.loc = position;
            row.enemy_ids.clear();
        }
        if row.enemy_ids.len() < 18 && !row.enemy_ids.contains(&id) {
            row.enemy_ids.push(id)
        }
    } else if rows.len() < CAP * 2 {
        rows.push(Sighting {
            observer_id: observer.id,
            enemy_clan_id: clan,
            loc: position,
            at: now,
            spot_id: observer.spot_id.clone(),
            enemy_ids: vec![id],
        })
    }
}

impl LivingWorld {
    pub(super) fn sightings(&self, leader: i64, now: i64, ttl: i64) -> Vec<Sighting> {
        self.by_id
            .get(&leader)
            .and_then(|&slot| self.bots[slot].extra_stats.get(KEY))
            .and_then(|value| serde_json::from_value::<Vec<Sighting>>(value.clone()).ok())
            .unwrap_or_default()
            .into_iter()
            .filter(|r| r.fresh(now, ttl))
            .take(CAP)
            .collect()
    }

    pub(in crate::game_server::bots::living_world) fn reported_strength(
        &self,
        leader: i64,
        enemy: i64,
        now: i64,
        ttl: i64,
    ) -> usize {
        self.sightings(leader, now, ttl)
            .into_iter()
            .find(|r| r.enemy_clan_id == enemy)
            .map_or(0, |r| r.enemy_ids.len())
    }

    pub(in crate::game_server) fn observe_war(
        &mut self,
        clan: i64,
        now: i64,
        ttl: i64,
        players: &[(i64, i64, i64, Point)],
    ) {
        let Some(c) = self.clans.iter().find(|c| c.id == clan) else {
            return;
        };
        let leader = c.leader_id;
        let Some(&owner) = self.by_id.get(&leader) else {
            return;
        };
        let mut rows = self.sightings(leader, now, ttl);
        for id in &c.members {
            let Some(&slot) = self.by_id.get(id) else {
                continue;
            };
            let b = &self.bots[slot];
            if b.clan_id != clan
                || b.dead
                || b.hp <= 0.
                || b.spot_id.is_empty()
                || !matches!(
                    b.activity.as_str(),
                    "hunting" | "pvp" | "grouped" | "resting"
                )
            {
                continue;
            }
            let hot = b.phase == "hot";
            if hot && !self.bot_visibility.is_tracked(b.id) {
                continue;
            }
            for j in self.campaign.grid.around(loc(b)) {
                let other = &self.bots[j];
                if other.dead
                    || other.hp <= 0.
                    || b.phase != other.phase
                    || (hot && !self.bot_visibility.is_tracked(other.id))
                {
                    continue;
                }
                record(&mut rows, b, other.clan_id, other.id, loc(other), now);
            }
            if hot {
                for &(witness, target, enemy, pos) in players {
                    if witness == *id {
                        record(&mut rows, b, enemy, target, pos, now);
                    }
                }
            }
        }
        rows.sort_by_key(|r| std::cmp::Reverse((self.mutual(clan, r.enemy_clan_id), r.at)));
        rows.truncate(CAP);
        let b = &mut self.bots[owner];
        let changed = if rows.is_empty() {
            b.extra_stats.remove(KEY).is_some()
        } else {
            let updated = json!(rows);
            if b.extra_stats.get(KEY) == Some(&updated) {
                false
            } else {
                self.work.war_sightings += rows.iter().filter(|r| r.at == now).count() as u64;
                b.extra_stats.insert(KEY.into(), updated);
                true
            }
        };
        if changed {
            self.link_snapshot(leader);
        }
    }
}

/// Live enemies must see the witness and both actors must be in the world.
/// Use the current native position, never the last saved location.
pub(in crate::game_server) fn observe_players(
    state: &WorldState,
    clan: i64,
) -> Vec<(i64, i64, i64, Point)> {
    let mut out = vec![];
    let l = &state.sim.living;
    for s in state.sessions.values() {
        let Some(a) = s.actor.as_ref() else { continue };
        if a.clan_id <= 0 || a.clan_id == clan {
            continue;
        }
        let Some(target) = state.hot_world.get_entity(a.char_id as u32) else {
            continue;
        };
        if target.hp <= 0. || target.flags & l2_hot_world_core::FLAG_ALIVE == 0 {
            continue;
        }
        let pos = (target.x as i32, target.y as i32, target.z as i32);
        for &w in &s.known_bots {
            let Some(&slot) = l.by_id.get(&w) else {
                continue;
            };
            let b = &l.bots[slot];
            if b.clan_id == clan
                && near(loc(b), pos)
                && crate::game_server::pvp::open_world_incident(state, a.char_id as u32, w as u32)
            {
                out.push((w, a.char_id, a.clan_id, pos))
            }
        }
    }
    out
}
