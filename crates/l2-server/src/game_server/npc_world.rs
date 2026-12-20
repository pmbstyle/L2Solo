//! Hot-world NPC lifecycle: template-shared spawning, territory sampling,
//! combat state, corpse decay, and timed respawn.

use std::cmp::{Ordering, Reverse};
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::sync::Arc;

use l2_hot_combat_core::CombatRng;
use l2_hot_world_core::{
    EntitySpec, FLAG_ALIVE, FLAG_HOSTILE, FLAG_NPC, FLAG_RAID_BOSS, FLAG_TOWN_GUARD,
};

use crate::data_loader::{
    LoadedWorldData, NpcSpawnCoord, NpcSpawnDef, NpcTemplate, NpcTerritoryBound, SpawnPeriod,
};

use super::*;

pub(super) const INITIAL_NPC_OBJECT_ID: u32 = 1_000_000;
/// Fallback C4 aggro range for NPCs missing from `aggro-ranges.json`
/// (`NpcAggroRange.DEFAULT_RANGE`).
pub(super) const DEFAULT_HOSTILE_AGGRO_RANGE: f32 = 500.0;
/// C4 spawn aggro grace: a newly spawned attackable cannot auto-aggro for its
/// first ten seconds in the world (`NpcAggro.armSpawnGrace`).
pub(super) const SPAWN_AGGRO_DELAY_MS: u64 = 10_000;
pub(super) use l2_hot_world_core::npc_ai::NPC_COMBAT_START_DELAY_MS;

/// Immutable spawn blueprint shared via `Arc` across respawns (zero per-entity cloning).
#[derive(Debug)]
pub(super) struct SpawnBlueprint {
    pub template: Arc<NpcTemplate>,
    pub fixed_coord: Option<NpcSpawnCoord>,
    pub bounds: Arc<[NpcTerritoryBound]>,
    pub respawn_sec: u32,
    pub bias_sec: u32,
    pub period: SpawnPeriod,
    /// C4 aggro range (`data/Npcs/aggro-ranges.json`, else 500).
    pub aggro_radius: f32,
    /// C4 clan name used for social aggro assistance (empty if none).
    pub clan_name: Arc<str>,
    /// C4 clan help radius used for social aggro assistance (0 if none).
    pub help_radius: f64,
    /// Whether the NPC's C4 reward row has any non-empty spoil groups.
    pub has_spoils: bool,
}

/// Active retaliation swing state for an NPC in combat.
#[derive(Debug, Clone, Copy)]
pub(super) struct NpcPendingHit {
    pub target_id: u32,
    pub hit_at_ms: u64,
    pub damage: i32,
    pub landed: bool,
    pub reflected: i32,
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

/// Spoil/Sweeper state recorded on an NPC by a successful Spoil cast
/// (`SpoilSweep.markSpoiled`). A respawn creates a fresh instance with `None`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct NpcSpoilState {
    pub spoiled: bool,
    pub swept: bool,
    pub spoiler_id: i64,
    pub spoiled_at_ms: u64,
}

/// Drop-context attacker levels recorded on every hit
/// (`Npc.dropLastAttackerLevel` + `Npc.dropAttackerLevels`). Spoil rolls read
/// these after death so Deep Blue uses the killer's / attackers' levels rather
/// than the later sweeper's level.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct DropAttackerLevels {
    /// Acting player level of the last hit (summon owner for pet hits).
    pub last: f64,
    /// Highest acting-player or attacker level seen on any hit.
    pub highest: f64,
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
    pub show_summon_animation: bool,
    pub combat: Option<NpcCombatState>,
    pub spoil: Option<NpcSpoilState>,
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
    /// Per-NPC drop-context attacker levels recorded on damage hits.
    pub drop_attacker_levels: HashMap<u32, DropAttackerLevels>,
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
    /// Wall-clock timestamp used to arm the spawn aggro grace for initial
    /// spawns (0 at boot; respawns overwrite it with the respawn time).
    pub aggro_spawn_at_ms: u64,
    /// Next 1 Hz auto-aggro sweep deadline.
    pub next_aggro_sweep_ms: u64,
    /// Last overhit-eligible hit context per living NPC: `(attacker_id,
    /// OverhitInput)`, consumed by the kill-reward path on death and cleared by
    /// any subsequent non-overhit hit or corpse decay.
    pub overhit_context: HashMap<u32, (u32, l2_cold_world_core::rewards::OverhitInput)>,
}

impl NpcWorld {
    pub(super) fn new(seed: u64) -> Self {
        Self {
            next_npc_id: INITIAL_NPC_OBJECT_ID,
            npcs: HashMap::new(),
            npc_effects: HashMap::new(),
            drop_attacker_levels: HashMap::new(),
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
            aggro_spawn_at_ms: 0,
            next_aggro_sweep_ms: 0,
            overhit_context: HashMap::new(),
        }
    }

    pub(super) fn clear(&mut self) {
        self.npcs.clear();
        self.npc_effects.clear();
        self.drop_attacker_levels.clear();
        self.summons.clear();
        self.owner_to_summon.clear();
        self.active_combat_npcs.clear();
        self.active_combat_set.clear();
        self.pending_decays.clear();
        self.pending_effect_expiries.clear();
        self.pending_respawns.clear();
        self.aggro_spawn_at_ms = 0;
        self.next_aggro_sweep_ms = 0;
        self.overhit_context.clear();
    }

    pub(super) fn active_summon_for_owner(&self, owner_char_id: i64) -> Option<u32> {
        let npc_id = *self.owner_to_summon.get(&owner_char_id)?;
        if self.npcs.get(&npc_id).is_some_and(|n| !n.dead) {
            Some(npc_id)
        } else {
            None
        }
    }

    /// Records `(acting player level, attacker level)` for one damaging hit on
    /// `npc_id`, mirroring `Npc/Generics/ReceivedHit` drop-state updates.
    pub(super) fn record_drop_attacker_levels(
        &mut self,
        npc_id: u32,
        acting_player_level: f64,
        attacker_level: f64,
    ) {
        let entry = self.drop_attacker_levels.entry(npc_id).or_default();
        if acting_player_level.is_finite() && acting_player_level > 0.0 {
            entry.highest = entry.highest.max(acting_player_level);
        }
        if attacker_level.is_finite() && attacker_level > 0.0 {
            entry.highest = entry.highest.max(attacker_level);
        }
        if acting_player_level.is_finite() && acting_player_level > 0.0 {
            entry.last = acting_player_level;
        } else if attacker_level.is_finite() && attacker_level > 0.0 {
            entry.last = attacker_level;
        }
    }

    /// Last recorded attacker/acting-player level for an NPC, if any hit
    /// recorded one.
    pub(super) fn drop_attacker_levels_for(&self, npc_id: u32) -> Option<DropAttackerLevels> {
        self.drop_attacker_levels.get(&npc_id).copied()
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
        let delay_ms = if l2_world_data::spawn::grand_boss_respawn_hours(blueprint.template.self_id)
            .is_some()
        {
            l2_world_data::spawn::compute_grand_boss_respawn_delay_ms(
                blueprint.template.self_id,
                self.rng.next_f64(),
            )
            .unwrap_or(0)
        } else {
            if blueprint.respawn_sec == 0 {
                return;
            }
            respawn_delay_ms(blueprint.respawn_sec, blueprint.bias_sec, &mut self.rng)
        };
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
    let (delay_ms, _) = l2_world_data::spawn::compute_respawn_delay_ms(
        f64::from(respawn_sec),
        f64::from(bias_sec),
        rng.next_f64(),
    );
    delay_ms.max(0) as u64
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
    let z = l2_world_data::spawn::resolve_territory_spawn_z(bounds[0].max_z, None);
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

pub(super) fn spawn_instance_from_blueprint(
    npc_world: &mut NpcWorld,
    hot_world: &mut HotWorldEngine,
    aoi_grid: &mut SpatialGrid2D,
    blueprint: &Arc<SpawnBlueprint>,
) -> Option<(u32, i32, i32, i32)> {
    let tmpl = &blueprint.template;
    let (loc_x, loc_y, loc_z, head) = if let Some(c) = blueprint.fixed_coord {
        let roll = if tmpl.kind == "Monster" && c.head == 0 {
            npc_world.rng.next_f64()
        } else {
            0.0
        };
        let h = l2_world_data::spawn::resolve_explicit_spawn_head(&tmpl.kind, c.head, roll);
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
    if tmpl.raid_boss {
        flags |= FLAG_RAID_BOSS;
    }
    if is_town_guard(tmpl) {
        flags |= FLAG_TOWN_GUARD;
    }

    // Pre-cutover `Npc.fetchMaxHp`: base template HP after the permanent Strong
    // Type `maxHpMul` with JS `Math.round` and the `max(1, ...)` floor.
    let max_hp = tmpl.effective_max_hp() as f32;
    let spec = EntitySpec {
        entity_id: npc_id,
        flags,
        hp: max_hp,
        max_hp,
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
            blueprint.aggro_radius
        } else {
            0.0
        },
        aggro_eligible_at_ms: if tmpl.hostile {
            npc_world
                .aggro_spawn_at_ms
                .saturating_add(SPAWN_AGGRO_DELAY_MS)
        } else {
            0
        },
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
            show_summon_animation: false,
            state_attack: false,
            combat: None,
            spoil: None,
        },
    );

    Some((npc_id, loc_x, loc_y, loc_z))
}

/// Mirrors `TownGuard.isTownGuard`: town guards are excluded from the generic
/// auto-aggro sweep and are engaged only through the red-name guard path.
fn is_town_guard(tmpl: &NpcTemplate) -> bool {
    l2_hot_world_core::is_town_guard(&tmpl.kind, &tmpl.name, None)
}

fn spawn_period_active(period: SpawnPeriod) -> bool {
    matches!(period, SpawnPeriod::Always | SpawnPeriod::Day)
}

/// Whether the NPC has at least one C4 spoil group with items; only such
/// corpses stay sweepable for the extended spoil corpse time.
fn npc_has_spoils(world_data: &LoadedWorldData, self_id: u32) -> bool {
    world_data
        .static_world
        .get_reward(self_id)
        .is_some_and(|record| record.spoils.iter().any(|group| !group.items.is_empty()))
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
            let aggro_radius = world_data
                .npc_aggro_ranges
                .get(&spawn_def.self_id)
                .copied()
                .unwrap_or(DEFAULT_HOSTILE_AGGRO_RANGE);
            let (clan_name, help_radius) = world_data
                .npc_clans
                .get(&spawn_def.self_id)
                .map(|c| (Arc::from(c.clan_name.as_str()), c.help_radius))
                .unwrap_or_else(|| (Arc::from(""), 0.0));
            let has_spoils = npc_has_spoils(world_data, spawn_def.self_id);
            spawned += spawn_definition_instances(
                tmpl,
                spawn_def,
                &bounds,
                aggro_radius,
                clan_name,
                help_radius,
                has_spoils,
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
            let aggro_radius = world_data
                .npc_aggro_ranges
                .get(&spawn_def.self_id)
                .copied()
                .unwrap_or(DEFAULT_HOSTILE_AGGRO_RANGE);
            let (clan_name, help_radius) = world_data
                .npc_clans
                .get(&spawn_def.self_id)
                .map(|c| (Arc::from(c.clan_name.as_str()), c.help_radius))
                .unwrap_or_else(|| (Arc::from(""), 0.0));
            let has_spoils = npc_has_spoils(world_data, spawn_def.self_id);
            spawned += spawn_definition_instances(
                tmpl,
                spawn_def,
                &bounds,
                aggro_radius,
                clan_name,
                help_radius,
                has_spoils,
                npc_world,
                hot_world,
                aoi_grid,
            );
        }
    }
    spawned
}

#[allow(clippy::too_many_arguments)]
fn spawn_definition_instances(
    tmpl: &Arc<NpcTemplate>,
    spawn_def: &NpcSpawnDef,
    bounds: &Arc<[NpcTerritoryBound]>,
    aggro_radius: f32,
    clan_name: Arc<str>,
    help_radius: f64,
    has_spoils: bool,
    npc_world: &mut NpcWorld,
    hot_world: &mut HotWorldEngine,
    aoi_grid: &mut SpatialGrid2D,
) -> usize {
    let mut count = 0usize;
    if !spawn_def.coords.is_empty() {
        if spawn_def.self_id == l2_world_data::spawn::ORFEN_SELF_ID && spawn_def.coords.len() >= 3 {
            for _ in 0..spawn_def.total {
                let idx = l2_world_data::spawn::orfen_spawn_coord_index(npc_world.rng.next_f64());
                let bp = Arc::new(SpawnBlueprint {
                    template: Arc::clone(tmpl),
                    fixed_coord: Some(spawn_def.coords[idx]),
                    bounds: Arc::clone(bounds),
                    respawn_sec: spawn_def.respawn_sec,
                    bias_sec: spawn_def.bias_sec,
                    period: spawn_def.period,
                    aggro_radius,
                    clan_name: Arc::clone(&clan_name),
                    help_radius,
                    has_spoils,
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
                aggro_radius,
                clan_name: Arc::clone(&clan_name),
                help_radius,
                has_spoils,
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
            aggro_radius,
            clan_name: Arc::clone(&clan_name),
            help_radius,
            has_spoils,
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
        state.npc_world.drop_attacker_levels.remove(&npc_id);
        state.npc_world.overhit_context.remove(&npc_id);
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
        state.npc_world.aggro_spawn_at_ms = now_ms;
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
        assert!(
            world_data.npc_aggro_ranges.len() > 1_000,
            "expected C4 aggro ranges from data/Npcs/aggro-ranges.json"
        );
        let goblin_clan = world_data.npc_clans.get(&3).expect("Goblin clan metadata");
        assert_eq!(goblin_clan.clan_name, "goblin_clan");
        assert_eq!(goblin_clan.help_radius, 300.0);
        // C4 town/peace-zone geometry loads and matches Global.js isInPeaceZone.
        assert_eq!(world_data.zones.towns.len(), 16);
        assert_eq!(world_data.zones.peace_zones.len(), 61);
        assert!(world_data
            .zones
            .is_in_peace_zone(79500.0, 147500.0, Some(-3100))); // Giran Castle Town
        assert!(!world_data
            .zones
            .is_in_peace_zone(79500.0, 147500.0, Some(0))); // wrong Z floor
        assert!(world_data
            .zones
            .is_in_peace_zone(-91000.0, 247700.0, Some(-3200))); // mage_start_peace_1
        assert!(!world_data.zones.is_in_peace_zone(0.0, 0.0, Some(0)));
        // Floran Village is a town zone but not a peace zone.
        assert!(world_data.zones.is_in_town_zone(16579.0, 170398.0, Some(-3600)));
        assert!(!world_data.zones.is_in_peace_zone(16579.0, 170398.0, Some(-3600)));
        // Character start fields are inside non-town peace zones.
        assert!(world_data
            .zones
            .is_in_peace_zone(-71338.0, 258271.0, Some(-3104)));
        assert!(!world_data
            .zones
            .is_in_town_zone(-71338.0, 258271.0, Some(-3104)));
        // C4 water zones load from data/World/c4_water_zones.json (189 volumes).
        assert_eq!(world_data.water_zones.len(), 189);
        assert!(l2_world_data::zones::point_in_water_zones(
            &world_data.water_zones,
            -54153,
            79360,
            -5150,
        ));
        assert!(!l2_world_data::zones::point_in_water_zones(
            &world_data.water_zones,
            0,
            0,
            0,
        ));
        let mut hot_world = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut aoi_grid = SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut npc_world = NpcWorld::new(12345);

        let count =
            spawn_initial_npcs(&world_data, &mut npc_world, &mut hot_world, &mut aoi_grid);
        assert!(count > 25_000, "expected >25k spawned NPCs, got {count}");
        assert_eq!(hot_world.len(), count);

        // Strong Type maxHpMul reaches the hot snapshot and spawn HP for the
        // known C4 rows; Gremlin 5198 is the 1.0x control. Respawns reuse the
        // same spawn path and therefore the same scaled values.
        for (self_id, expected_max_hp) in [
            (794_u32, 3186.0_f32),
            (798, 3740.0),
            (5165, 27486.0),
            (5166, 27486.0),
            (783, 610.0),
            (784, 640.0),
            (919, 271.0),
            (920, 306.0),
            (921, 344.0),
            (5198, 62.0),
        ] {
            let spawned: Vec<u32> = npc_world
                .npcs
                .values()
                .filter(|n| n.template.self_id == self_id)
                .map(|n| n.id)
                .collect();
            assert!(
                !spawned.is_empty(),
                "expected at least one spawned NPC {self_id}"
            );
            for id in spawned {
                let snap = hot_world.get_entity(id).expect("spawned entity snapshot");
                assert_eq!(
                    snap.max_hp, expected_max_hp,
                    "NPC {self_id} hot max_hp must apply Strong Type maxHpMul with JS rounding"
                );
                assert_eq!(
                    snap.hp, expected_max_hp,
                    "NPC {self_id} spawn HP must fill the scaled max HP"
                );
            }
        }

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

        // C4 spawn flags and aggro range metadata reach the hot world.
        let hostile = npc_world
            .npcs
            .values()
            .find(|n| n.template.hostile && n.template.is_attackable())
            .expect("a hostile attackable NPC is spawned");
        let hostile_snap = hot_world.get_entity(hostile.id).expect("hostile entity");
        assert_ne!(
            hostile_snap.flags & FLAG_HOSTILE,
            0,
            "hostile template must set FLAG_HOSTILE"
        );
        assert_eq!(hostile_snap.flags & FLAG_TOWN_GUARD, 0);
        let expected_range = world_data
            .npc_aggro_ranges
            .get(&hostile.template.self_id)
            .copied()
            .unwrap_or(DEFAULT_HOSTILE_AGGRO_RANGE);
        assert_eq!(hostile_snap.aggro_radius, expected_range);

        let guard = npc_world
            .npcs
            .values()
            .find(|n| n.template.kind == "Guard")
            .expect("a town Guard is spawned");
        let guard_snap = hot_world.get_entity(guard.id).expect("guard entity");
        assert_ne!(guard_snap.flags & FLAG_TOWN_GUARD, 0);
        assert_eq!(guard_snap.flags & FLAG_HOSTILE, 0);
    }

    #[test]
    fn is_town_guard_enforces_ascii_word_boundaries() {
        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = LoadedWorldData::load_from_dir(&data_dir).expect("load real data");
        let base = world_data
            .npc_templates
            .values()
            .next()
            .expect("at least one real NPC template");
        let mk = |kind: &str, name: &str| NpcTemplate {
            kind: kind.to_string(),
            name: name.to_string(),
            ..(**base).clone()
        };
        assert!(is_town_guard(&mk("Citizen", "Giran Guard")));
        assert!(is_town_guard(&mk("Guard", "Castle Sentinel")));
        assert!(!is_town_guard(&mk("Citizen", "Giranian Guard")));
        assert!(!is_town_guard(&mk("Citizen", "Giran_Guard")));
        assert!(!is_town_guard(&mk("Citizen", "Guardian")));
    }

    #[test]
    fn schedule_respawn_uses_integer_hour_schedule_for_grand_bosses() {
        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = LoadedWorldData::load_from_dir(&data_dir).expect("load real data");
        let qa_tmpl = Arc::clone(world_data.npc_templates.get(&12001).expect("Queen Ant 12001"));
        let ord_tmpl = Arc::clone(world_data.npc_templates.get(&5198).expect("Gremlin 5198"));
        let mk_bp = |template: Arc<NpcTemplate>, respawn_sec: u32, bias_sec: u32| {
            Arc::new(SpawnBlueprint {
                template,
                fixed_coord: None,
                bounds: Arc::from([]),
                respawn_sec,
                bias_sec,
                period: SpawnPeriod::Always,
                aggro_radius: 0.0,
                clan_name: Arc::from(""),
                help_radius: 0.0,
                has_spoils: false,
            })
        };
        let mut npc_world = NpcWorld::new(42);
        let now_ms = 1_000_000;
        // Queen Ant (12001): 36 +- 17 hours -> [19h, 53h] exact integer hours even if respawn_sec == 0.
        npc_world.schedule_respawn(mk_bp(qa_tmpl, 0, 0), now_ms);
        let qa_delay = npc_world.pending_respawns.pop().expect("qa respawn").0.at_ms - now_ms;
        assert_eq!(qa_delay % 3_600_000, 0, "grand boss delay must be integer hours");
        assert!(
            (19 * 3_600_000..=53 * 3_600_000).contains(&qa_delay),
            "Queen Ant delay {qa_delay} out of [19h, 53h]"
        );
        // Ordinary NPC: uses respawn_sec/bias_sec continuous schedule (60 +- 10s).
        npc_world.schedule_respawn(mk_bp(Arc::clone(&ord_tmpl), 60, 10), now_ms);
        let ord_delay = npc_world.pending_respawns.pop().expect("ord respawn").0.at_ms - now_ms;
        assert!(
            (50_000..=70_000).contains(&ord_delay),
            "ordinary NPC delay {ord_delay} out of [50s, 70s]"
        );
        // Ordinary NPC with respawn_sec == 0 neither schedules nor advances RNG.
        let mut rng_ref = npc_world.rng.clone();
        npc_world.schedule_respawn(mk_bp(ord_tmpl, 0, 0), now_ms);
        assert!(npc_world.pending_respawns.is_empty());
        assert_eq!(npc_world.rng.next_u64(), rng_ref.next_u64());
    }
}
