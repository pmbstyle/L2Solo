//! 64-byte aligned `AoSoA-16` hot-world entity storage, O(1) swap-remove `SlotMap`,
//! vectorizable vitals regen & movement interpolation, C4 aggro sweep, batch LOD evaluation,
//! and cache-isolated `FlowField25D` steering (`#![forbid(unsafe_code)]`, 0 external deps).

use std::collections::{HashMap, HashSet};

use l2_spatial_core::{FlowField25D, SpatialGrid2D};

use crate::aggro_rules::{spawn_aggro_eligible_with_delay, FESTIVAL_SWARM_AGGRO_RANGE};
use crate::multi_rate::{assign_lod_tier, is_tier_due, period_for_tier, NUM_TIERS, TIER_FULL_32HZ};

pub const LANES: usize = 16;
pub const MAX_HOT_ENTITIES: usize = 262_144;
/// Maximum absolute world coordinate guaranteed exact in IEEE-754 `f32` (`2^24`).
pub const MAX_WORLD_COORD: f32 = 16_777_216.0;
/// Minimum spatial cell size ensuring `floor(MAX_WORLD_COORD / cell_size)` stays well inside `i32`.
pub const MIN_SPATIAL_CELL_SIZE: f64 = 1.0;
pub const DEFAULT_SPATIAL_CELL_SIZE: f64 = 1024.0;

pub const FLAG_ALIVE: u32 = 1 << 0;
pub const FLAG_MOVING: u32 = 1 << 1;
pub const FLAG_COMBAT: u32 = 1 << 2;
pub const FLAG_SEATED: u32 = 1 << 3;
pub const FLAG_HOSTILE: u32 = 1 << 4;
pub const FLAG_SIEGE_GUARD: u32 = 1 << 5;
pub const FLAG_RAID_BOSS: u32 = 1 << 6;
pub const FLAG_SILENT_MOVING: u32 = 1 << 7;
pub const FLAG_REAL_PLAYER: u32 = 1 << 8;
pub const FLAG_TOWN_GUARD: u32 = 1 << 9;
pub const FLAG_BOT: u32 = 1 << 10;
pub const FLAG_NPC: u32 = 1 << 11;
pub const FLAG_PROMOTED: u32 = 1 << 12;
pub const FLAG_FESTIVAL_MOB: u32 = 1 << 13;
pub const FLAG_FESTIVAL_SWARM: u32 = 1 << 14;
pub const FLAG_FESTIVAL_MEMBER: u32 = 1 << 15;
pub const FLAG_WALKING: u32 = 1 << 16;
pub const FLAG_SUMMON: u32 = 1 << 17;

pub const ALL_VALID_FLAGS: u32 = FLAG_ALIVE
    | FLAG_MOVING
    | FLAG_COMBAT
    | FLAG_SEATED
    | FLAG_HOSTILE
    | FLAG_SIEGE_GUARD
    | FLAG_RAID_BOSS
    | FLAG_SILENT_MOVING
    | FLAG_REAL_PLAYER
    | FLAG_TOWN_GUARD
    | FLAG_BOT
    | FLAG_NPC
    | FLAG_PROMOTED
    | FLAG_FESTIVAL_MOB
    | FLAG_FESTIVAL_SWARM
    | FLAG_FESTIVAL_MEMBER
    | FLAG_WALKING
    | FLAG_SUMMON;

/// 64-byte aligned block of 16 hot entities (`16 * 4B = 64B` per f32/u32 column).
/// Kept strictly separate from `FlowField25D` tables so hot combat/movement passes stay L1D-resident.
#[repr(C, align(64))]
#[derive(Clone, Copy, Debug)]
pub struct ActorBlock16 {
    pub entity_id: [u32; LANES],
    pub flags: [u32; LANES],
    pub hp: [f32; LANES],
    pub max_hp: [f32; LANES],
    pub mp: [f32; LANES],
    pub max_mp: [f32; LANES],
    pub cp: [f32; LANES],
    pub max_cp: [f32; LANES],
    pub hp_regen: [f32; LANES],
    pub mp_regen: [f32; LANES],
    pub cp_regen: [f32; LANES],
    pub x: [f32; LANES],
    pub y: [f32; LANES],
    pub z: [f32; LANES],
    pub dest_x: [f32; LANES],
    pub dest_y: [f32; LANES],
    pub dest_z: [f32; LANES],
    pub move_speed: [f32; LANES],
    pub aggro_radius: [f32; LANES],
    pub aggro_eligible_at_ms: [u64; LANES],
    pub lod_tier: [u8; LANES],
    pub phase: [u8; LANES],
}

impl Default for ActorBlock16 {
    fn default() -> Self {
        Self {
            entity_id: [0; LANES],
            flags: [0; LANES],
            hp: [0.0; LANES],
            max_hp: [0.0; LANES],
            mp: [0.0; LANES],
            max_mp: [0.0; LANES],
            cp: [0.0; LANES],
            max_cp: [0.0; LANES],
            hp_regen: [0.0; LANES],
            mp_regen: [0.0; LANES],
            cp_regen: [0.0; LANES],
            x: [0.0; LANES],
            y: [0.0; LANES],
            z: [0.0; LANES],
            dest_x: [0.0; LANES],
            dest_y: [0.0; LANES],
            dest_z: [0.0; LANES],
            move_speed: [0.0; LANES],
            aggro_radius: [0.0; LANES],
            aggro_eligible_at_ms: [0; LANES],
            lod_tier: [0; LANES],
            phase: [0; LANES],
        }
    }
}

pub type FlowSteeringStep = (u32, f32, f32, f32, u32);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EntitySpec {
    pub entity_id: u32,
    pub flags: u32,
    pub hp: f32,
    pub max_hp: f32,
    pub mp: f32,
    pub max_mp: f32,
    pub cp: f32,
    pub max_cp: f32,
    pub hp_regen: f32,
    pub mp_regen: f32,
    pub cp_regen: f32,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub move_speed: f32,
    pub aggro_radius: f32,
    pub aggro_eligible_at_ms: u64,
    pub lod_tier: u8,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EntitySnapshot {
    pub entity_id: u32,
    pub flags: u32,
    pub hp: f32,
    pub max_hp: f32,
    pub mp: f32,
    pub max_mp: f32,
    pub cp: f32,
    pub max_cp: f32,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub dest_x: f32,
    pub dest_y: f32,
    pub dest_z: f32,
    pub move_speed: f32,
    pub aggro_radius: f32,
    pub lod_tier: u8,
}

#[inline]
fn valid_coord(v: f32) -> bool {
    v.is_finite() && v.abs() <= MAX_WORLD_COORD
}

#[inline]
fn valid_non_neg(v: f32) -> bool {
    v.is_finite() && v >= 0.0
}

pub struct HotWorldEngine {
    len: usize,
    blocks: Vec<ActorBlock16>,
    id_to_slot: HashMap<u32, usize>,
    actor_grid: SpatialGrid2D,
    npc_grid: SpatialGrid2D,
    real_players: Vec<u32>,
    scratch_ids: Vec<u32>,
    tick: u64,
}

impl HotWorldEngine {
    pub fn new(cell_size: f64) -> Result<Self, &'static str> {
        if !cell_size.is_finite() || cell_size < MIN_SPATIAL_CELL_SIZE {
            return Err("cell_size must be finite and >= 1.0");
        }
        let actor_grid = SpatialGrid2D::new(cell_size)?;
        let npc_grid = SpatialGrid2D::new(cell_size)?;
        Ok(Self {
            len: 0,
            blocks: Vec::new(),
            id_to_slot: HashMap::new(),
            actor_grid,
            npc_grid,
            real_players: Vec::new(),
            scratch_ids: Vec::with_capacity(128),
            tick: 0,
        })
    }

    pub fn validate_spec(spec: &EntitySpec) -> Result<(), &'static str> {
        if (spec.flags & !ALL_VALID_FLAGS) != 0 {
            return Err("invalid entity flags");
        }
        if (spec.flags & FLAG_NPC) != 0 && (spec.flags & FLAG_REAL_PLAYER) != 0 {
            return Err("entity cannot be both NPC and real player");
        }
        if (spec.lod_tier as usize) >= NUM_TIERS {
            return Err("invalid lod_tier");
        }
        if !valid_coord(spec.x) || !valid_coord(spec.y) || !valid_coord(spec.z) {
            return Err("entity coordinates out of range");
        }
        if !valid_non_neg(spec.hp)
            || !valid_non_neg(spec.max_hp)
            || !valid_non_neg(spec.mp)
            || !valid_non_neg(spec.max_mp)
            || !valid_non_neg(spec.cp)
            || !valid_non_neg(spec.max_cp)
            || !valid_non_neg(spec.hp_regen)
            || !valid_non_neg(spec.mp_regen)
            || !valid_non_neg(spec.cp_regen)
            || !valid_non_neg(spec.move_speed)
            || !valid_non_neg(spec.aggro_radius)
        {
            return Err("entity numeric field must be finite and non-negative");
        }
        Ok(())
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.len
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[inline]
    pub fn block_count(&self) -> usize {
        self.blocks.len()
    }

    #[inline]
    pub fn current_tick(&self) -> u64 {
        self.tick
    }

    #[inline]
    pub fn advance_tick(&mut self) -> u64 {
        self.tick = self.tick.saturating_add(1);
        self.tick
    }

    #[inline]
    pub fn real_player_count(&self) -> usize {
        self.real_players.len()
    }

    pub fn clear(&mut self) {
        self.len = 0;
        self.blocks.clear();
        self.id_to_slot.clear();
        self.actor_grid.clear();
        self.npc_grid.clear();
        self.real_players.clear();
        self.scratch_ids.clear();
    }

    fn sync_real_player_membership(&mut self, entity_id: u32, is_real_player: bool) {
        let pos = self.real_players.iter().position(|&id| id == entity_id);
        match (is_real_player, pos) {
            (true, None) => self.real_players.push(entity_id),
            (false, Some(i)) => {
                self.real_players.swap_remove(i);
            }
            _ => {}
        }
    }

    fn sync_grid_membership(&mut self, entity_id: u32, is_npc: bool, x: f32, y: f32) {
        if is_npc {
            self.actor_grid.remove(entity_id);
            self.npc_grid.upsert(entity_id, x as f64, y as f64);
        } else {
            self.npc_grid.remove(entity_id);
            self.actor_grid.upsert(entity_id, x as f64, y as f64);
        }
    }

    /// Inserts or updates one hot entity in O(1). Rejects invalid flags, non-finite numbers,
    /// negative vitals/speed/aggro, out-of-range coordinates, or invalid LOD tier.
    pub fn upsert_entity(&mut self, spec: EntitySpec) -> Result<bool, &'static str> {
        Self::validate_spec(&spec)?;

        let (slot, is_new) = if let Some(&existing) = self.id_to_slot.get(&spec.entity_id) {
            (existing, false)
        } else {
            if self.len >= MAX_HOT_ENTITIES {
                return Err("hot world entity cap reached");
            }
            let new_slot = self.len;
            if new_slot / LANES >= self.blocks.len() {
                self.blocks.push(ActorBlock16::default());
            }
            self.len += 1;
            self.id_to_slot.insert(spec.entity_id, new_slot);
            (new_slot, true)
        };

        let b = slot / LANES;
        let l = slot % LANES;
        let blk = &mut self.blocks[b];
        blk.entity_id[l] = spec.entity_id;
        blk.flags[l] = spec.flags & !FLAG_MOVING;
        blk.max_hp[l] = spec.max_hp;
        blk.hp[l] = spec.hp.min(spec.max_hp);
        blk.max_mp[l] = spec.max_mp;
        blk.mp[l] = spec.mp.min(spec.max_mp);
        blk.max_cp[l] = spec.max_cp;
        blk.cp[l] = spec.cp.min(spec.max_cp);
        blk.hp_regen[l] = spec.hp_regen;
        blk.mp_regen[l] = spec.mp_regen;
        blk.cp_regen[l] = spec.cp_regen;
        blk.x[l] = spec.x;
        blk.y[l] = spec.y;
        blk.z[l] = spec.z;
        blk.dest_x[l] = spec.x;
        blk.dest_y[l] = spec.y;
        blk.dest_z[l] = spec.z;
        blk.move_speed[l] = spec.move_speed;
        blk.aggro_radius[l] = spec.aggro_radius;
        blk.aggro_eligible_at_ms[l] = spec.aggro_eligible_at_ms;
        blk.lod_tier[l] = spec.lod_tier;
        blk.phase[l] = (spec.entity_id & 31) as u8;

        let is_npc = (spec.flags & FLAG_NPC) != 0;
        let is_real_player = (spec.flags & FLAG_REAL_PLAYER) != 0;
        self.sync_grid_membership(spec.entity_id, is_npc, spec.x, spec.y);
        self.sync_real_player_membership(spec.entity_id, is_real_player);
        Ok(is_new)
    }

    /// Atomically validates every spec and net entity-cap constraint BEFORE mutating world state.
    pub fn upsert_entities_batch(&mut self, specs: &[EntitySpec]) -> Result<usize, &'static str> {
        let mut new_ids: HashSet<u32> = HashSet::new();
        for spec in specs {
            Self::validate_spec(spec)?;
            if !self.id_to_slot.contains_key(&spec.entity_id) {
                new_ids.insert(spec.entity_id);
            }
        }
        if self.len.saturating_add(new_ids.len()) > MAX_HOT_ENTITIES {
            return Err("batch would exceed MAX_HOT_ENTITIES");
        }
        for spec in specs {
            let _ = self.upsert_entity(*spec)?;
        }
        Ok(specs.len())
    }

    /// Removes `entity_id` in strict O(1) via dense AoSoA swap-remove.
    pub fn remove_entity(&mut self, entity_id: u32) -> bool {
        let Some(slot) = self.id_to_slot.remove(&entity_id) else {
            return false;
        };
        self.actor_grid.remove(entity_id);
        self.npc_grid.remove(entity_id);
        self.sync_real_player_membership(entity_id, false);

        let last_slot = self.len - 1;
        if slot != last_slot {
            let lb = last_slot / LANES;
            let ll = last_slot % LANES;
            let moved_id = self.blocks[lb].entity_id[ll];
            let moved_flags = self.blocks[lb].flags[ll];
            let moved_hp = self.blocks[lb].hp[ll];
            let moved_max_hp = self.blocks[lb].max_hp[ll];
            let moved_mp = self.blocks[lb].mp[ll];
            let moved_max_mp = self.blocks[lb].max_mp[ll];
            let moved_cp = self.blocks[lb].cp[ll];
            let moved_max_cp = self.blocks[lb].max_cp[ll];
            let moved_hp_regen = self.blocks[lb].hp_regen[ll];
            let moved_mp_regen = self.blocks[lb].mp_regen[ll];
            let moved_cp_regen = self.blocks[lb].cp_regen[ll];
            let moved_x = self.blocks[lb].x[ll];
            let moved_y = self.blocks[lb].y[ll];
            let moved_z = self.blocks[lb].z[ll];
            let moved_dx = self.blocks[lb].dest_x[ll];
            let moved_dy = self.blocks[lb].dest_y[ll];
            let moved_dz = self.blocks[lb].dest_z[ll];
            let moved_spd = self.blocks[lb].move_speed[ll];
            let moved_aggro = self.blocks[lb].aggro_radius[ll];
            let moved_elig = self.blocks[lb].aggro_eligible_at_ms[ll];
            let moved_tier = self.blocks[lb].lod_tier[ll];
            let moved_phase = self.blocks[lb].phase[ll];

            let db = slot / LANES;
            let dl = slot % LANES;
            let dst = &mut self.blocks[db];
            dst.entity_id[dl] = moved_id;
            dst.flags[dl] = moved_flags;
            dst.hp[dl] = moved_hp;
            dst.max_hp[dl] = moved_max_hp;
            dst.mp[dl] = moved_mp;
            dst.max_mp[dl] = moved_max_mp;
            dst.cp[dl] = moved_cp;
            dst.max_cp[dl] = moved_max_cp;
            dst.hp_regen[dl] = moved_hp_regen;
            dst.mp_regen[dl] = moved_mp_regen;
            dst.cp_regen[dl] = moved_cp_regen;
            dst.x[dl] = moved_x;
            dst.y[dl] = moved_y;
            dst.z[dl] = moved_z;
            dst.dest_x[dl] = moved_dx;
            dst.dest_y[dl] = moved_dy;
            dst.dest_z[dl] = moved_dz;
            dst.move_speed[dl] = moved_spd;
            dst.aggro_radius[dl] = moved_aggro;
            dst.aggro_eligible_at_ms[dl] = moved_elig;
            dst.lod_tier[dl] = moved_tier;
            dst.phase[dl] = moved_phase;

            self.id_to_slot.insert(moved_id, slot);
        }

        // Clear vacated trailing lane so no stale flags remain.
        let lb = last_slot / LANES;
        let ll = last_slot % LANES;
        self.blocks[lb].entity_id[ll] = 0;
        self.blocks[lb].flags[ll] = 0;
        self.len -= 1;

        let needed_blocks = self.len.div_ceil(LANES);
        while self.blocks.len() > needed_blocks {
            self.blocks.pop();
        }
        true
    }

    pub fn get_entity(&self, entity_id: u32) -> Option<EntitySnapshot> {
        let &slot = self.id_to_slot.get(&entity_id)?;
        let blk = &self.blocks[slot / LANES];
        let l = slot % LANES;
        Some(EntitySnapshot {
            entity_id: blk.entity_id[l],
            flags: blk.flags[l],
            hp: blk.hp[l],
            max_hp: blk.max_hp[l],
            mp: blk.mp[l],
            max_mp: blk.max_mp[l],
            cp: blk.cp[l],
            max_cp: blk.max_cp[l],
            x: blk.x[l],
            y: blk.y[l],
            z: blk.z[l],
            dest_x: blk.dest_x[l],
            dest_y: blk.dest_y[l],
            dest_z: blk.dest_z[l],
            move_speed: blk.move_speed[l],
            aggro_radius: blk.aggro_radius[l],
            lod_tier: blk.lod_tier[l],
        })
    }

    pub fn set_position(&mut self, entity_id: u32, x: f32, y: f32, z: f32) -> bool {
        if !valid_coord(x) || !valid_coord(y) || !valid_coord(z) {
            return false;
        }
        let Some(&slot) = self.id_to_slot.get(&entity_id) else {
            return false;
        };
        let blk = &mut self.blocks[slot / LANES];
        let l = slot % LANES;
        blk.x[l] = x;
        blk.y[l] = y;
        blk.z[l] = z;
        let is_npc = (blk.flags[l] & FLAG_NPC) != 0;
        self.sync_grid_membership(entity_id, is_npc, x, y);
        true
    }

    pub fn set_destination(
        &mut self,
        entity_id: u32,
        dest_x: f32,
        dest_y: f32,
        dest_z: f32,
        speed: f32,
    ) -> bool {
        if !valid_coord(dest_x)
            || !valid_coord(dest_y)
            || !valid_coord(dest_z)
            || !valid_non_neg(speed)
        {
            return false;
        }
        let Some(&slot) = self.id_to_slot.get(&entity_id) else {
            return false;
        };
        let blk = &mut self.blocks[slot / LANES];
        let l = slot % LANES;
        blk.dest_x[l] = dest_x;
        blk.dest_y[l] = dest_y;
        blk.dest_z[l] = dest_z;
        blk.move_speed[l] = speed;
        if speed > 0.0 && (blk.flags[l] & FLAG_ALIVE) != 0 {
            blk.flags[l] |= FLAG_MOVING;
        } else {
            blk.flags[l] &= !FLAG_MOVING;
        }
        true
    }

    pub fn stop_movement(&mut self, entity_id: u32) -> bool {
        let Some(&slot) = self.id_to_slot.get(&entity_id) else {
            return false;
        };
        let blk = &mut self.blocks[slot / LANES];
        let l = slot % LANES;
        blk.dest_x[l] = blk.x[l];
        blk.dest_y[l] = blk.y[l];
        blk.dest_z[l] = blk.z[l];
        blk.flags[l] &= !FLAG_MOVING;
        true
    }

    pub fn set_flags(&mut self, entity_id: u32, flags: u32) -> bool {
        if (flags & !ALL_VALID_FLAGS) != 0 {
            return false;
        }
        if (flags & FLAG_NPC) != 0 && (flags & FLAG_REAL_PLAYER) != 0 {
            return false;
        }
        let Some(&slot) = self.id_to_slot.get(&entity_id) else {
            return false;
        };
        let (x, y) = {
            let blk = &mut self.blocks[slot / LANES];
            let l = slot % LANES;
            blk.flags[l] = flags;
            if (flags & FLAG_ALIVE) == 0 {
                blk.flags[l] &= !FLAG_MOVING;
            }
            (blk.x[l], blk.y[l])
        };
        self.sync_grid_membership(entity_id, (flags & FLAG_NPC) != 0, x, y);
        self.sync_real_player_membership(entity_id, (flags & FLAG_REAL_PLAYER) != 0);
        true
    }

    #[allow(clippy::too_many_arguments)]
    pub fn set_vitals(
        &mut self,
        entity_id: u32,
        hp: f32,
        max_hp: f32,
        mp: f32,
        max_mp: f32,
        cp: f32,
        max_cp: f32,
    ) -> bool {
        if !valid_non_neg(hp)
            || !valid_non_neg(max_hp)
            || !valid_non_neg(mp)
            || !valid_non_neg(max_mp)
            || !valid_non_neg(cp)
            || !valid_non_neg(max_cp)
        {
            return false;
        }
        let Some(&slot) = self.id_to_slot.get(&entity_id) else {
            return false;
        };
        let blk = &mut self.blocks[slot / LANES];
        let l = slot % LANES;
        blk.max_hp[l] = max_hp;
        blk.hp[l] = hp.min(max_hp);
        blk.max_mp[l] = max_mp;
        blk.mp[l] = mp.min(max_mp);
        blk.max_cp[l] = max_cp;
        blk.cp[l] = cp.min(max_cp);
        true
    }

    pub fn set_regen(
        &mut self,
        entity_id: u32,
        hp_regen: f32,
        mp_regen: f32,
        cp_regen: f32,
    ) -> bool {
        if !valid_non_neg(hp_regen) || !valid_non_neg(mp_regen) || !valid_non_neg(cp_regen) {
            return false;
        }
        let Some(&slot) = self.id_to_slot.get(&entity_id) else {
            return false;
        };
        let blk = &mut self.blocks[slot / LANES];
        let l = slot % LANES;
        blk.hp_regen[l] = hp_regen;
        blk.mp_regen[l] = mp_regen;
        blk.cp_regen[l] = cp_regen;
        true
    }

    /// Reads the current `(hp_regen, mp_regen, cp_regen)` per-second rates for `entity_id`.
    #[inline]
    pub fn get_regen(&self, entity_id: u32) -> Option<(f32, f32, f32)> {
        let &slot = self.id_to_slot.get(&entity_id)?;
        let blk = &self.blocks[slot / LANES];
        let l = slot % LANES;
        Some((blk.hp_regen[l], blk.mp_regen[l], blk.cp_regen[l]))
    }

    pub fn set_aggro_state(
        &mut self,
        entity_id: u32,
        aggro_radius: f32,
        aggro_eligible_at_ms: u64,
    ) -> bool {
        if !valid_non_neg(aggro_radius) {
            return false;
        }
        let Some(&slot) = self.id_to_slot.get(&entity_id) else {
            return false;
        };
        let blk = &mut self.blocks[slot / LANES];
        let l = slot % LANES;
        blk.aggro_radius[l] = aggro_radius;
        blk.aggro_eligible_at_ms[l] = aggro_eligible_at_ms;
        true
    }

    #[inline]
    pub fn aggro_eligible_at_ms(&self, entity_id: u32) -> Option<u64> {
        let &slot = self.id_to_slot.get(&entity_id)?;
        Some(self.blocks[slot / LANES].aggro_eligible_at_ms[slot % LANES])
    }

    /// Single-pass AoSoA-16 vitals regeneration across all alive entities.
    /// When `respect_multi_rate` is `true`, each due entity integrates over its exact
    /// `dt_sec * period_for_tier(lod_tier)` interval so all tiers converge identically.
    /// Computes in `f64` and guards `regen > 0.0` so huge `dt_sec` never produces `0 * Inf = NaN`.
    pub fn step_vitals(&mut self, dt_sec: f32, respect_multi_rate: bool) -> Vec<u32> {
        self.step_vitals_inner(dt_sec, respect_multi_rate, true)
    }

    /// Single-pass AoSoA-16 vitals regeneration across all alive entities except
    /// real players (`FLAG_REAL_PLAYER`) and active player summons/pets (`FLAG_SUMMON`),
    /// so game servers can apply their regen on C4's discrete 3-second interval matching
    /// `StatusUpdate (0x0e)` and `PetStatusUpdate (0xb5)`.
    pub fn step_non_player_vitals(&mut self, dt_sec: f32, respect_multi_rate: bool) -> Vec<u32> {
        self.step_vitals_inner(dt_sec, respect_multi_rate, false)
    }

    /// Advances vitals regeneration for a single alive entity by `dt_sec` seconds,
    /// returning `true` when HP, MP, or CP changed.
    pub fn step_entity_vitals(&mut self, entity_id: u32, dt_sec: f32) -> bool {
        if !dt_sec.is_finite() || dt_sec <= 0.0 {
            return false;
        }
        let Some(&slot) = self.id_to_slot.get(&entity_id) else {
            return false;
        };
        let bi = slot / LANES;
        let l = slot % LANES;
        let blk = &mut self.blocks[bi];
        if (blk.flags[l] & FLAG_ALIVE) == 0 {
            return false;
        }
        Self::step_lane_vitals(blk, l, dt_sec as f64, 1.0)
    }

    fn step_vitals_inner(
        &mut self,
        dt_sec: f32,
        respect_multi_rate: bool,
        include_real_players: bool,
    ) -> Vec<u32> {
        if !dt_sec.is_finite() || dt_sec <= 0.0 || self.len == 0 {
            return Vec::new();
        }
        let mut changed = Vec::new();
        let tick = self.tick;
        let total = self.len;
        let base_dt = dt_sec as f64;
        for (bi, blk) in self.blocks.iter_mut().enumerate() {
            let base = bi * LANES;
            let active = (total - base).min(LANES);
            for l in 0..active {
                let flags = blk.flags[l];
                if (flags & FLAG_ALIVE) == 0 {
                    continue;
                }
                if !include_real_players && (flags & (FLAG_REAL_PLAYER | FLAG_SUMMON)) != 0 {
                    continue;
                }
                let tier_mul = if respect_multi_rate {
                    if !is_tier_due(tick, blk.lod_tier[l], blk.phase[l]) {
                        continue;
                    }
                    period_for_tier(blk.lod_tier[l]) as f64
                } else {
                    1.0
                };
                if Self::step_lane_vitals(blk, l, base_dt, tier_mul) {
                    changed.push(blk.entity_id[l]);
                }
            }
        }
        changed
    }

    #[inline]
    fn step_lane_vitals(blk: &mut ActorBlock16, l: usize, base_dt: f64, tier_mul: f64) -> bool {
        let flags = blk.flags[l];
        // Canonical C4 regeneration posture multiplier:
        // characters regenerate x1.5 seated, x1.1 standing still,
        // x1.0 walking, and x0.7 running; NPCs keep template regen unscaled.
        let state_mul = if (flags & FLAG_NPC) != 0 {
            1.0f64
        } else {
            l2_stat_core::regen_posture_multiplier(
                (flags & FLAG_SEATED) != 0,
                (flags & FLAG_MOVING) != 0,
                (flags & FLAG_WALKING) != 0,
            )
        };
        let step = base_dt * tier_mul * state_mul;
        let old_hp = blk.hp[l];
        let old_mp = blk.mp[l];
        let old_cp = blk.cp[l];

        let next_hp = if blk.hp_regen[l] > 0.0 {
            ((old_hp as f64) + (blk.hp_regen[l] as f64) * step).min(blk.max_hp[l] as f64) as f32
        } else {
            old_hp
        };
        let next_mp = if blk.mp_regen[l] > 0.0 {
            ((old_mp as f64) + (blk.mp_regen[l] as f64) * step).min(blk.max_mp[l] as f64) as f32
        } else {
            old_mp
        };
        let next_cp = if blk.cp_regen[l] > 0.0 {
            ((old_cp as f64) + (blk.cp_regen[l] as f64) * step).min(blk.max_cp[l] as f64) as f32
        } else {
            old_cp
        };

        if next_hp != old_hp || next_mp != old_mp || next_cp != old_cp {
            blk.hp[l] = next_hp;
            blk.mp[l] = next_mp;
            blk.cp[l] = next_cp;
            true
        } else {
            false
        }
    }

    /// Single-pass AoSoA-16 linear movement interpolation across all moving alive entities.
    /// When `respect_multi_rate` is `true`, each due entity integrates over its exact
    /// `dt_sec * period_for_tier(lod_tier)` interval so travel speed is invariant across tiers.
    /// Updates spatial grids ONLY for entities that moved, and returns arrived entity IDs.
    pub fn step_movement(&mut self, dt_sec: f32, respect_multi_rate: bool) -> Vec<u32> {
        if !dt_sec.is_finite() || dt_sec <= 0.0 || self.len == 0 {
            return Vec::new();
        }
        let mut arrived = Vec::new();
        let mut moved_grid: Vec<(u32, bool, f32, f32)> = Vec::new();
        let tick = self.tick;
        let total = self.len;
        let base_dt = dt_sec as f64;

        for (bi, blk) in self.blocks.iter_mut().enumerate() {
            let base = bi * LANES;
            let active = (total - base).min(LANES);
            for l in 0..active {
                let flags = blk.flags[l];
                if (flags & (FLAG_ALIVE | FLAG_MOVING)) != (FLAG_ALIVE | FLAG_MOVING) {
                    continue;
                }
                let tier_mul = if respect_multi_rate {
                    if !is_tier_due(tick, blk.lod_tier[l], blk.phase[l]) {
                        continue;
                    }
                    period_for_tier(blk.lod_tier[l]) as f64
                } else {
                    1.0
                };
                let spd = blk.move_speed[l];
                if spd <= 0.0 {
                    blk.flags[l] &= !FLAG_MOVING;
                    continue;
                }
                let dx = (blk.dest_x[l] - blk.x[l]) as f64;
                let dy = (blk.dest_y[l] - blk.y[l]) as f64;
                let dz = (blk.dest_z[l] - blk.z[l]) as f64;
                let dist = (dx * dx + dy * dy + dz * dz).sqrt();
                let step = (spd as f64) * base_dt * tier_mul;

                if dist <= 1e-6 || step >= dist {
                    blk.x[l] = blk.dest_x[l];
                    blk.y[l] = blk.dest_y[l];
                    blk.z[l] = blk.dest_z[l];
                    blk.flags[l] &= !FLAG_MOVING;
                    arrived.push(blk.entity_id[l]);
                } else {
                    let ratio = step / dist;
                    blk.x[l] = ((blk.x[l] as f64) + dx * ratio) as f32;
                    blk.y[l] = ((blk.y[l] as f64) + dy * ratio) as f32;
                    blk.z[l] = ((blk.z[l] as f64) + dz * ratio) as f32;
                }
                moved_grid.push((
                    blk.entity_id[l],
                    (flags & FLAG_NPC) != 0,
                    blk.x[l],
                    blk.y[l],
                ));
            }
        }

        for (id, is_npc, x, y) in moved_grid {
            self.sync_grid_membership(id, is_npc, x, y);
        }
        arrived
    }

    /// Coarse-grained C4 auto-aggro candidate sweep matching `NpcAggro.js` numeric rules:
    /// checks every alive non-NPC actor against nearby hostile NPCs in `npc_grid`.
    /// Returns deterministic sorted `(actor_id, npc_id)` pairs ready for engagement.
    pub fn sweep_aggro(
        &mut self,
        now_ms: u64,
        scan_radius: f32,
        max_z_diff: f32,
        silent_guard_radius: f32,
    ) -> Vec<(u32, u32)> {
        self.sweep_aggro_with_los(now_ms, scan_radius, max_z_diff, silent_guard_radius, |_, _| true)
    }

    /// Auto-aggro sweep with festival gating (`FLAG_FESTIVAL_MOB`, `FLAG_FESTIVAL_MEMBER`,
    /// `FLAG_FESTIVAL_SWARM`) and a caller-supplied line-of-sight predicate.
    ///
    /// `has_los(actor_id, npc_id)` is invoked only after all cheap flag, grace,
    /// range, height, and Silent Move checks pass.
    pub fn sweep_aggro_with_los<F>(
        &mut self,
        now_ms: u64,
        scan_radius: f32,
        max_z_diff: f32,
        silent_guard_radius: f32,
        mut has_los: F,
    ) -> Vec<(u32, u32)>
    where
        F: FnMut(u32, u32) -> bool,
    {
        self.sweep_aggro_with_los_coords(
            now_ms,
            scan_radius,
            max_z_diff,
            silent_guard_radius,
            |actor_id, _, npc_id, _| has_los(actor_id, npc_id),
        )
    }

    /// Zero-allocation variant of `sweep_aggro_with_los` passing actor and NPC
    /// world coordinates directly to `has_los(actor_id, actor_pos, npc_id, npc_pos)`.
    pub fn sweep_aggro_with_los_coords<F>(
        &mut self,
        now_ms: u64,
        scan_radius: f32,
        max_z_diff: f32,
        silent_guard_radius: f32,
        mut has_los: F,
    ) -> Vec<(u32, u32)>
    where
        F: FnMut(u32, (f32, f32, f32), u32, (f32, f32, f32)) -> bool,
    {
        if !valid_non_neg(scan_radius)
            || !valid_non_neg(max_z_diff)
            || !valid_non_neg(silent_guard_radius)
            || self.len == 0
        {
            return Vec::new();
        }
        let silent_guard_sq = (silent_guard_radius as f64) * (silent_guard_radius as f64);
        let max_z = max_z_diff as f64;
        let scan_r = scan_radius as f64;
        let total = self.len;
        let mut pairs = Vec::new();

        for bi in 0..self.blocks.len() {
            let base = bi * LANES;
            let active = (total - base).min(LANES);
            for l in 0..active {
                let flags = self.blocks[bi].flags[l];
                if (flags & FLAG_ALIVE) == 0 || (flags & FLAG_NPC) != 0 {
                    continue;
                }
                let actor_id = self.blocks[bi].entity_id[l];
                let ax_f = self.blocks[bi].x[l];
                let ay_f = self.blocks[bi].y[l];
                let az_f = self.blocks[bi].z[l];
                let ax = ax_f as f64;
                let ay = ay_f as f64;
                let az = az_f as f64;
                let silent = (flags & FLAG_SILENT_MOVING) != 0;
                let festival_member = (flags & FLAG_FESTIVAL_MEMBER) != 0;

                self.npc_grid
                    .query_radius_into(ax, ay, scan_r, &mut self.scratch_ids);

                for &npc_id in &self.scratch_ids {
                    let Some(&nslot) = self.id_to_slot.get(&npc_id) else {
                        continue;
                    };
                    let nblk = &self.blocks[nslot / LANES];
                    let nl = nslot % LANES;
                    let nflags = nblk.flags[nl];
                    // Must be alive, hostile, not a town guard, not already in combat, and past spawn grace.
                    if (nflags & (FLAG_ALIVE | FLAG_HOSTILE)) != (FLAG_ALIVE | FLAG_HOSTILE)
                        || (nflags & (FLAG_COMBAT | FLAG_TOWN_GUARD)) != 0
                        || !spawn_aggro_eligible_with_delay(
                            nblk.aggro_eligible_at_ms[nl],
                            now_ms,
                            0,
                        )
                    {
                        continue;
                    }
                    let mut range = nblk.aggro_radius[nl] as f64;
                    if (nflags & FLAG_FESTIVAL_MOB) != 0 {
                        if !festival_member {
                            continue;
                        }
                        if (nflags & FLAG_FESTIVAL_SWARM) != 0 {
                            range = FESTIVAL_SWARM_AGGRO_RANGE;
                        }
                    }
                    if range <= 0.0 {
                        continue;
                    }
                    let nx_f = nblk.x[nl];
                    let ny_f = nblk.y[nl];
                    let nz_f = nblk.z[nl];
                    let dx = (nx_f as f64) - ax;
                    let dy = (ny_f as f64) - ay;
                    let dz = (nz_f as f64) - az;
                    let horiz_sq = dx * dx + dy * dy;
                    let siege_guard = (nflags & FLAG_SIEGE_GUARD) != 0;
                    if siege_guard {
                        if horiz_sq + dz * dz > range * range {
                            continue;
                        }
                    } else if horiz_sq > range * range || dz.abs() > max_z {
                        continue;
                    }
                    if silent
                        && (nflags & FLAG_RAID_BOSS) == 0
                        && (!siege_guard || horiz_sq > silent_guard_sq)
                    {
                        continue;
                    }
                    if !has_los(actor_id, (ax_f, ay_f, az_f), npc_id, (nx_f, ny_f, nz_f)) {
                        continue;
                    }
                    pairs.push((actor_id, npc_id));
                }
            }
        }
        pairs.sort_unstable();
        pairs
    }

    /// Evaluates distance-to-nearest-real-player and updates `lod_tier` for all tracked bots.
    /// Returns `(entity_id, tier, nearest_dist)` where `nearest_dist` is `f64::INFINITY` if no
    /// alive real players are online.
    pub fn evaluate_lod(
        &mut self,
        full_enter: f32,
        full_exit: f32,
        mid_radius: f32,
        vis_radius: f32,
        keep_hot_radius: f32,
    ) -> Result<Vec<(u32, u8, f64)>, &'static str> {
        if !valid_non_neg(full_enter)
            || !valid_non_neg(full_exit)
            || !valid_non_neg(mid_radius)
            || !valid_non_neg(vis_radius)
            || !valid_non_neg(keep_hot_radius)
        {
            return Err("LOD radii must be finite and non-negative");
        }
        // Snapshot alive real-player positions once into a tiny dense buffer.
        let mut players: Vec<(f64, f64)> = Vec::with_capacity(self.real_players.len());
        for &pid in &self.real_players {
            if let Some(&pslot) = self.id_to_slot.get(&pid) {
                let pblk = &self.blocks[pslot / LANES];
                let pl = pslot % LANES;
                if (pblk.flags[pl] & FLAG_ALIVE) != 0 {
                    players.push((pblk.x[pl] as f64, pblk.y[pl] as f64));
                }
            }
        }

        let mut results = Vec::new();
        self.evaluate_lod_inner(
            &players,
            full_enter,
            full_exit,
            mid_radius,
            vis_radius,
            keep_hot_radius,
            Some(&mut results),
        );
        Ok(results)
    }

    /// Zero-allocation variant of [`Self::evaluate_lod`] that updates every bot's
    /// `lod_tier` in place without allocating or returning a result vector.
    pub fn update_lod_tiers(
        &mut self,
        full_enter: f32,
        full_exit: f32,
        mid_radius: f32,
        vis_radius: f32,
        keep_hot_radius: f32,
    ) -> Result<(), &'static str> {
        if !valid_non_neg(full_enter)
            || !valid_non_neg(full_exit)
            || !valid_non_neg(mid_radius)
            || !valid_non_neg(vis_radius)
            || !valid_non_neg(keep_hot_radius)
        {
            return Err("LOD radii must be finite and non-negative");
        }
        let mut players: Vec<(f64, f64)> = Vec::with_capacity(self.real_players.len());
        for &pid in &self.real_players {
            if let Some(&pslot) = self.id_to_slot.get(&pid) {
                let pblk = &self.blocks[pslot / LANES];
                let pl = pslot % LANES;
                if (pblk.flags[pl] & FLAG_ALIVE) != 0 {
                    players.push((pblk.x[pl] as f64, pblk.y[pl] as f64));
                }
            }
        }
        self.evaluate_lod_inner(
            &players,
            full_enter,
            full_exit,
            mid_radius,
            vis_radius,
            keep_hot_radius,
            None,
        );
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn evaluate_lod_inner(
        &mut self,
        players: &[(f64, f64)],
        full_enter: f32,
        full_exit: f32,
        mid_radius: f32,
        vis_radius: f32,
        keep_hot_radius: f32,
        mut out: Option<&mut Vec<(u32, u8, f64)>>,
    ) {
        let total = self.len;
        for (bi, blk) in self.blocks.iter_mut().enumerate() {
            let base = bi * LANES;
            let active = (total - base).min(LANES);
            for l in 0..active {
                let flags = blk.flags[l];
                if (flags & FLAG_BOT) == 0 {
                    continue;
                }
                let bx = blk.x[l] as f64;
                let by = blk.y[l] as f64;
                let mut best_sq = f64::INFINITY;
                for &(px, py) in players {
                    let dx = bx - px;
                    let dy = by - py;
                    let d2 = dx * dx + dy * dy;
                    if d2 < best_sq {
                        best_sq = d2;
                    }
                }
                let nearest = if best_sq.is_finite() {
                    best_sq.sqrt()
                } else {
                    f64::INFINITY
                };
                let tier = assign_lod_tier(
                    nearest,
                    blk.lod_tier[l],
                    (flags & FLAG_COMBAT) != 0,
                    (flags & FLAG_PROMOTED) != 0,
                    full_enter as f64,
                    full_exit as f64,
                    mid_radius as f64,
                    vis_radius as f64,
                    keep_hot_radius as f64,
                );
                blk.lod_tier[l] = tier;
                if let Some(results) = out.as_deref_mut() {
                    results.push((blk.entity_id[l], tier, nearest));
                }
            }
        }
    }

    /// Cache-isolated 2.5D siege flow steering: keeps `FlowField25D` completely separate from
    /// `ActorBlock16` arrays, samples O(1) next-cell steering for `entity_ids`, and sets their
    /// movement destinations cleanly. Returns `(entity_id, next_x, next_y, next_z, dist_to_goal)`.
    #[allow(clippy::too_many_arguments)]
    pub fn steer_from_flow_field(
        &mut self,
        flow: &FlowField25D,
        origin_x: f32,
        origin_y: f32,
        cell_size: f32,
        layer_zs: &[f32],
        entity_ids: &[u32],
        speed_override: Option<f32>,
    ) -> Result<Vec<FlowSteeringStep>, &'static str> {
        if !valid_coord(origin_x) || !valid_coord(origin_y) {
            return Err("flow origin coordinates out of range");
        }
        if !cell_size.is_finite() || cell_size <= 0.0 || !(1.0 / cell_size).is_finite() {
            return Err("cell_size must be finite and positive");
        }
        if layer_zs.len() != flow.layers() || layer_zs.iter().any(|&z| !valid_coord(z)) {
            return Err("layer_zs length must match flow layers with valid finite Z coordinates");
        }
        if let Some(spd) = speed_override {
            if !valid_non_neg(spd) {
                return Err("speed_override must be finite and non-negative");
            }
        }

        let w = flow.width();
        let h = flow.height();
        let inv_cell = 1.0f64 / (cell_size as f64);
        let mut out = Vec::new();

        for &id in entity_ids {
            let Some(&slot) = self.id_to_slot.get(&id) else {
                continue;
            };
            let blk = &mut self.blocks[slot / LANES];
            let l = slot % LANES;
            if (blk.flags[l] & FLAG_ALIVE) == 0 {
                continue;
            }
            let cx_f = (((blk.x[l] as f64) - (origin_x as f64)) * inv_cell).floor();
            let cy_f = (((blk.y[l] as f64) - (origin_y as f64)) * inv_cell).floor();
            if cx_f < 0.0 || cy_f < 0.0 || cx_f >= w as f64 || cy_f >= h as f64 {
                continue;
            }
            let cx = cx_f as usize;
            let cy = cy_f as usize;

            // Pick the Z layer closest to entity's current Z.
            let mut best_layer = 0usize;
            let mut best_dz = f32::INFINITY;
            let cur_z = blk.z[l];
            for (li, &lz) in layer_zs.iter().enumerate() {
                let dz = (lz - cur_z).abs();
                if dz < best_dz {
                    best_dz = dz;
                    best_layer = li;
                }
            }

            let Some((dx, dy, dl, dist_to_goal)) = flow.sample(best_layer, cx, cy) else {
                continue;
            };
            let next_cx = (cx as isize) + (dx as isize);
            let next_cy = (cy as isize) + (dy as isize);
            let next_l = (best_layer as isize) + (dl as isize);
            if next_cx < 0
                || next_cx >= w as isize
                || next_cy < 0
                || next_cy >= h as isize
                || next_l < 0
                || next_l >= layer_zs.len() as isize
            {
                continue;
            }
            let next_x = origin_x + ((next_cx as f32) + 0.5) * cell_size;
            let next_y = origin_y + ((next_cy as f32) + 0.5) * cell_size;
            let next_z = layer_zs[next_l as usize];
            if !valid_coord(next_x) || !valid_coord(next_y) || !valid_coord(next_z) {
                continue;
            }
            let spd = speed_override.unwrap_or(blk.move_speed[l]);
            blk.dest_x[l] = next_x;
            blk.dest_y[l] = next_y;
            blk.dest_z[l] = next_z;
            blk.move_speed[l] = spd;
            if spd > 0.0 && dist_to_goal > 0 {
                blk.flags[l] |= FLAG_MOVING;
            } else {
                blk.flags[l] &= !FLAG_MOVING;
            }
            blk.lod_tier[l] = TIER_FULL_32HZ;
            out.push((id, next_x, next_y, next_z, dist_to_goal));
        }
        Ok(out)
    }

    pub fn query_npcs_in_radius(&mut self, x: f64, y: f64, radius: f64) -> Vec<u32> {
        self.npc_grid.query_radius(x, y, radius)
    }

    /// Reuse the caller's buffer for repeated area queries on one world tick.
    pub fn query_npcs_in_radius_into(&self, x: f64, y: f64, radius: f64, out: &mut Vec<u32>) {
        self.npc_grid.query_radius_into(x, y, radius, out);
    }

    pub fn query_actors_in_radius(&mut self, x: f64, y: f64, radius: f64) -> Vec<u32> {
        self.actor_grid.query_radius(x, y, radius)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use l2_spatial_core::{FF_EAST, FF_NORTH, FF_SOUTH, FF_WEST};

    fn make_bot(id: u32, x: f32, y: f32, z: f32) -> EntitySpec {
        EntitySpec {
            entity_id: id,
            flags: FLAG_ALIVE | FLAG_BOT,
            hp: 500.0,
            max_hp: 1000.0,
            mp: 200.0,
            max_mp: 500.0,
            cp: 100.0,
            max_cp: 300.0,
            hp_regen: 10.0,
            mp_regen: 5.0,
            cp_regen: 4.0,
            x,
            y,
            z,
            move_speed: 180.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        }
    }

    fn make_mob(id: u32, x: f32, y: f32, z: f32, aggro: f32, extra_flags: u32) -> EntitySpec {
        EntitySpec {
            entity_id: id,
            flags: FLAG_ALIVE | FLAG_NPC | FLAG_HOSTILE | extra_flags,
            hp: 1500.0,
            max_hp: 1500.0,
            mp: 0.0,
            max_mp: 0.0,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: 0.0,
            mp_regen: 0.0,
            cp_regen: 0.0,
            x,
            y,
            z,
            move_speed: 140.0,
            aggro_radius: aggro,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        }
    }

    #[test]
    fn aosoa16_alignment_and_o1_swap_remove_preserve_all_remaining_entities() {
        assert_eq!(std::mem::align_of::<ActorBlock16>(), 64);
        let mut world = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        for i in 1..=35u32 {
            assert!(world.upsert_entity(make_bot(i, (i as f32) * 100.0, 0.0, -3000.0)).unwrap());
        }
        assert_eq!(world.len(), 35);
        assert_eq!(world.block_count(), 3);
        assert_eq!((world.blocks.as_ptr() as usize) % 64, 0);

        // Remove from first block (swaps entity 35 into slot 0).
        assert!(world.remove_entity(1));
        assert!(!world.remove_entity(1));
        assert_eq!(world.len(), 34);
        assert!(world.get_entity(1).is_none());
        let moved = world.get_entity(35).unwrap();
        assert_eq!(moved.x, 3500.0);
        assert_eq!(world.query_actors_in_radius(3500.0, 0.0, 10.0), vec![35]);
        assert_eq!(world.query_actors_in_radius(100.0, 0.0, 10.0), Vec::<u32>::new());

        // Drain all remaining entities and ensure blocks shrink to 0 cleanly.
        for i in 2..=35u32 {
            assert!(world.remove_entity(i));
        }
        assert!(world.is_empty());
        assert_eq!(world.block_count(), 0);
    }

    #[test]
    fn vitals_regen_and_movement_interpolation_with_multi_rate() {
        let mut world = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut seated = make_bot(1, 0.0, 0.0, 0.0);
        seated.flags |= FLAG_SEATED;
        world.upsert_entity(seated).unwrap();
        world.upsert_entity(make_bot(2, 0.0, 0.0, 0.0)).unwrap();

        let changed = world.step_vitals(2.0, false);
        assert_eq!(changed, vec![1, 2]);
        // C4 posture multiplier: seated x1.5 (500 + 10*2*1.5 = 530), idle standing
        // still x1.1 (500 + 10*2*1.1 = 522).
        assert_eq!(world.get_entity(1).unwrap().hp, 530.0);
        assert_eq!(world.get_entity(2).unwrap().hp, 522.0);

        // Movement interpolation arrives cleanly and updates spatial grid.
        assert!(world.set_destination(2, 360.0, 0.0, 0.0, 180.0));
        assert!(world.step_movement(1.0, false).is_empty());
        assert!((world.get_entity(2).unwrap().x - 180.0).abs() < 1e-3);
        let arrived = world.step_movement(1.0, false);
        assert_eq!(arrived, vec![2]);
        let snap = world.get_entity(2).unwrap();
        assert_eq!(snap.x, 360.0);
        assert_eq!(snap.flags & FLAG_MOVING, 0);
        assert_eq!(world.query_actors_in_radius(360.0, 0.0, 5.0), vec![2]);

        // Real 32-tick Multi-Rate parity test: all 6 tiers (32/16/8/4/2/1 Hz) must accumulate
        // identical regen and identical travel distance over a full 32-tick (1.0 s) cycle!
        let mut mr_world = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        for tier in 0..NUM_TIERS as u8 {
            let mut b = make_bot(100 + tier as u32, 0.0, 0.0, 0.0);
            b.hp = 100.0;
            b.max_hp = 1000.0;
            b.hp_regen = 32.0;
            b.mp = 50.0;
            b.max_mp = 500.0;
            b.mp_regen = 16.0;
            b.lod_tier = tier;
            mr_world.upsert_entity(b).unwrap();
            assert!(mr_world.set_destination(100 + tier as u32, 640.0, 0.0, 0.0, 320.0));
        }
        for _ in 0..32 {
            mr_world.step_vitals(crate::multi_rate::BASE_DT_SEC, true);
            mr_world.step_movement(crate::multi_rate::BASE_DT_SEC, true);
            mr_world.advance_tick();
        }
        for tier in 0..NUM_TIERS as u8 {
            let s = mr_world.get_entity(100 + tier as u32).unwrap();
            // The bots are moving during the regen window, so the C4 moving
            // state multiplier x0.7 applies (100 + 32*1.0*0.7 = 122.4,
            // 50 + 16*1.0*0.7 = 61.2).
            assert!((s.hp - 122.4).abs() < 1e-3, "tier {tier} hp parity failed: {}", s.hp);
            assert!((s.mp - 61.2).abs() < 1e-3, "tier {tier} mp parity failed: {}", s.mp);
            assert!((s.x - 320.0).abs() < 1e-2, "tier {tier} movement parity failed: {}", s.x);
        }

        // Seated zero-regen entity must NOT heal when dt_sec = f32::MAX (prevents 0.0 * INF = NaN heal).
        let mut zero_regen = make_bot(200, 0.0, 0.0, 0.0);
        zero_regen.flags |= FLAG_SEATED;
        zero_regen.hp = 1.0;
        zero_regen.mp = 1.0;
        zero_regen.cp = 1.0;
        zero_regen.hp_regen = 0.0;
        zero_regen.mp_regen = 0.0;
        zero_regen.cp_regen = 0.0;
        mr_world.upsert_entity(zero_regen).unwrap();
        let changed_huge = mr_world.step_vitals(f32::MAX, false);
        assert!(!changed_huge.contains(&200));
        let zsnap = mr_world.get_entity(200).unwrap();
        assert_eq!(zsnap.hp, 1.0);
        assert_eq!(zsnap.mp, 1.0);
        assert_eq!(zsnap.cp, 1.0);
    }

    #[test]
    fn regen_state_multiplier_matches_c4_posture_and_npc_exemption() {
        let mut world = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut idle = make_bot(1, 0.0, 0.0, 0.0);
        idle.hp_regen = 100.0;
        idle.mp_regen = 0.0;
        idle.cp_regen = 0.0;
        world.upsert_entity(idle).unwrap();

        let mut seated = make_bot(2, 0.0, 0.0, 0.0);
        seated.hp_regen = 100.0;
        seated.mp_regen = 0.0;
        seated.cp_regen = 0.0;
        seated.flags |= FLAG_SEATED;
        world.upsert_entity(seated).unwrap();

        let mut moving = make_bot(3, 0.0, 0.0, 0.0);
        moving.hp_regen = 100.0;
        moving.mp_regen = 0.0;
        moving.cp_regen = 0.0;
        world.upsert_entity(moving).unwrap();
        assert!(world.set_destination(3, 5000.0, 0.0, 0.0, 100.0));

        let mut walking = make_bot(6, 0.0, 0.0, 0.0);
        walking.hp_regen = 100.0;
        walking.mp_regen = 0.0;
        walking.cp_regen = 0.0;
        walking.flags |= FLAG_WALKING;
        world.upsert_entity(walking).unwrap();
        assert!(world.set_destination(6, 5000.0, 0.0, 0.0, 60.0));

        // NPCs keep their explicit template regeneration (no posture scaling).
        let mut npc = make_mob(4, 0.0, 0.0, 0.0, 0.0, 0);
        npc.hp_regen = 100.0;
        npc.hp = 500.0;
        npc.max_hp = 1000.0;
        world.upsert_entity(npc).unwrap();
        let mut seated_npc = make_mob(5, 0.0, 0.0, 0.0, 0.0, 0);
        seated_npc.hp_regen = 100.0;
        seated_npc.hp = 500.0;
        seated_npc.max_hp = 1000.0;
        seated_npc.flags |= FLAG_SEATED;
        world.upsert_entity(seated_npc).unwrap();

        let changed = world.step_vitals(1.0, false);
        assert_eq!(changed, vec![1, 2, 3, 6, 4, 5]);
        assert_eq!(world.get_entity(1).unwrap().hp, 610.0, "idle character x1.1");
        assert_eq!(world.get_entity(2).unwrap().hp, 650.0, "seated character x1.5");
        assert_eq!(world.get_entity(3).unwrap().hp, 570.0, "running character x0.7");
        assert_eq!(world.get_entity(6).unwrap().hp, 600.0, "walking character x1.0");
        assert_eq!(world.get_entity(4).unwrap().hp, 600.0, "idle NPC x1.0");
        assert_eq!(world.get_entity(5).unwrap().hp, 600.0, "seated NPC x1.0");
    }

    #[test]
    fn sweep_aggro_matches_c4_range_z_grace_silent_and_siege_guard_rules() {
        let mut world = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        // Normal bot at (0,0,0), silent bot at (100,0,0).
        world.upsert_entity(make_bot(10, 0.0, 0.0, 0.0)).unwrap();
        let mut silent_bot = make_bot(11, 100.0, 0.0, 0.0);
        silent_bot.flags |= FLAG_SILENT_MOVING;
        world.upsert_entity(silent_bot).unwrap();

        // Mob 100: normal hostile within 500u -> aggros bot 10 only (not silent 11).
        world.upsert_entity(make_mob(100, 300.0, 0.0, 0.0, 500.0, 0)).unwrap();
        // Mob 101: too high Z (+500 > 400) -> no aggro.
        world.upsert_entity(make_mob(101, 100.0, 0.0, 500.0, 500.0, 0)).unwrap();
        // Mob 102: spawn grace not expired -> no aggro at now=5000, aggros at now=10000.
        let mut grace = make_mob(102, 200.0, 0.0, 0.0, 500.0, 0);
        grace.aggro_eligible_at_ms = 10_000;
        world.upsert_entity(grace).unwrap();
        // Mob 103: Raid boss sees through Silent Move!
        world.upsert_entity(make_mob(103, 400.0, 0.0, 0.0, 500.0, FLAG_RAID_BOSS)).unwrap();
        // Mob 104: Siege guard at (200,0,100) sees silent bot 11 within 250u horizontal + 3D range 600.
        world.upsert_entity(make_mob(104, 200.0, 0.0, 100.0, 600.0, FLAG_SIEGE_GUARD)).unwrap();
        // Mob 105: Town guard never auto-aggros normal players in sweep_aggro.
        world.upsert_entity(make_mob(105, 50.0, 0.0, 0.0, 500.0, FLAG_TOWN_GUARD)).unwrap();

        let p1 = world.sweep_aggro(5_000, 1200.0, 400.0, 250.0);
        assert_eq!(p1, vec![(10, 100), (10, 103), (10, 104), (11, 103), (11, 104)]);

        let p2 = world.sweep_aggro(10_000, 1200.0, 400.0, 250.0);
        assert!(p2.contains(&(10, 102)));
        assert!(!p2.contains(&(11, 102)));
        assert!(!p2.iter().any(|&(_, nid)| nid == 101 || nid == 105));
    }

    #[test]
    fn evaluate_lod_and_flow_field_steering_work_end_to_end() {
        let mut world = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut player = make_bot(1, 0.0, 0.0, 0.0);
        player.flags = FLAG_ALIVE | FLAG_REAL_PLAYER;
        world.upsert_entity(player).unwrap();
        world.upsert_entity(make_bot(2, 1000.0, 0.0, 0.0)).unwrap();
        world.upsert_entity(make_bot(3, 5000.0, 0.0, 0.0)).unwrap();

        let mut world_zero_alloc = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        world_zero_alloc.upsert_entity(player).unwrap();
        world_zero_alloc.upsert_entity(make_bot(2, 1000.0, 0.0, 0.0)).unwrap();
        world_zero_alloc.upsert_entity(make_bot(3, 5000.0, 0.0, 0.0)).unwrap();
        world_zero_alloc
            .update_lod_tiers(1500.0, 2000.0, 3500.0, 6000.0, 9000.0)
            .unwrap();
        let lods = world.evaluate_lod(1500.0, 2000.0, 3500.0, 6000.0, 9000.0).unwrap();
        for (eid, tier, _) in &lods {
            assert_eq!(
                world_zero_alloc.get_entity(*eid).unwrap().lod_tier,
                *tier,
                "update_lod_tiers diverged from evaluate_lod for entity {eid}"
            );
        }
        assert_eq!(lods.len(), 2);
        assert_eq!(world.get_entity(2).unwrap().lod_tier, 0);
        assert_eq!(world.get_entity(3).unwrap().lod_tier, 3);

        // FlowField25D 4x1 corridor leading East to (0, 3, 0).
        let nswe = vec![FF_EAST | FF_WEST | FF_NORTH | FF_SOUTH; 4];
        let mut ff = FlowField25D::new(4, 1, 1, nswe).unwrap();
        ff.recompute(0, 3, 0).unwrap();

        world.set_position(2, 16.0, 16.0, -3000.0);
        let steered = world
            .steer_from_flow_field(&ff, 0.0, 0.0, 32.0, &[-3000.0], &[2], Some(200.0))
            .unwrap();
        assert_eq!(steered, vec![(2, 48.0, 16.0, -3000.0, 3)]);
        assert_eq!(world.get_entity(2).unwrap().flags & FLAG_MOVING, FLAG_MOVING);
    }

    #[test]
    fn rejects_invalid_specs_flags_coords_and_non_finite_inputs() {
        let mut world = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut bad_flag = make_bot(1, 0.0, 0.0, 0.0);
        bad_flag.flags = 1 << 30;
        assert!(world.upsert_entity(bad_flag).is_err());

        let mut both = make_bot(1, 0.0, 0.0, 0.0);
        both.flags = FLAG_NPC | FLAG_REAL_PLAYER;
        assert!(world.upsert_entity(both).is_err());

        let mut nan_x = make_bot(1, f32::NAN, 0.0, 0.0);
        assert!(world.upsert_entity(nan_x).is_err());
        nan_x.x = MAX_WORLD_COORD + 2.0;
        assert!(world.upsert_entity(nan_x).is_err());

        let mut neg_hp = make_bot(1, 0.0, 0.0, 0.0);
        neg_hp.hp = -1.0;
        assert!(world.upsert_entity(neg_hp).is_err());

        assert!(world.step_vitals(f32::NAN, false).is_empty());
        assert!(world.step_movement(-1.0, false).is_empty());
        assert!(world.sweep_aggro(0, f32::NAN, 400.0, 250.0).is_empty());
        assert!(world.evaluate_lod(f32::NAN, 2000.0, 3500.0, 6000.0, 9000.0).is_err());
        assert!(world.update_lod_tiers(f32::NAN, 2000.0, 3500.0, 6000.0, 9000.0).is_err());

        // Tiny cell_size that would overflow i32 cell coordinates on valid MAX_WORLD_COORD must reject.
        assert!(HotWorldEngine::new(0.001).is_err());

        // upsert_entities_batch must be strictly atomic: invalid second element leaves world unchanged.
        let mut atomic = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let valid = make_bot(1, 100.0, 100.0, 0.0);
        let mut invalid = make_bot(2, 200.0, 200.0, 0.0);
        invalid.flags = 1 << 30;
        assert!(atomic.upsert_entities_batch(&[valid, invalid]).is_err());
        assert!(atomic.is_empty());
        assert!(atomic.get_entity(1).is_none());
    }

    #[test]
    fn sweep_aggro_with_los_enforces_los_and_festival_gates() {
        let mut world = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let make_npc = |id: u32, flags: u32, x: f32, radius: f32| EntitySpec {
            entity_id: id,
            flags: FLAG_ALIVE | FLAG_NPC | FLAG_HOSTILE | flags,
            hp: 100.0,
            max_hp: 100.0,
            mp: 0.0,
            max_mp: 0.0,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: 0.0,
            mp_regen: 0.0,
            cp_regen: 0.0,
            x,
            y: 0.0,
            z: 0.0,
            move_speed: 0.0,
            aggro_radius: radius,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        };
        let member = EntitySpec {
            flags: FLAG_ALIVE | FLAG_REAL_PLAYER | FLAG_FESTIVAL_MEMBER,
            ..make_bot(1, 0.0, 0.0, 0.0)
        };
        let outsider = EntitySpec {
            flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
            ..make_bot(2, 0.0, 0.0, 0.0)
        };
        // Normal hostile mob in range (id 10).
        world.upsert_entity(make_npc(10, 0, 200.0, 500.0)).unwrap();
        // Normal hostile mob out of range (id 11) — LOS callback must NOT be called.
        world.upsert_entity(make_npc(11, 0, 600.0, 500.0)).unwrap();
        // Festival mob before swarm at 600 (base range 500) — misses even for member.
        world
            .upsert_entity(make_npc(12, FLAG_FESTIVAL_MOB, 600.0, 500.0))
            .unwrap();
        // Festival mob during swarm at 1200 — engages member, skips outsider.
        world
            .upsert_entity(make_npc(
                13,
                FLAG_FESTIVAL_MOB | FLAG_FESTIVAL_SWARM,
                1200.0,
                500.0,
            ))
            .unwrap();
        // Festival mob during swarm at 1201 — misses even for member.
        world
            .upsert_entity(make_npc(
                14,
                FLAG_FESTIVAL_MOB | FLAG_FESTIVAL_SWARM,
                1201.0,
                500.0,
            ))
            .unwrap();

        world.upsert_entity(member).unwrap();
        world.upsert_entity(outsider).unwrap();

        // Clear LOS: verify festival gating and exact 1200/1201 boundary, and verify
        // LOS callback only fires for candidates passing all cheap flag/spatial gates.
        let mut los_calls = Vec::new();
        let pairs = world.sweep_aggro_with_los(0, 1200.0, 400.0, 250.0, |a, n| {
            los_calls.push((a, n));
            true
        });
        assert_eq!(pairs, vec![(1, 10), (1, 13), (2, 10)]);
        los_calls.sort_unstable();
        assert_eq!(los_calls, vec![(1, 10), (1, 13), (2, 10)]);

        // Blocked LOS for npc 10 removes only npc 10; npc 13 still engages member 1.
        let filtered = world.sweep_aggro_with_los(0, 1200.0, 400.0, 250.0, |_, n| n != 10);
        assert_eq!(filtered, vec![(1, 13)]);
    }

    #[test]
    fn step_non_player_and_entity_vitals_split_real_players() {
        let mut world = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut player = make_bot(1, 0.0, 0.0, 0.0);
        player.flags = FLAG_ALIVE | FLAG_REAL_PLAYER;
        player.hp = 500.0;
        player.max_hp = 1000.0;
        player.hp_regen = 10.0;
        world.upsert_entity(player).unwrap();

        let mut npc = make_bot(2, 0.0, 0.0, 0.0);
        npc.flags = FLAG_ALIVE | FLAG_NPC;
        npc.hp = 500.0;
        npc.max_hp = 1000.0;
        npc.hp_regen = 10.0;
        world.upsert_entity(npc).unwrap();

        let mut summon = make_bot(3, 0.0, 0.0, 0.0);
        summon.flags = FLAG_ALIVE | FLAG_NPC | FLAG_SUMMON;
        summon.hp = 500.0;
        summon.max_hp = 1000.0;
        summon.hp_regen = 10.0;
        world.upsert_entity(summon).unwrap();

        let changed = world.step_non_player_vitals(1.0, false);
        assert_eq!(changed, vec![2]);
        assert_eq!(world.get_entity(1).unwrap().hp, 500.0, "real player must stay flat");
        assert_eq!(world.get_entity(2).unwrap().hp, 510.0, "NPC regen remains continuous");
        assert_eq!(world.get_entity(3).unwrap().hp, 500.0, "active summon must stay flat");

        assert!(world.step_entity_vitals(1, 3.0));
        assert_eq!(world.get_entity(1).unwrap().hp, 533.0, "standing player x1.1 over 3s");
        assert!(world.step_entity_vitals(3, 3.0));
        assert_eq!(world.get_entity(3).unwrap().hp, 530.0, "summon keeps NPC x1.0 regen over 3s");
        assert!(!world.step_entity_vitals(999, 3.0));
        assert!(!world.step_entity_vitals(1, 0.0));
    }
}
