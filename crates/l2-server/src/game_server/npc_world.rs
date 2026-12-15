//! Hot-world NPC lifecycle: template-shared spawning, territory sampling,
//! combat state, corpse decay, and timed respawn.

use std::cmp::{Ordering, Reverse};
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::sync::Arc;

use l2_hot_combat_core::CombatRng;
use l2_hot_world_core::{EntitySpec, FLAG_ALIVE, FLAG_HOSTILE, FLAG_NPC};

use crate::data_loader::{
    LoadedWorldData, NpcSpawnCoord, NpcSpawnDef, NpcTemplate, NpcTerritoryBound, SpawnPeriod,
};

use super::*;

pub(super) const INITIAL_NPC_OBJECT_ID: u32 = 1_000_000;
const DEFAULT_HOSTILE_AGGRO_RADIUS: f32 = 400.0;
pub(super) const NPC_COMBAT_START_DELAY_MS: u64 = 1000;
pub(super) const NPC_CHASE_GIVEUP_RANGE: f64 = 1500.0;
pub(super) const NPC_ATTACK_TIMEOUT_MS: u64 = 120_000;

/// Immutable spawn blueprint shared via `Arc` across respawns (zero per-entity cloning).
#[derive(Debug)]
pub(super) struct SpawnBlueprint {
    pub template: Arc<NpcTemplate>,
    pub fixed_coord: Option<NpcSpawnCoord>,
    pub bounds: Arc<[NpcTerritoryBound]>,
    pub respawn_sec: u32,
    pub bias_sec: u32,
    pub period: SpawnPeriod,
}

/// Active retaliation swing state for an NPC in combat.
#[derive(Debug, Clone, Copy)]
pub(super) struct NpcPendingHit {
    pub target_id: u32,
    pub hit_at_ms: u64,
    pub damage: i32,
    pub landed: bool,
}

/// Per-fighting-NPC combat loop state (absent on idle NPCs).
#[derive(Debug, Clone, Copy)]
pub(super) struct NpcCombatState {
    pub target_id: u32,
    pub combat_start_at_ms: u64,
    pub combat_active_at_ms: u64,
    pub swing_end_ms: u64,
    pub pending_hit: Option<NpcPendingHit>,
}

/// Compact runtime state for a single live or corpse NPC in the world.
#[derive(Debug)]
pub(super) struct NpcInstance {
    pub id: u32,
    pub template: Arc<NpcTemplate>,
    pub blueprint: Option<Arc<SpawnBlueprint>>,
    pub head: i32,
    pub dead: bool,
    pub state_run: bool,
    pub state_attack: bool,
    pub combat: Option<NpcCombatState>,
}

#[derive(Debug, Clone)]
pub(super) struct ScheduledDecay {
    pub at_ms: u64,
    pub npc_id: u32,
}

impl PartialEq for ScheduledDecay {
    fn eq(&self, other: &Self) -> bool {
        self.at_ms == other.at_ms && self.npc_id == other.npc_id
    }
}
impl Eq for ScheduledDecay {}
impl PartialOrd for ScheduledDecay {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for ScheduledDecay {
    fn cmp(&self, other: &Self) -> Ordering {
        self.at_ms
            .cmp(&other.at_ms)
            .then_with(|| self.npc_id.cmp(&other.npc_id))
    }
}

#[derive(Debug, Clone)]
pub(super) struct ScheduledRespawn {
    pub at_ms: u64,
    pub seq: u64,
    pub blueprint: Arc<SpawnBlueprint>,
}

impl PartialEq for ScheduledRespawn {
    fn eq(&self, other: &Self) -> bool {
        self.at_ms == other.at_ms && self.seq == other.seq
    }
}
impl Eq for ScheduledRespawn {}
impl PartialOrd for ScheduledRespawn {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for ScheduledRespawn {
    fn cmp(&self, other: &Self) -> Ordering {
        self.at_ms
            .cmp(&other.at_ms)
            .then_with(|| self.seq.cmp(&other.seq))
    }
}

/// Owns all spawned NPC instances, combat-active IDs, and decay/respawn min-heaps.
pub(super) struct NpcWorld {
    pub next_npc_id: u32,
    pub npcs: HashMap<u32, NpcInstance>,
    pub npc_effects: HashMap<u32, Vec<super::effects::ActiveEffect>>,
    pub summons: HashMap<u32, super::summon::SummonState>,
    pub owner_to_summon: HashMap<i64, u32>,
    pub active_combat_npcs: Vec<u32>,
    pub active_combat_set: HashSet<u32>,
    pub pending_decays: BinaryHeap<Reverse<ScheduledDecay>>,
    pub pending_effect_expiries: BinaryHeap<Reverse<ScheduledDecay>>,
    pub pending_respawns: BinaryHeap<Reverse<ScheduledRespawn>>,
    pub respawn_seq: u64,
    pub next_effect_seq: u64,
    pub show_monster_level: bool,
    pub aoi_radius: f64,
    pub rng: CombatRng,
}

impl NpcWorld {
    pub(super) fn new(seed: u64) -> Self {
        Self {
            next_npc_id: INITIAL_NPC_OBJECT_ID,
            npcs: HashMap::new(),
            npc_effects: HashMap::new(),
            summons: HashMap::new(),
            owner_to_summon: HashMap::new(),
            active_combat_npcs: Vec::new(),
            active_combat_set: HashSet::new(),
            pending_decays: BinaryHeap::new(),
            pending_effect_expiries: BinaryHeap::new(),
            pending_respawns: BinaryHeap::new(),
            respawn_seq: 0,
            next_effect_seq: 0,
            show_monster_level: true,
            aoi_radius: DEFAULT_AOI_RADIUS,
            rng: CombatRng::new(seed),
        }
    }

    pub(super) fn clear(&mut self) {
        self.npcs.clear();
        self.npc_effects.clear();
        self.summons.clear();
        self.owner_to_summon.clear();
        self.active_combat_npcs.clear();
        self.active_combat_set.clear();
        self.pending_decays.clear();
        self.pending_effect_expiries.clear();
        self.pending_respawns.clear();
    }

    pub(super) fn active_summon_for_owner(&self, owner_char_id: i64) -> Option<u32> {
        let npc_id = *self.owner_to_summon.get(&owner_char_id)?;
        if self.npcs.get(&npc_id).is_some_and(|n| !n.dead) {
            Some(npc_id)
        } else {
            None
        }
    }

    pub(super) fn is_owned_summon(&self, npc_id: u32, owner_char_id: i64) -> bool {
        self.summons
            .get(&npc_id)
            .is_some_and(|s| s.owner_char_id == owner_char_id)
    }

    pub(super) fn schedule_effect_expiry(&mut self, npc_id: u32, next_ms: Option<u64>) {
        if let Some(at_ms) = next_ms {
            self.pending_effect_expiries
                .push(Reverse(ScheduledDecay { at_ms, npc_id }));
        }
    }

    pub(super) fn allocate_id(&mut self) -> u32 {
        let id = self.next_npc_id;
        self.next_npc_id = self.next_npc_id.wrapping_add(1);
        if self.next_npc_id < INITIAL_NPC_OBJECT_ID || self.next_npc_id >= 2_000_000 {
            // Keep NPC IDs disjoint from player IDs (>= 2_000_000); wrap safely if exhausted.
            self.next_npc_id = INITIAL_NPC_OBJECT_ID;
            while self.npcs.contains_key(&self.next_npc_id) {
                self.next_npc_id += 1;
            }
        }
        id
    }

    pub(super) fn register_combat_npc(&mut self, npc_id: u32) {
        if self.active_combat_set.insert(npc_id) {
            self.active_combat_npcs.push(npc_id);
        }
    }

    pub(super) fn schedule_decay(&mut self, npc_id: u32, at_ms: u64) {
        self.pending_decays
            .push(Reverse(ScheduledDecay { at_ms, npc_id }));
    }

    pub(super) fn schedule_respawn(&mut self, blueprint: Arc<SpawnBlueprint>, now_ms: u64) {
        if blueprint.respawn_sec == 0 {
            return;
        }
        let delay_ms = respawn_delay_ms(blueprint.respawn_sec, blueprint.bias_sec, &mut self.rng);
        self.respawn_seq = self.respawn_seq.wrapping_add(1);
        self.pending_respawns.push(Reverse(ScheduledRespawn {
            at_ms: now_ms.saturating_add(delay_ms),
            seq: self.respawn_seq,
            blueprint,
        }));
    }
}

/// Computes randomized respawn delay in ms (`SpawnNpcs.respawnDelayMs`).
pub(super) fn respawn_delay_ms(respawn_sec: u32, bias_sec: u32, rng: &mut CombatRng) -> u64 {
    let base = f64::from(respawn_sec);
    let bias = f64::from(bias_sec);
    let secs = (base - bias + rng.next_f64() * bias * 2.0).max(0.0);
    (secs * 1000.0).round() as u64
}

fn point_in_polygon(x: f64, y: f64, bounds: &[NpcTerritoryBound]) -> bool {
    let n = bounds.len();
    if n < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let xi = f64::from(bounds[i].loc_x);
        let yi = f64::from(bounds[i].loc_y);
        let xj = f64::from(bounds[j].loc_x);
        let yj = f64::from(bounds[j].loc_y);
        let intersects = ((yi > y) != (yj > y))
            && (x < (xj - xi) * (y - yi) / (yj - yi + f64::EPSILON) + xi);
        if intersects {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Samples a random `(x, y, z)` inside a spawn territory polygon (`SpawnNpcs.territoryPoint`).
pub(super) fn sample_territory_point(
    bounds: &[NpcTerritoryBound],
    rng: &mut CombatRng,
) -> (i32, i32, i32) {
    if bounds.is_empty() {
        return (0, 0, 0);
    }
    let z = bounds[0].max_z;
    if bounds.len() < 3 {
        return (bounds[0].loc_x, bounds[0].loc_y, z);
    }

    let mut min_x = i32::MAX;
    let mut max_x = i32::MIN;
    let mut min_y = i32::MAX;
    let mut max_y = i32::MIN;
    for b in bounds {
        min_x = min_x.min(b.loc_x);
        max_x = max_x.max(b.loc_x);
        min_y = min_y.min(b.loc_y);
        max_y = max_y.max(b.loc_y);
    }

    let span_x = (i64::from(max_x) - i64::from(min_x)).max(1) as f64;
    let span_y = (i64::from(max_y) - i64::from(min_y)).max(1) as f64;
    for _ in 0..64 {
        let px = f64::from(min_x) + rng.next_f64() * span_x;
        let py = f64::from(min_y) + rng.next_f64() * span_y;
        if point_in_polygon(px, py, bounds) {
            return (px.round() as i32, py.round() as i32, z);
        }
    }

    // Fallback to vertex centroid if polygon is degenerate.
    let mut sx: i64 = 0;
    let mut sy: i64 = 0;
    for b in bounds {
        sx += i64::from(b.loc_x);
        sy += i64::from(b.loc_y);
    }
    let count = bounds.len() as i64;
    ((sx / count) as i32, (sy / count) as i32, z)
}

fn spawn_instance_from_blueprint(
    npc_world: &mut NpcWorld,
    hot_world: &mut HotWorldEngine,
    aoi_grid: &mut SpatialGrid2D,
    blueprint: &Arc<SpawnBlueprint>,
) -> Option<(u32, i32, i32, i32)> {
    let tmpl = &blueprint.template;
    let (loc_x, loc_y, loc_z, head) = if let Some(c) = blueprint.fixed_coord {
        let h = if tmpl.kind == "Monster" && c.head == 0 {
            (npc_world.rng.next_u64() % 65536) as i32
        } else {
            c.head
        };
        (c.loc_x, c.loc_y, c.loc_z, h)
    } else {
        let (x, y, z) = sample_territory_point(&blueprint.bounds, &mut npc_world.rng);
        let h = (npc_world.rng.next_u64() % 65536) as i32;
        (x, y, z, h)
    };

    if !coords_within_world_bounds(loc_x, loc_y, loc_z) {
        return None;
    }

    let npc_id = npc_world.allocate_id();
    let mut flags = FLAG_ALIVE | FLAG_NPC;
    if tmpl.hostile {
        flags |= FLAG_HOSTILE;
    }

    let spec = EntitySpec {
        entity_id: npc_id,
        flags,
        hp: tmpl.max_hp as f32,
        max_hp: tmpl.max_hp as f32,
        mp: tmpl.max_mp as f32,
        max_mp: tmpl.max_mp as f32,
        cp: 0.0,
        max_cp: 0.0,
        hp_regen: (tmpl.rev_hp / 3.0) as f32,
        mp_regen: (tmpl.rev_mp / 3.0) as f32,
        cp_regen: 0.0,
        x: loc_x as f32,
        y: loc_y as f32,
        z: loc_z as f32,
        move_speed: tmpl.run_spd as f32,
        aggro_radius: if tmpl.hostile {
            DEFAULT_HOSTILE_AGGRO_RADIUS
        } else {
            0.0
        },
        aggro_eligible_at_ms: 0,
        lod_tier: 0,
    };

    if hot_world.upsert_entity(spec).is_err() {
        return None;
    }
    aoi_grid.upsert(npc_id, f64::from(loc_x), f64::from(loc_y));

    npc_world.npcs.insert(
        npc_id,
        NpcInstance {
            id: npc_id,
            template: Arc::clone(tmpl),
            blueprint: Some(Arc::clone(blueprint)),
            head,
            dead: false,
            state_run: false,
            state_attack: false,
            combat: None,
        },
    );

    Some((npc_id, loc_x, loc_y, loc_z))
}

fn spawn_period_active(period: SpawnPeriod) -> bool {
    matches!(period, SpawnPeriod::Always | SpawnPeriod::Day)
}

/// Spawns all initial NPCs from `LoadedWorldData` into `HotWorldEngine` and `SpatialGrid2D`.
pub(super) fn spawn_initial_npcs(
    world_data: &LoadedWorldData,
    npc_world: &mut NpcWorld,
    hot_world: &mut HotWorldEngine,
    aoi_grid: &mut SpatialGrid2D,
) -> usize {
    let mut spawned = 0usize;
    for area in &world_data.npc_spawns {
        let bounds: Arc<[NpcTerritoryBound]> = Arc::from(area.bounds.as_slice());
        for spawn_def in &area.spawns {
            let Some(tmpl) = world_data.npc_templates.get(&spawn_def.self_id) else {
                continue;
            };
            if !spawn_period_active(spawn_def.period) {
                continue;
            }
            if spawn_def.self_id == 12053 {
                continue;
            }
            spawned += spawn_definition_instances(
                tmpl,
                spawn_def,
                &bounds,
                npc_world,
                hot_world,
                aoi_grid,
            );
        }
    }
    spawned
}

/// Spawns fixed spawn areas that are only active for an enabled subsystem
/// (Seven Signs priests, guides and Mammon NPCs).
pub(super) fn spawn_extra_npc_areas(
    areas: &[crate::data_loader::NpcSpawnArea],
    world_data: &LoadedWorldData,
    npc_world: &mut NpcWorld,
    hot_world: &mut HotWorldEngine,
    aoi_grid: &mut SpatialGrid2D,
) -> usize {
    let mut spawned = 0usize;
    for area in areas {
        let bounds: Arc<[NpcTerritoryBound]> = Arc::from(area.bounds.as_slice());
        for spawn_def in &area.spawns {
            let Some(tmpl) = world_data.npc_templates.get(&spawn_def.self_id) else {
                continue;
            };
            spawned += spawn_definition_instances(
                tmpl,
                spawn_def,
                &bounds,
                npc_world,
                hot_world,
                aoi_grid,
            );
        }
    }
    spawned
}

fn spawn_definition_instances(
    tmpl: &Arc<NpcTemplate>,
    spawn_def: &NpcSpawnDef,
    bounds: &Arc<[NpcTerritoryBound]>,
    npc_world: &mut NpcWorld,
    hot_world: &mut HotWorldEngine,
    aoi_grid: &mut SpatialGrid2D,
) -> usize {
    let mut count = 0usize;
    if !spawn_def.coords.is_empty() {
        if spawn_def.self_id == 12169 && spawn_def.coords.len() >= 3 {
            for _ in 0..spawn_def.total {
                let roll = npc_world.rng.next_f64();
                let idx = if roll < 0.4 {
                    0
                } else if roll < 0.7 {
                    1
                } else {
                    2
                };
                let bp = Arc::new(SpawnBlueprint {
                    template: Arc::clone(tmpl),
                    fixed_coord: Some(spawn_def.coords[idx]),
                    bounds: Arc::clone(bounds),
                    respawn_sec: spawn_def.respawn_sec,
                    bias_sec: spawn_def.bias_sec,
                    period: spawn_def.period,
                });
                if spawn_instance_from_blueprint(npc_world, hot_world, aoi_grid, &bp).is_some() {
                    count += 1;
                }
            }
            return count;
        }
        for &coord in &spawn_def.coords {
            let bp = Arc::new(SpawnBlueprint {
                template: Arc::clone(tmpl),
                fixed_coord: Some(coord),
                bounds: Arc::clone(bounds),
                respawn_sec: spawn_def.respawn_sec,
                bias_sec: spawn_def.bias_sec,
                period: spawn_def.period,
            });
            for _ in 0..spawn_def.total {
                if spawn_instance_from_blueprint(npc_world, hot_world, aoi_grid, &bp).is_some() {
                    count += 1;
                }
            }
        }
    } else if !bounds.is_empty() {
        let bp = Arc::new(SpawnBlueprint {
            template: Arc::clone(tmpl),
            fixed_coord: None,
            bounds: Arc::clone(bounds),
            respawn_sec: spawn_def.respawn_sec,
            bias_sec: spawn_def.bias_sec,
            period: spawn_def.period,
        });
        for _ in 0..spawn_def.total {
            if spawn_instance_from_blueprint(npc_world, hot_world, aoi_grid, &bp).is_some() {
                count += 1;
            }
        }
    }
    count
}

/// Processes due corpse decays and due NPC respawns (`NpcDecay.js` + `RemoveNpc.js`).
pub(super) fn tick_npc_lifecycle(
    state: &mut WorldState,
    now_ms: u64,
    aoi_radius: f64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    while let Some(Reverse(top)) = state.npc_world.pending_decays.peek() {
        if top.at_ms > now_ms {
            break;
        }
        let Some(Reverse(ev)) = state.npc_world.pending_decays.pop() else {
            break;
        };
        let npc_id = ev.npc_id;
        if !state.npc_world.npcs.get(&npc_id).is_some_and(|n| n.dead) {
            continue;
        }
        state.npc_world.npcs.remove(&npc_id);
        state.npc_world.npc_effects.remove(&npc_id);
        state.hot_world.remove_entity(npc_id);
        state.aoi_grid.remove(npc_id);

        let del_pkt = encode_delete_ob(npc_id as i32);
        let npc_i32 = npc_id as i32;
        for (&conn_id, session) in state.sessions.iter_mut() {
            if session.target_id == Some(npc_i32) {
                session.target_id = None;
            }
            if session.known_npcs.remove(&npc_id) {
                if let Some(framed) = session.frame_outbound(&del_pkt) {
                    outbound.push(OutboundCmd::Send(conn_id, framed));
                }
            }
        }
    }

    while let Some(Reverse(top)) = state.npc_world.pending_respawns.peek() {
        if top.at_ms > now_ms {
            break;
        }
        let Some(Reverse(ev)) = state.npc_world.pending_respawns.pop() else {
            break;
        };
        if !spawn_period_active(ev.blueprint.period) {
            continue;
        }
        if let Some((npc_id, x, y, _z)) = spawn_instance_from_blueprint(
            &mut state.npc_world,
            &mut state.hot_world,
            &mut state.aoi_grid,
            &ev.blueprint,
        ) {
            notify_npc_spawned_to_nearby(
                state,
                npc_id,
                f64::from(x),
                f64::from(y),
                aoi_radius,
                show_monster_level,
                outbound,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use l2_hot_world_core::DEFAULT_SPATIAL_CELL_SIZE;
    use std::path::Path;

    #[test]
    fn real_datapack_spawns_all_npcs_including_talking_island_gremlins() {
        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = LoadedWorldData::load_from_dir(&data_dir).expect("load real data");
        let mut hot_world = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut aoi_grid = SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut npc_world = NpcWorld::new(12345);

        let count =
            spawn_initial_npcs(&world_data, &mut npc_world, &mut hot_world, &mut aoi_grid);
        assert!(count > 25_000, "expected >25k spawned NPCs, got {count}");
        assert_eq!(hot_world.len(), count);

        let nearby = aoi_grid.query_radius(-71338.0, 258271.0, 600.0);
        let gremlins: Vec<u32> = nearby
            .into_iter()
            .filter(|id| {
                npc_world
                    .npcs
                    .get(id)
                    .is_some_and(|n| n.template.self_id == 5198 && n.template.is_attackable())
            })
            .collect();
        assert!(
            !gremlins.is_empty(),
            "expected at least one attackable Gremlin within 600u of Talking Island spawn"
        );
    }
}
