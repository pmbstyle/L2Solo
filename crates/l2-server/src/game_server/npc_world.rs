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
pub(super) use l2_hot_world_core::aggro_rules::SPAWN_AGGRO_DELAY_MS;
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
    pub critical: bool,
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
    pub unreachable_since_ms: Option<u64>,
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

/// Manor sowing state recorded on an NPC by a successful Sow cast (`manor.sow_chance`).
/// A respawn creates a fresh instance with `None`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SownMobState {
    pub seed_id: i32,
    pub sower_char_id: i64,
    pub harvested: bool,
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
    pub sown: Option<SownMobState>,
    pub home_x: i32,
    pub home_y: i32,
    pub home_z: i32,
}

/// Retry delay for failed corpse decay broadcasts (`spawn.corpse_decay`).
pub(super) const CORPSE_DECAY_RETRY_DELAY_MS: u64 =
    l2_world_data::spawn::DECAY_RETRY_DELAY_MS as u64;
/// Maximum consecutive corpse decay failures before discarding (`spawn.corpse_decay`).
pub(super) const MAX_CORPSE_DECAY_FAILURES: u8 =
    l2_world_data::spawn::MAX_DECAY_FAILURES as u8;

/// Ownership metadata for temporary NPCs spawned by scripted, mid, or
/// second-profession quests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct QuestOwnedSpawn {
    pub owner_char_id: i64,
    pub quest_id: i32,
    pub template_id: u32,
    pub despawn_at_ms: u64,
}

#[derive(Debug, Clone)]
pub(super) struct ScheduledDecay {
    pub at_ms: u64,
    pub npc_id: u32,
    pub retry_count: u8,
}

impl PartialEq for ScheduledDecay {
    fn eq(&self, other: &Self) -> bool {
        self.at_ms == other.at_ms
            && self.npc_id == other.npc_id
            && self.retry_count == other.retry_count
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
            .then_with(|| self.retry_count.cmp(&other.retry_count))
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

/// Pre-resolved minion spawn spec cached on `NpcWorld` so boss/leader respawns
/// can re-spawn minions without holding a `LoadedWorldData` borrow.
#[derive(Debug, Clone)]
pub(super) struct ResolvedMinionSpec {
    pub template: Arc<NpcTemplate>,
    pub min: u32,
    pub max: u32,
    pub respawn_sec: u32,
    pub respawn_jitter_sec: u32,
    pub coords: Vec<NpcSpawnCoord>,
    pub offsets: Vec<NpcSpawnCoord>,
    pub aggro_radius: f32,
    pub clan_name: Arc<str>,
    pub help_radius: f64,
    pub has_spoils: bool,
}

/// Owns all spawned NPC instances, combat-active IDs, and decay/respawn min-heaps.
pub(super) struct NpcWorld {
    pub next_npc_id: u32,
    pub npcs: HashMap<u32, NpcInstance>,
    pub npc_effects: HashMap<u32, Vec<super::effects::ActiveEffect>>,
    /// Per-NPC drop-context attacker levels recorded on damage hits.
    pub drop_attacker_levels: HashMap<u32, DropAttackerLevels>,
    /// Per-NPC damage contribution by attacker id: `npc_id -> (attacker_id -> (total_damage, level))`.
    /// Used for Grand Boss normal-drop Deep Blue context (main contributor + `<= npc_level + 8` filter).
    pub npc_damage_contrib: HashMap<u32, HashMap<u32, (f64, f64)>>,
    pub summons: HashMap<u32, super::summon::SummonState>,
    pub owner_to_summon: HashMap<i64, u32>,
    pub active_combat_npcs: Vec<u32>,
    pub active_combat_set: HashSet<u32>,
    pub pending_decays: BinaryHeap<Reverse<ScheduledDecay>>,
    /// Latest scheduled corpse-decay deadline per NPC so stale entries from an
    /// earlier death (e.g. a pet resurrected and later killed again) are ignored.
    pub active_decay_at: HashMap<u32, u64>,
    pub pending_effect_expiries: BinaryHeap<Reverse<ScheduledDecay>>,
    pub pending_respawns: BinaryHeap<Reverse<ScheduledRespawn>>,
    pub respawn_seq: u64,
    pub next_effect_seq: u64,
    pub show_monster_level: bool,
    pub aoi_radius: f64,
    /// Configured respawn delay (seconds) for slain raid-boss minions while their boss is alive.
    pub raid_minion_respawn_sec: u32,
    pub rng: CombatRng,
    /// Wall-clock timestamp used to arm the spawn aggro grace for initial
    /// spawns (0 at boot; respawns overwrite it with the respawn time).
    pub aggro_spawn_at_ms: u64,
    /// Next 1 Hz auto-aggro sweep deadline.
    pub next_aggro_sweep_ms: u64,
    /// Next 1 Hz idle NPC wander sweep deadline.
    pub next_wander_tick_ms: u64,
    /// Rotating cursor into AOI wander candidates so NPCs past index 32 are visited.
    pub wander_cursor: usize,
    /// NPCs currently executing an idle wander or post-combat return-home walk.
    pub active_wander_npcs: HashSet<u32>,
    /// Last overhit-eligible hit context per living NPC: `(attacker_id,
    /// OverhitInput)`, consumed by the kill-reward path on death and cleared by
    /// any subsequent non-overhit hit or corpse decay.
    pub overhit_context: HashMap<u32, (u32, l2_cold_world_core::rewards::OverhitInput)>,
    /// Per-NPC damage dealt by persistent pets: `npc_id -> (pet_runtime_id -> total_damage)`.
    pub npc_pet_damage: HashMap<u32, HashMap<u32, f64>>,
    /// Per-character `saveCubicOnExit` cubics stashed on logout/restart (cleared on enter or Olympiad).
    pub saved_cubics: HashMap<i64, Vec<super::summon::PersistedCubic>>,
    /// Per-NPC C4 hate table entries (`aggro.hate_table`). Preserved across Fake
    /// Death / control suspend and cleared on death or corpse decay.
    pub npc_hate: HashMap<u32, Vec<(String, f64)>>,
    /// Per-NPC active skill reuse deadlines (`npc_id -> (skill_id -> ready_at_ms)`).
    pub npc_skill_cooldowns: HashMap<u32, HashMap<u32, u64>>,
    /// Timestamp of last debuff/control skill cast by each NPC (`DEBUFF_GAP_MS`).
    pub npc_last_debuff_at_ms: HashMap<u32, u64>,
    /// Per-NPC spawn/respawn timestamp enforcing the C4 7s `CLAN_ATTACKED`
    /// social-assist delay (`social_assist_spawn_ready`). Entries are pruned
    /// once elapsed and on NPC removal.
    pub social_assist_spawn_at_ms: HashMap<u32, u64>,
    /// Live castle siege structures (doors, towers, HQ flags, holy artifacts, guards).
    pub siege_runtime: super::siege::SiegeRuntimeState,
    /// Live clan hall doors keyed by runtime object ID (`600_000..=699_999`).
    pub clan_hall_doors: HashMap<u32, super::clan_hall::ClanHallDoorState>,
    /// Live Garden of Eva timed doors keyed by runtime object ID (`800_000..=899_999`).
    pub garden_of_eva_doors: HashMap<u32, super::geodata::GardenOfEvaDoorState>,
    /// Automatic 420s open/close state machine for Garden of Eva doors.
    pub garden_of_eva_cycle: l2_geodata_core::GardenDoorCycle,
    /// Last observed game day/night flag for dynamic Day/Night spawn switching.
    pub last_is_night: Option<bool>,
    /// Grand Boss template IDs currently on persisted respawn cooldown at startup.
    pub suppressed_boss_spawns: HashSet<u32>,
    /// Grand Boss template IDs that respawned this tick (drained to clear SQLite row).
    pub respawned_boss_ids: Vec<u32>,
    /// Temporary quest-owned personal NPC spawns keyed by runtime NPC object ID.
    pub quest_spawns: HashMap<u32, QuestOwnedSpawn>,
    /// Scheduled despawn deadlines for temporary quest-owned personal NPCs.
    pub pending_quest_despawns: BinaryHeap<Reverse<ScheduledDecay>>,
    /// Per-NPC spoil-seen flags `(npc_object_id, char_id, quest_id)` so quest
    /// `on_skill_see` rewards (e.g. Q216) trigger at most once per mob instance.
    pub spoil_seen_by_player: HashSet<(u32, i64, i32)>,
    /// Minion runtime id -> leader runtime id.
    pub minion_leader_by_npc: HashMap<u32, u32>,
    /// Leader runtime id -> spawned minion runtime ids.
    pub minions_by_leader: HashMap<u32, Vec<u32>>,
    /// Scheduled respawn seq -> leader runtime id (prevents dead minions from
    /// respawning after their leader dies).
    pub minion_respawn_leader_by_seq: HashMap<u64, u32>,
    /// Pre-resolved minion specs keyed by leader template id.
    pub leader_minion_defs: HashMap<u32, Arc<[ResolvedMinionSpec]>>,
}

impl NpcWorld {
    pub(super) fn new(seed: u64) -> Self {
        Self {
            next_npc_id: INITIAL_NPC_OBJECT_ID,
            npcs: HashMap::new(),
            npc_effects: HashMap::new(),
            drop_attacker_levels: HashMap::new(),
            npc_damage_contrib: HashMap::new(),
            summons: HashMap::new(),
            owner_to_summon: HashMap::new(),
            active_combat_npcs: Vec::new(),
            active_combat_set: HashSet::new(),
            pending_decays: BinaryHeap::new(),
            active_decay_at: HashMap::new(),
            pending_effect_expiries: BinaryHeap::new(),
            pending_respawns: BinaryHeap::new(),
            respawn_seq: 0,
            next_effect_seq: 0,
            show_monster_level: true,
            aoi_radius: DEFAULT_AOI_RADIUS,
            raid_minion_respawn_sec: 300,
            rng: CombatRng::new(seed),
            aggro_spawn_at_ms: 0,
            next_aggro_sweep_ms: 0,
            next_wander_tick_ms: 0,
            wander_cursor: 0,
            active_wander_npcs: HashSet::new(),
            overhit_context: HashMap::new(),
            npc_pet_damage: HashMap::new(),
            saved_cubics: HashMap::new(),
            npc_hate: HashMap::new(),
            npc_skill_cooldowns: HashMap::new(),
            npc_last_debuff_at_ms: HashMap::new(),
            social_assist_spawn_at_ms: HashMap::new(),
            siege_runtime: super::siege::SiegeRuntimeState::default(),
            clan_hall_doors: HashMap::new(),
            garden_of_eva_doors: HashMap::new(),
            garden_of_eva_cycle: l2_geodata_core::GardenDoorCycle::inactive(),
            last_is_night: None,
            suppressed_boss_spawns: HashSet::new(),
            respawned_boss_ids: Vec::new(),
            quest_spawns: HashMap::new(),
            pending_quest_despawns: BinaryHeap::new(),
            spoil_seen_by_player: HashSet::new(),
            minion_leader_by_npc: HashMap::new(),
            minions_by_leader: HashMap::new(),
            minion_respawn_leader_by_seq: HashMap::new(),
            leader_minion_defs: HashMap::new(),
        }
    }

    pub(super) fn clear(&mut self) {
        self.npcs.clear();
        self.npc_effects.clear();
        self.drop_attacker_levels.clear();
        self.npc_damage_contrib.clear();
        self.npc_pet_damage.clear();
        self.saved_cubics.clear();
        self.npc_hate.clear();
        self.npc_skill_cooldowns.clear();
        self.npc_last_debuff_at_ms.clear();
        self.social_assist_spawn_at_ms.clear();
        self.siege_runtime.clear();
        self.last_is_night = None;
        self.suppressed_boss_spawns.clear();
        self.respawned_boss_ids.clear();
        self.quest_spawns.clear();
        self.pending_quest_despawns.clear();
        self.spoil_seen_by_player.clear();
        self.minion_leader_by_npc.clear();
        self.minions_by_leader.clear();
        self.minion_respawn_leader_by_seq.clear();
        self.leader_minion_defs.clear();
        self.summons.clear();
        self.owner_to_summon.clear();
        self.active_combat_npcs.clear();
        self.active_combat_set.clear();
        self.pending_decays.clear();
        self.active_decay_at.clear();
        self.pending_effect_expiries.clear();
        self.pending_respawns.clear();
        self.aggro_spawn_at_ms = 0;
        self.next_aggro_sweep_ms = 0;
        self.next_wander_tick_ms = 0;
        self.wander_cursor = 0;
        self.active_wander_npcs.clear();
        self.overhit_context.clear();
    }

    /// Removes an NPC instance and all associated runtime maps (effects, hate,
    /// cooldowns, damage contributions, overhit, drop context) to prevent leaks.
    pub(super) fn remove_npc_runtime_state(&mut self, npc_id: u32) {
        self.npcs.remove(&npc_id);
        self.active_decay_at.remove(&npc_id);
        self.npc_effects.remove(&npc_id);
        self.drop_attacker_levels.remove(&npc_id);
        self.overhit_context.remove(&npc_id);
        self.npc_pet_damage.remove(&npc_id);
        self.npc_hate.remove(&npc_id);
        self.npc_damage_contrib.remove(&npc_id);
        self.npc_skill_cooldowns.remove(&npc_id);
        self.npc_last_debuff_at_ms.remove(&npc_id);
        self.social_assist_spawn_at_ms.remove(&npc_id);
        self.quest_spawns.remove(&npc_id);
        if let Some(leader_id) = self.minion_leader_by_npc.remove(&npc_id) {
            if let Some(list) = self.minions_by_leader.get_mut(&leader_id) {
                list.retain(|&mid| mid != npc_id);
                if list.is_empty() {
                    self.minions_by_leader.remove(&leader_id);
                }
            }
        }
        self.minions_by_leader.remove(&npc_id);
        if !self.spoil_seen_by_player.is_empty() {
            self.spoil_seen_by_player.retain(|&(nid, _, _)| nid != npc_id);
        }
    }

    pub(super) fn owned_quest_spawn_templates(&self, owner_char_id: i64, quest_id: i32) -> Vec<i32> {
        let mut out = Vec::new();
        for (&nid, meta) in &self.quest_spawns {
            if meta.owner_char_id == owner_char_id
                && meta.quest_id == quest_id
                && self.npcs.get(&nid).is_some_and(|n| !n.dead)
            {
                let tid = meta.template_id as i32;
                if !out.contains(&tid) {
                    out.push(tid);
                }
            }
        }
        out
    }

    pub(super) fn has_living_quest_spawn(
        &self,
        owner_char_id: i64,
        quest_id: i32,
        template_id: u32,
    ) -> bool {
        self.quest_spawns.iter().any(|(&nid, meta)| {
            meta.owner_char_id == owner_char_id
                && meta.quest_id == quest_id
                && meta.template_id == template_id
                && self.npcs.get(&nid).is_some_and(|n| !n.dead)
        })
    }

    pub(super) fn is_quest_spawn_owned_by(
        &self,
        npc_object_id: u32,
        owner_char_id: i64,
        quest_id: i32,
    ) -> bool {
        self.quest_spawns.get(&npc_object_id).is_some_and(|meta| {
            meta.owner_char_id == owner_char_id && meta.quest_id == quest_id
        })
    }

    /// Returns whether `npc_id` is visible to `viewer_char_id` at `now_ms`.
    /// Regular world NPCs are visible to everyone; personal quest spawns are
    /// gated by `l2_quest_core::runtime_rules::evaluate_quest_spawn_ownership`.
    pub(super) fn is_quest_spawn_visible_to(
        &self,
        npc_id: u32,
        viewer_char_id: i64,
        now_ms: u64,
    ) -> bool {
        let Some(meta) = self.quest_spawns.get(&npc_id) else {
            return true;
        };
        let (despawn_delay, elapsed) = if meta.despawn_at_ms == u64::MAX {
            (None, None)
        } else {
            (
                Some(meta.despawn_at_ms.min(i64::MAX as u64) as i64),
                Some(now_ms.min(i64::MAX as u64) as i64),
            )
        };
        l2_quest_core::runtime_rules::evaluate_quest_spawn_ownership(
            meta.owner_char_id,
            viewer_char_id,
            i64::from(meta.quest_id),
            i64::from(meta.quest_id),
            despawn_delay,
            elapsed,
        )
        .is_some_and(|(visible, _, _)| visible)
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

    /// Accumulates per-attacker damage and acting level on an NPC for Grand Boss
    /// Deep Blue drop-context resolution (main damage contributor + level filter).
    pub(super) fn record_npc_damage_contrib(
        &mut self,
        npc_id: u32,
        attacker_id: u32,
        acting_level: f64,
        damage: f64,
    ) {
        if attacker_id == 0 || !damage.is_finite() || damage <= 0.0 {
            return;
        }
        let level = if acting_level.is_finite() && acting_level > 0.0 {
            acting_level
        } else {
            return;
        };
        let entry = self
            .npc_damage_contrib
            .entry(npc_id)
            .or_default()
            .entry(attacker_id)
            .or_insert((0.0, level));
        entry.0 += damage;
        entry.1 = level;
    }

    /// Resolves `(killer_level, attacker_levels)` for the three C4 Grand Bosses
    /// (`12001`, `12052`, `12169`): uses the highest-damage contributor as
    /// `killer_level` (falling back to `fallback_killer_level`) and retains only
    /// attacker levels `<= npc_level + 8`.
    pub(super) fn grand_boss_drop_context(
        &self,
        npc_id: u32,
        npc_level: i32,
        fallback_killer_level: f64,
    ) -> (f64, Vec<f64>) {
        let cap = f64::from(npc_level) + 8.0;
        let Some(map) = self.npc_damage_contrib.get(&npc_id) else {
            let filtered = if fallback_killer_level <= cap {
                vec![fallback_killer_level]
            } else {
                Vec::new()
            };
            return (fallback_killer_level, filtered);
        };
        let main_level = map
            .iter()
            .max_by(|(id_a, (dmg_a, _)), (id_b, (dmg_b, _))| {
                dmg_a
                    .partial_cmp(dmg_b)
                    .unwrap_or(Ordering::Equal)
                    .then_with(|| id_b.cmp(id_a))
            })
            .map(|(_, (_, lvl))| *lvl)
            .unwrap_or(fallback_killer_level);
        let filtered: Vec<f64> = map
            .values()
            .map(|(_, lvl)| *lvl)
            .filter(|&lvl| lvl.is_finite() && lvl > 0.0 && lvl <= cap)
            .collect();
        (main_level, filtered)
    }

    pub(super) fn is_owned_summon(&self, npc_id: u32, owner_char_id: i64) -> bool {
        self.summons
            .get(&npc_id)
            .is_some_and(|s| s.owner_char_id == owner_char_id)
    }

    pub(super) fn is_summon(&self, npc_id: u32) -> bool {
        self.summons.contains_key(&npc_id)
    }

    pub(super) fn schedule_effect_expiry(&mut self, npc_id: u32, next_ms: Option<u64>) {
        if let Some(at_ms) = next_ms {
            self.pending_effect_expiries
                .push(Reverse(ScheduledDecay {
                    at_ms,
                    npc_id,
                    retry_count: 0,
                }));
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
        self.active_decay_at.insert(npc_id, at_ms);
        self.pending_decays.push(Reverse(ScheduledDecay {
            at_ms,
            npc_id,
            retry_count: 0,
        }));
    }

    /// Records hate against `attacker_id` using `l2_cold_world_core::fight_loop::apply_hate_table_action`
    /// and returns the most-hated actor ID (if any).
    pub(super) fn record_npc_hate(
        &mut self,
        npc_id: u32,
        attacker_id: u32,
        aggro: f64,
    ) -> Option<u32> {
        let key = attacker_id.to_string();
        let cur = self.npc_hate.entry(npc_id).or_default();
        let (next, sel, _) = l2_cold_world_core::fight_loop::apply_hate_table_action(
            cur,
            l2_cold_world_core::fight_loop::HateTableAction::Attack {
                target: &key,
                aggro,
            },
        );
        *cur = next;
        sel.and_then(|s| s.parse::<u32>().ok())
    }

    /// Records an engage entry for `attacker_id` if absent (adds 1.0 hate, or 0.0 when `skip_aggro`).
    pub(super) fn engage_npc_hate(
        &mut self,
        npc_id: u32,
        attacker_id: u32,
        skip_aggro: bool,
    ) -> Option<u32> {
        let key = attacker_id.to_string();
        let cur = self.npc_hate.entry(npc_id).or_default();
        let (next, sel, _) = l2_cold_world_core::fight_loop::apply_hate_table_action(
            cur,
            l2_cold_world_core::fight_loop::HateTableAction::Engage {
                target: &key,
                skip_aggro,
            },
        );
        *cur = next;
        sel.and_then(|s| s.parse::<u32>().ok())
    }

    /// Returns the current hate stored for `actor_id` on `npc_id` (0.0 if absent).
    pub(super) fn get_npc_hate(&self, npc_id: u32, actor_id: u32) -> f64 {
        let key = actor_id.to_string();
        self.npc_hate
            .get(&npc_id)
            .and_then(|entries| entries.iter().find(|(id, _)| id == &key))
            .map(|(_, h)| *h)
            .unwrap_or(0.0)
    }

    /// Reduces `actor_id`'s hate on `npc_id` using `HateTableAction::Reduce`, pruning
    /// zeroed entries, and returns the next most-hated target (if any).
    pub(super) fn reduce_npc_hate(
        &mut self,
        npc_id: u32,
        actor_id: u32,
        amount: f64,
    ) -> Option<u32> {
        let key = actor_id.to_string();
        let cur = self.npc_hate.get_mut(&npc_id)?;
        let (mut next, _, _) = l2_cold_world_core::fight_loop::apply_hate_table_action(
            cur,
            l2_cold_world_core::fight_loop::HateTableAction::Reduce {
                target: Some(&key),
                amount,
            },
        );
        next.retain(|(_, h)| *h > 0.0);
        if next.is_empty() {
            self.npc_hate.remove(&npc_id);
            None
        } else {
            let refs: Vec<(&str, f64)> = next.iter().map(|(id, h)| (id.as_str(), *h)).collect();
            let (sel, _) = l2_cold_world_core::fight_loop::select_most_hated(&refs);
            let sel_id = sel.and_then(|s| s.parse::<u32>().ok());
            *cur = next;
            sel_id
        }
    }

    /// Removes `target_id` from an NPC's hate table and returns the next most-hated target.
    pub(super) fn remove_npc_hate_target(&mut self, npc_id: u32, target_id: u32) -> Option<u32> {
        let key = target_id.to_string();
        let cur = self.npc_hate.get_mut(&npc_id)?;
        let (next, sel, _) = l2_cold_world_core::fight_loop::apply_hate_table_action(
            cur,
            l2_cold_world_core::fight_loop::HateTableAction::Remove { target: &key },
        );
        if next.is_empty() {
            self.npc_hate.remove(&npc_id);
            None
        } else {
            *cur = next;
            sel.and_then(|s| s.parse::<u32>().ok())
        }
    }

    #[cfg(test)]
    pub(super) fn schedule_respawn(&mut self, blueprint: Arc<SpawnBlueprint>, now_ms: u64) -> Option<u64> {
        self.schedule_respawn_for_npc(None, blueprint, now_ms)
    }

    pub(super) fn compute_respawn_delay_for_npc(
        &mut self,
        npc_id: Option<u32>,
        blueprint: &Arc<SpawnBlueprint>,
    ) -> Option<u64> {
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
                return None;
            }
            let is_regular_raid_minion = npc_id
                .and_then(|nid| self.minion_leader_by_npc.get(&nid).copied())
                .and_then(|lid| self.npcs.get(&lid))
                .is_some_and(|leader| {
                    leader.template.raid_boss
                        && l2_world_data::spawn::grand_boss_respawn_hours(leader.template.self_id)
                            .is_none()
                });
            if is_regular_raid_minion {
                u64::from(self.raid_minion_respawn_sec.max(1)).saturating_mul(1_000)
            } else {
                respawn_delay_ms(blueprint.respawn_sec, blueprint.bias_sec, &mut self.rng)
            }
        };
        Some(delay_ms)
    }

    pub(super) fn push_scheduled_respawn(
        &mut self,
        npc_id: Option<u32>,
        blueprint: Arc<SpawnBlueprint>,
        respawn_at_ms: u64,
    ) {
        self.respawn_seq = self.respawn_seq.wrapping_add(1);
        let seq = self.respawn_seq;
        if let Some(nid) = npc_id {
            if let Some(&leader_id) = self.minion_leader_by_npc.get(&nid) {
                self.minion_respawn_leader_by_seq.insert(seq, leader_id);
            }
        }
        self.pending_respawns.push(Reverse(ScheduledRespawn {
            at_ms: respawn_at_ms,
            seq,
            blueprint,
        }));
    }

    #[cfg(test)]
    pub(super) fn schedule_respawn_for_npc(
        &mut self,
        npc_id: Option<u32>,
        blueprint: Arc<SpawnBlueprint>,
        now_ms: u64,
    ) -> Option<u64> {
        let delay_ms = self.compute_respawn_delay_for_npc(npc_id, &blueprint)?;
        self.push_scheduled_respawn(npc_id, blueprint, now_ms.saturating_add(delay_ms));
        Some(delay_ms)
    }

    pub(super) fn schedule_respawn_at(&mut self, blueprint: Arc<SpawnBlueprint>, at_ms: u64) {
        self.respawn_seq = self.respawn_seq.wrapping_add(1);
        self.pending_respawns.push(Reverse(ScheduledRespawn {
            at_ms,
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

pub(super) fn point_in_polygon(x: f64, y: f64, bounds: &[NpcTerritoryBound]) -> bool {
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

/// Samples a random `(x, y, z)` inside a spawn territory polygon, validating
/// against loaded geodata (`floor_z` inside `[min_z, max_z]`) with bounded
/// retries when a geodata handle is provided.
pub(super) fn sample_territory_point(
    bounds: &[NpcTerritoryBound],
    mut geodata: Option<&mut super::geodata::NativeGeodata>,
    rng: &mut CombatRng,
) -> (i32, i32, i32) {
    if bounds.is_empty() {
        return (0, 0, 0);
    }
    let min_z = bounds.iter().map(|b| b.min_z).min().unwrap_or(bounds[0].min_z);
    let max_z = bounds.iter().map(|b| b.max_z).max().unwrap_or(bounds[0].max_z);
    let z = l2_world_data::spawn::resolve_territory_spawn_z(bounds[0].max_z, None);
    if bounds.len() < 3 {
        let gz = geodata
            .as_deref_mut()
            .and_then(|g| g.floor_z(bounds[0].loc_x, bounds[0].loc_y, z))
            .unwrap_or(z);
        return (bounds[0].loc_x, bounds[0].loc_y, gz);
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
    let mut first_poly: Option<(i32, i32, i32)> = None;
    for _ in 0..64 {
        let px = f64::from(min_x) + rng.next_f64() * span_x;
        let py = f64::from(min_y) + rng.next_f64() * span_y;
        if point_in_polygon(px, py, bounds) {
            let ix = px.round() as i32;
            let iy = py.round() as i32;
            if let Some(geo) = geodata.as_deref_mut() {
                if geo.has_region_for(ix, iy) {
                    if let Some(gz) = geo.floor_z(ix, iy, z) {
                        if gz >= min_z && gz <= max_z {
                            return (ix, iy, gz);
                        }
                        if first_poly.is_none() {
                            first_poly = Some((ix, iy, z));
                        }
                        continue;
                    }
                    if first_poly.is_none() {
                        first_poly = Some((ix, iy, z));
                    }
                    continue;
                }
            }
            return (ix, iy, z);
        }
    }
    if let Some(pt) = first_poly {
        return pt;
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
    spawn_instance_from_blueprint_with_geodata(npc_world, hot_world, aoi_grid, blueprint, None)
}

pub(super) fn spawn_instance_from_blueprint_with_geodata(
    npc_world: &mut NpcWorld,
    hot_world: &mut HotWorldEngine,
    aoi_grid: &mut SpatialGrid2D,
    blueprint: &Arc<SpawnBlueprint>,
    geodata: Option<&mut super::geodata::NativeGeodata>,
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
        let (x, y, z) =
            sample_territory_point(&blueprint.bounds, geodata, &mut npc_world.rng);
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
        aggro_eligible_at_ms: if tmpl.is_attackable() {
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
            sown: None,
            home_x: loc_x,
            home_y: loc_y,
            home_z: loc_z,
        },
    );

    Some((npc_id, loc_x, loc_y, loc_z))
}

/// Mirrors `TownGuard.isTownGuard`: town guards are excluded from the generic
/// auto-aggro sweep and are engaged only through the red-name guard path.
fn is_town_guard(tmpl: &NpcTemplate) -> bool {
    l2_hot_world_core::is_town_guard(&tmpl.kind, &tmpl.name, None)
}

pub(super) fn spawn_period_active(period: SpawnPeriod, is_night: bool) -> bool {
    match period {
        SpawnPeriod::Always => true,
        SpawnPeriod::Day => !is_night,
        SpawnPeriod::Night => is_night,
    }
}

/// Switches Day/Night spawns when the game clock crosses a period boundary:
/// broadcasts `SunSet (0x1d)` / `SunRise (0x1c)` to online players, despawns
/// opposite-period living non-combat NPCs, and spawns newly active Day/Night
/// definitions. Returns `true` when an active period flipped (`Some(prev)` to
/// a different period), signaling callers to refresh online player stats.
pub(super) fn sync_day_night_spawns(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    is_night: bool,
    aoi_radius: f64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let prev = state.npc_world.last_is_night;
    if prev == Some(is_night) {
        return false;
    }
    state.npc_world.last_is_night = Some(is_night);
    let transitioned = prev.is_some();
    if transitioned {
        let day_night_pkt = if is_night {
            l2_c4_protocol::game_responses::encode_sunset()
        } else {
            l2_c4_protocol::game_responses::encode_sunrise()
        };
        let online_conns: Vec<u64> = state
            .sessions
            .iter()
            .filter(|(_, s)| s.phase == ConnPhase::InWorld)
            .map(|(&cid, _)| cid)
            .collect();
        for conn_id in online_conns {
            queue_send(&mut state.sessions, conn_id, &day_night_pkt, outbound);
        }
    }

    // Count already-living NPCs keyed by (self_id, period[, fixed_coord]) so:
    // - surviving mobs of one period never suppress the opposite period for mixed Day/Night self_ids,
    // - a single surviving mob on a multi-coord spawn skips only its own occupied coord/slot.
    let mut alive_fixed: HashMap<(u32, SpawnPeriod, i32, i32, i32), u32> = HashMap::new();
    let mut alive_fixed_by_period: HashMap<(u32, SpawnPeriod), u32> = HashMap::new();
    let mut alive_territory: HashMap<(u32, SpawnPeriod), u32> = HashMap::new();
    for npc in state.npc_world.npcs.values() {
        if npc.dead {
            continue;
        }
        let Some(bp) = npc.blueprint.as_ref() else {
            continue;
        };
        if let Some(coord) = bp.fixed_coord {
            *alive_fixed
                .entry((npc.template.self_id, bp.period, coord.loc_x, coord.loc_y, coord.loc_z))
                .or_default() += 1;
            *alive_fixed_by_period
                .entry((npc.template.self_id, bp.period))
                .or_default() += 1;
        } else {
            *alive_territory
                .entry((npc.template.self_id, bp.period))
                .or_default() += 1;
        }
    }

    let to_despawn: Vec<u32> = state
        .npc_world
        .npcs
        .iter()
        .filter(|&(&id, ref npc)| {
            if npc.dead
                || npc.combat.is_some()
                || state.npc_world.minion_leader_by_npc.contains_key(&id)
                || !npc
                    .blueprint
                    .as_ref()
                    .is_some_and(|bp| !spawn_period_active(bp.period, is_night))
            {
                return false;
            }
            // Do not forcibly despawn a day/night leader while any linked minion is in combat;
            // linked minions are despawned only with their leader via despawn_linked_minions_of_leader.
            let any_minion_in_combat = state
                .npc_world
                .minions_by_leader
                .get(&id)
                .is_some_and(|mids| {
                    mids.iter().any(|mid| {
                        state
                            .npc_world
                            .npcs
                            .get(mid)
                            .is_some_and(|m| !m.dead && m.combat.is_some())
                    })
                });
            !any_minion_in_combat
        })
        .map(|(&id, _)| id)
        .collect();
    for npc_id in to_despawn {
        let del_pkt = encode_delete_ob(npc_id as i32);
        let npc_i32 = npc_id as i32;
        broadcast_to_npc_viewers(state, npc_id, None, &del_pkt, outbound);
        for session in state.sessions.values_mut() {
            session.known_npcs.remove(&npc_id);
            if session.target_id == Some(npc_i32) {
                session.target_id = None;
            }
            if session.player_approach.is_some_and(|a| a.target_id == npc_id) {
                session.player_approach = None;
            }
            if session.skill_approach.is_some_and(|a| a.target_id == npc_id) {
                session.skill_approach = None;
            }
            if session.combat.auto_target_id == Some(npc_id) {
                session.combat.auto_target_id = None;
            }
            if session.combat.repeat_target_id == Some(npc_id) {
                session.combat.repeat_target_id = None;
            }
        }
        despawn_linked_minions_of_leader(state, npc_id, outbound);
        state.npc_world.remove_npc_runtime_state(npc_id);
        state.npc_world.active_wander_npcs.remove(&npc_id);
        let _ = state.hot_world.remove_entity(npc_id);
        state.aoi_grid.remove(npc_id);
    }

    let spawn_now_ms = state.wall_clock.now_ms();
    let target_period = if is_night {
        SpawnPeriod::Night
    } else {
        SpawnPeriod::Day
    };
    for area in &world_data.npc_spawns {
        let bounds: Arc<[NpcTerritoryBound]> = Arc::from(area.bounds.as_slice());
        for spawn_def in &area.spawns {
            if spawn_def.period != target_period
                || spawn_def.self_id == 12053
                || l2_world_data::spawn::is_seal_managed_spawn(spawn_def.self_id)
                || state.npc_world.suppressed_boss_spawns.contains(&spawn_def.self_id)
            {
                continue;
            }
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
            let mut spawned_ids = Vec::new();
            if !spawn_def.coords.is_empty() {
                if spawn_def.self_id == l2_world_data::spawn::ORFEN_SELF_ID
                    && spawn_def.coords.len() >= 3
                {
                    let already = alive_fixed_by_period
                        .get(&(spawn_def.self_id, target_period))
                        .copied()
                        .unwrap_or(0);
                    if already < spawn_def.total {
                        let mut capped_def = spawn_def.clone();
                        capped_def.total = spawn_def.total - already;
                        let added = spawn_definition_instances_with_ids(
                            tmpl,
                            &capped_def,
                            &bounds,
                            aggro_radius,
                            clan_name,
                            help_radius,
                            has_spoils,
                            &mut state.npc_world,
                            &mut state.hot_world,
                            &mut state.aoi_grid,
                        );
                        if !added.is_empty() {
                            *alive_fixed_by_period
                                .entry((spawn_def.self_id, target_period))
                                .or_default() += added.len() as u32;
                            for (id, x, y, _z) in added {
                                spawned_ids.push((id, f64::from(x), f64::from(y)));
                            }
                        }
                    }
                } else {
                    for &coord in &spawn_def.coords {
                        let ck = (
                            spawn_def.self_id,
                            target_period,
                            coord.loc_x,
                            coord.loc_y,
                            coord.loc_z,
                        );
                        let already = alive_fixed.get(&ck).copied().unwrap_or(0);
                        if already >= spawn_def.total {
                            continue;
                        }
                        let mut per_coord_def = spawn_def.clone();
                        per_coord_def.coords = vec![coord];
                        per_coord_def.total = spawn_def.total - already;
                        let added = spawn_definition_instances_with_ids(
                            tmpl,
                            &per_coord_def,
                            &bounds,
                            aggro_radius,
                            Arc::clone(&clan_name),
                            help_radius,
                            has_spoils,
                            &mut state.npc_world,
                            &mut state.hot_world,
                            &mut state.aoi_grid,
                        );
                        if !added.is_empty() {
                            *alive_fixed.entry(ck).or_default() += added.len() as u32;
                            *alive_fixed_by_period
                                .entry((spawn_def.self_id, target_period))
                                .or_default() += added.len() as u32;
                            for (id, x, y, _z) in added {
                                spawned_ids.push((id, f64::from(x), f64::from(y)));
                            }
                        }
                    }
                }
            } else {
                let already = alive_territory
                    .get(&(spawn_def.self_id, target_period))
                    .copied()
                    .unwrap_or(0);
                if already < spawn_def.total {
                    let mut capped_def = spawn_def.clone();
                    capped_def.total = spawn_def.total - already;
                    let added = spawn_definition_instances_with_ids(
                        tmpl,
                        &capped_def,
                        &bounds,
                        aggro_radius,
                        clan_name,
                        help_radius,
                        has_spoils,
                        &mut state.npc_world,
                        &mut state.hot_world,
                        &mut state.aoi_grid,
                    );
                    if !added.is_empty() {
                        *alive_territory
                            .entry((spawn_def.self_id, target_period))
                            .or_default() += added.len() as u32;
                        for (id, x, y, _z) in added {
                            spawned_ids.push((id, f64::from(x), f64::from(y)));
                        }
                    }
                }
            }
            let mut spawned_minions = Vec::new();
            for (npc_id, x, y) in spawned_ids {
                state
                    .npc_world
                    .social_assist_spawn_at_ms
                    .insert(npc_id, spawn_now_ms);
                notify_npc_spawned_to_nearby(
                    state,
                    npc_id,
                    x,
                    y,
                    aoi_radius,
                    show_monster_level,
                    outbound,
                );
                if state.npc_world.leader_minion_defs.contains_key(&spawn_def.self_id) {
                    let lz = state
                        .hot_world
                        .get_entity(npc_id)
                        .map(|s| s.z.round() as i32)
                        .unwrap_or(0);
                    let adds = spawn_minions_for_leader(
                        npc_id,
                        spawn_def.self_id,
                        x.round() as i32,
                        y.round() as i32,
                        lz,
                        target_period,
                        &mut state.npc_world,
                        &mut state.hot_world,
                        &mut state.aoi_grid,
                    );
                    spawned_minions.extend(adds);
                }
            }
            for (mid, mx, my) in spawned_minions {
                state
                    .npc_world
                    .social_assist_spawn_at_ms
                    .insert(mid, spawn_now_ms);
                notify_npc_spawned_to_nearby(
                    state,
                    mid,
                    f64::from(mx),
                    f64::from(my),
                    aoi_radius,
                    show_monster_level,
                    outbound,
                );
            }
        }
    }
    transitioned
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
    spawn_initial_npcs_for_period(
        world_data,
        npc_world,
        hot_world,
        aoi_grid,
        super::stat_sources::is_game_night_now(),
    )
}

pub(super) fn spawn_initial_npcs_for_period(
    world_data: &LoadedWorldData,
    npc_world: &mut NpcWorld,
    hot_world: &mut HotWorldEngine,
    aoi_grid: &mut SpatialGrid2D,
    is_night: bool,
) -> usize {
    npc_world.last_is_night = Some(is_night);
    hydrate_leader_minion_defs(world_data, npc_world);
    let mut spawned = 0usize;
    for area in &world_data.npc_spawns {
        let bounds: Arc<[NpcTerritoryBound]> = Arc::from(area.bounds.as_slice());
        for spawn_def in &area.spawns {
            let Some(tmpl) = world_data.npc_templates.get(&spawn_def.self_id) else {
                continue;
            };
            if !spawn_period_active(spawn_def.period, is_night) {
                continue;
            }
            if l2_world_data::spawn::is_seal_managed_spawn(spawn_def.self_id) {
                continue;
            }
            if npc_world.suppressed_boss_spawns.contains(&spawn_def.self_id) {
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
            let added = spawn_definition_instances_with_ids(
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
            spawned += added.len();
            if !added.is_empty() && npc_world.leader_minion_defs.contains_key(&spawn_def.self_id) {
                for (leader_oid, lx, ly, lz) in added {
                    spawned += spawn_minions_for_leader(
                        leader_oid,
                        spawn_def.self_id,
                        lx,
                        ly,
                        lz,
                        spawn_def.period,
                        npc_world,
                        hot_world,
                        aoi_grid,
                    )
                    .len();
                }
            }
        }
    }
    spawned
}

/// Despawns all surviving linked minions of `leader_npc_id`, cleaning up runtime maps,
/// spatial grids, wander sets, player combat/approach/target references, and emitting
/// `DeleteObject` to every viewer. Must be called BEFORE `remove_npc_runtime_state(leader_npc_id)`.
pub(super) fn despawn_linked_minions_of_leader(
    state: &mut WorldState,
    leader_npc_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(minion_ids) = state.npc_world.minions_by_leader.remove(&leader_npc_id) else {
        return;
    };
    for mid in minion_ids {
        state.npc_world.remove_npc_runtime_state(mid);
        state.npc_world.active_wander_npcs.remove(&mid);
        state.npc_world.active_combat_set.remove(&mid);
        state.hot_world.remove_entity(mid);
        state.aoi_grid.remove(mid);
        let m_del = encode_delete_ob(mid as i32);
        let mid_i32 = mid as i32;
        for (&conn_id, session) in state.sessions.iter_mut() {
            if session.target_id == Some(mid_i32) {
                session.target_id = None;
            }
            if session.player_approach.is_some_and(|a| a.target_id == mid) {
                session.player_approach = None;
            }
            if session.skill_approach.is_some_and(|a| a.target_id == mid) {
                session.skill_approach = None;
            }
            if session.combat.auto_target_id == Some(mid) {
                session.combat.auto_target_id = None;
            }
            if session.combat.repeat_target_id == Some(mid) {
                session.combat.repeat_target_id = None;
            }
            if session
                .combat
                .pending_hit
                .is_some_and(|hit| hit.target_id == mid)
            {
                session.combat.clear_pending_hits();
            } else {
                session.combat.extra_hits.retain(|hit| hit.target_id != mid);
            }
            if session.known_npcs.remove(&mid) {
                if let Some(framed) = session.frame_outbound(&m_del) {
                    outbound.push(OutboundCmd::Send(conn_id, framed));
                }
            }
        }
    }
}

/// Caches resolved minion templates/metadata on `NpcWorld` so boss/leader
/// respawns can spawn minions without borrowing `LoadedWorldData`.
pub(super) fn hydrate_leader_minion_defs(world_data: &LoadedWorldData, npc_world: &mut NpcWorld) {
    if world_data.minion_groups.is_empty() {
        return;
    }
    for (&boss_id, defs) in &world_data.minion_groups {
        if npc_world.leader_minion_defs.contains_key(&boss_id) {
            continue;
        }
        let mut resolved = Vec::with_capacity(defs.len());
        for d in defs {
            let Some(tmpl) = world_data.npc_templates.get(&d.minion_id) else {
                continue;
            };
            let aggro_radius = world_data
                .npc_aggro_ranges
                .get(&d.minion_id)
                .copied()
                .unwrap_or(DEFAULT_HOSTILE_AGGRO_RANGE);
            let (clan_name, help_radius) = world_data
                .npc_clans
                .get(&d.minion_id)
                .map(|c| (Arc::from(c.clan_name.as_str()), c.help_radius))
                .unwrap_or_else(|| (Arc::from(""), 0.0));
            let respawn_sec = if d.respawn_ms > 0 {
                (d.respawn_ms / 1000).max(1).min(u64::from(u32::MAX)) as u32
            } else {
                0
            };
            let respawn_jitter_sec = if d.respawn_jitter_ms > 0 {
                (d.respawn_jitter_ms / 1000).max(1).min(u64::from(u32::MAX)) as u32
            } else {
                0
            };
            let tmpl = if d.passive {
                let mut t = (**tmpl).clone();
                t.hostile = false;
                Arc::new(t)
            } else {
                Arc::clone(tmpl)
            };
            resolved.push(ResolvedMinionSpec {
                template: tmpl,
                min: d.min,
                max: d.max.max(d.min),
                respawn_sec,
                respawn_jitter_sec,
                coords: d.coords.clone(),
                offsets: d.offsets.clone(),
                aggro_radius,
                clan_name,
                help_radius,
                has_spoils: npc_has_spoils(world_data, d.minion_id),
            });
        }
        if !resolved.is_empty() {
            npc_world
                .leader_minion_defs
                .insert(boss_id, Arc::from(resolved.into_boxed_slice()));
        }
    }
}

/// Spawns minion adds for a newly spawned boss/leader instance (non-recursive).
/// Returns `(minion_oid, x, y)` tuples so callers can notify nearby players.
#[allow(clippy::too_many_arguments)]
pub(super) fn spawn_minions_for_leader(
    leader_oid: u32,
    boss_template_id: u32,
    leader_x: i32,
    leader_y: i32,
    leader_z: i32,
    period: SpawnPeriod,
    npc_world: &mut NpcWorld,
    hot_world: &mut HotWorldEngine,
    aoi_grid: &mut SpatialGrid2D,
) -> Vec<(u32, i32, i32)> {
    if npc_world.minion_leader_by_npc.contains_key(&leader_oid) {
        return Vec::new();
    }
    let Some(specs) = npc_world.leader_minion_defs.get(&boss_template_id).cloned() else {
        return Vec::new();
    };
    let empty_bounds: Arc<[NpcTerritoryBound]> = Arc::from([]);
    let mut spawned = Vec::new();
    for spec in specs.iter() {
        let count = if spec.max > spec.min {
            let span = u64::from(spec.max - spec.min) + 1;
            spec.min + (npc_world.rng.next_u64() % span) as u32
        } else {
            spec.min
        };
        for i in 0..count {
            let coord = if let Some(&c) = spec.coords.get(i as usize) {
                c
            } else if let Some(&off) = spec.offsets.get(i as usize) {
                NpcSpawnCoord {
                    loc_x: leader_x.saturating_add(off.loc_x),
                    loc_y: leader_y.saturating_add(off.loc_y),
                    loc_z: leader_z.saturating_add(off.loc_z),
                    head: off.head,
                }
            } else {
                let angle = (i as f64 / count.max(1) as f64) * std::f64::consts::TAU
                    + npc_world.rng.next_f64() * 0.4;
                let dist = 60.0 + npc_world.rng.next_f64() * 80.0;
                NpcSpawnCoord {
                    loc_x: leader_x.saturating_add((angle.cos() * dist).round() as i32),
                    loc_y: leader_y.saturating_add((angle.sin() * dist).round() as i32),
                    loc_z: leader_z,
                    head: 0,
                }
            };
            let bp = Arc::new(SpawnBlueprint {
                template: Arc::clone(&spec.template),
                fixed_coord: Some(coord),
                bounds: Arc::clone(&empty_bounds),
                respawn_sec: spec.respawn_sec,
                bias_sec: spec.respawn_jitter_sec,
                period,
                aggro_radius: spec.aggro_radius,
                clan_name: Arc::clone(&spec.clan_name),
                help_radius: spec.help_radius,
                has_spoils: spec.has_spoils,
            });
            if let Some((mid, mx, my, _mz)) =
                spawn_instance_from_blueprint(npc_world, hot_world, aoi_grid, &bp)
            {
                npc_world.minion_leader_by_npc.insert(mid, leader_oid);
                npc_world.minions_by_leader.entry(leader_oid).or_default().push(mid);
                spawned.push((mid, mx, my));
            }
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
            if l2_world_data::spawn::is_seal_managed_spawn(spawn_def.self_id) {
                continue;
            }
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
fn spawn_definition_instances_with_ids(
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
) -> Vec<(u32, i32, i32, i32)> {
    let mut out = Vec::new();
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
                if let Some(entry) = spawn_instance_from_blueprint(npc_world, hot_world, aoi_grid, &bp) {
                    out.push(entry);
                }
            }
            return out;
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
                if let Some(entry) = spawn_instance_from_blueprint(npc_world, hot_world, aoi_grid, &bp) {
                    out.push(entry);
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
            if let Some(entry) = spawn_instance_from_blueprint(npc_world, hot_world, aoi_grid, &bp) {
                out.push(entry);
            }
        }
    }
    out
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
    spawn_definition_instances_with_ids(
        tmpl,
        spawn_def,
        bounds,
        aggro_radius,
        clan_name,
        help_radius,
        has_spoils,
        npc_world,
        hot_world,
        aoi_grid,
    )
    .len()
}

/// Processes due corpse decays and due NPC respawns (`NpcDecay.js` + `RemoveNpc.js`).
#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn tick_npc_lifecycle(
    state: &mut WorldState,
    now_ms: u64,
    aoi_radius: f64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    tick_npc_lifecycle_with_store(
        None,
        None,
        state,
        now_ms,
        aoi_radius,
        show_monster_level,
        outbound,
    );
}

/// Processes due corpse decays (including permanent C4 pet corpse + control-item
/// expiry when `store` is provided) and due NPC respawns.
pub(super) fn tick_npc_lifecycle_with_store(
    world_data: Option<&LoadedWorldData>,
    store: Option<&Arc<Mutex<WorldStore>>>,
    state: &mut WorldState,
    now_ms: u64,
    aoi_radius: f64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    if !state.npc_world.social_assist_spawn_at_ms.is_empty() {
        state
            .npc_world
            .social_assist_spawn_at_ms
            .retain(|_, &mut spawned| !l2_hot_world_core::social_assist_spawn_ready(now_ms, spawned));
    }
    while let Some(Reverse(top)) = state.npc_world.pending_decays.peek() {
        if top.at_ms > now_ms {
            break;
        }
        let Some(Reverse(ev)) = state.npc_world.pending_decays.pop() else {
            break;
        };
        let npc_id = ev.npc_id;
        if !state.npc_world.npcs.get(&npc_id).is_some_and(|n| n.dead)
            || state.npc_world.active_decay_at.get(&npc_id).copied() != Some(ev.at_ms)
        {
            continue;
        }
        let del_pkt = encode_delete_ob(npc_id as i32);
        let npc_i32 = npc_id as i32;
        if del_pkt.is_empty() || del_pkt.len() + 2 > u16::MAX as usize {
            let next_failures = ev.retry_count.saturating_add(1);
            let (action, retry_delay_ms) =
                l2_world_data::spawn::decay_failure_policy(i64::from(next_failures));
            if action == "retry" {
                let retry_at_ms =
                    now_ms.saturating_add(u64::try_from(retry_delay_ms).unwrap_or(0));
                state.npc_world.active_decay_at.insert(npc_id, retry_at_ms);
                state.npc_world.pending_decays.push(Reverse(ScheduledDecay {
                    at_ms: retry_at_ms,
                    npc_id,
                    retry_count: next_failures,
                }));
                continue;
            }
        }
        let pet_expiry = state
            .npc_world
            .summons
            .get(&npc_id)
            .filter(|s| s.is_pet)
            .and_then(|s| s.control_item_id.map(|cid| (s.owner_char_id, cid)));
        let mut deleted_control_item = false;
        if let (Some(st_arc), Some((owner_char_id, control_item_id))) = (store, pet_expiry) {
            let consume_res = match st_arc.lock() {
                Ok(mut st) => {
                    st.consume_item_taking_pet_data(owner_char_id, control_item_id, 1, false)
                }
                Err(_) => Err(std::io::Error::other("store lock poisoned")),
            };
            match consume_res {
                Ok((outcome, _)) => {
                    deleted_control_item =
                        matches!(outcome, crate::persistence::ConsumeItemOutcome::Deleted { .. });
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                    // Control item was already removed externally; finish cleaning up the corpse.
                }
                Err(err) => {
                    let next_failures = ev.retry_count.saturating_add(1);
                    let (action, retry_delay_ms) =
                        l2_world_data::spawn::decay_failure_policy(i64::from(next_failures));
                    eprintln!(
                        "l2-server: warning: failed to consume expired pet collar {control_item_id} for char {owner_char_id}: {err}"
                    );
                    if action == "retry" {
                        let retry_at_ms =
                            now_ms.saturating_add(u64::try_from(retry_delay_ms).unwrap_or(0));
                        state.npc_world.active_decay_at.insert(npc_id, retry_at_ms);
                        state.npc_world.pending_decays.push(Reverse(ScheduledDecay {
                            at_ms: retry_at_ms,
                            npc_id,
                            retry_count: next_failures,
                        }));
                        continue;
                    }
                }
            }
        }
        despawn_linked_minions_of_leader(state, npc_id, outbound);
        state.npc_world.remove_npc_runtime_state(npc_id);
        if let Some(s) = state.npc_world.summons.remove(&npc_id) {
            if state.npc_world.owner_to_summon.get(&s.owner_char_id).copied() == Some(npc_id) {
                state.npc_world.owner_to_summon.remove(&s.owner_char_id);
            }
            if s.is_pet {
                if let Some(&owner_conn) = state.char_to_conn.get(&s.owner_char_id) {
                    if deleted_control_item {
                        if let (Some(wd), Some(st_arc)) = (world_data, store) {
                            super::summon::sync_owner_inventory_and_load(
                                wd, st_arc, state, owner_conn, outbound,
                            );
                        }
                    }
                    let del_pet = l2_c4_protocol::game_responses::encode_pet_delete(2, npc_id as i32);
                    let hide = l2_c4_protocol::game_responses::encode_pet_status_show(0);
                    queue_send(&mut state.sessions, owner_conn, &del_pet, outbound);
                    queue_send(&mut state.sessions, owner_conn, &hide, outbound);
                }
            }
        }
        state.hot_world.remove_entity(npc_id);
        state.aoi_grid.remove(npc_id);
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

    while let Some(Reverse(top)) = state.npc_world.pending_quest_despawns.peek() {
        if top.at_ms > now_ms {
            break;
        }
        let Some(Reverse(ev)) = state.npc_world.pending_quest_despawns.pop() else {
            break;
        };
        let should_despawn = state
            .npc_world
            .quest_spawns
            .get(&ev.npc_id)
            .is_some_and(|meta| meta.despawn_at_ms <= now_ms);
        if should_despawn {
            despawn_quest_npc(state, ev.npc_id, outbound);
        }
    }
    while let Some(Reverse(top)) = state.npc_world.pending_respawns.peek() {
        if top.at_ms > now_ms {
            break;
        }
        let Some(Reverse(ev)) = state.npc_world.pending_respawns.pop() else {
            break;
        };
        let is_night = state.npc_world.last_is_night.unwrap_or_else(super::stat_sources::is_game_night_now);
        let minion_leader_opt = state.npc_world.minion_respawn_leader_by_seq.remove(&ev.seq);
        if let Some(leader_id) = minion_leader_opt {
            if !state.npc_world.npcs.get(&leader_id).is_some_and(|n| !n.dead) {
                continue;
            }
        }
        if !spawn_period_active(ev.blueprint.period, is_night) {
            continue;
        }
        state.npc_world.aggro_spawn_at_ms = now_ms;
        let bp = ev.blueprint;
        let boss_id = bp.template.self_id;
        // Re-sample territory spawn with loaded geodata when no fixed coordinate is configured.
        let spawn_result = spawn_instance_from_blueprint_with_geodata(
            &mut state.npc_world,
            &mut state.hot_world,
            &mut state.aoi_grid,
            &bp,
            Some(&mut state.geodata),
        );
        if let Some((npc_id, x, y, z)) = spawn_result {
            state.npc_world.social_assist_spawn_at_ms.insert(npc_id, now_ms);
            if let Some(leader_id) = minion_leader_opt {
                state.npc_world.minion_leader_by_npc.insert(npc_id, leader_id);
                state
                    .npc_world
                    .minions_by_leader
                    .entry(leader_id)
                    .or_default()
                    .push(npc_id);
            }
            if l2_world_data::spawn::grand_boss_respawn_hours(boss_id).is_some() {
                state.npc_world.suppressed_boss_spawns.remove(&boss_id);
                state.npc_world.respawned_boss_ids.push(boss_id);
            }
            notify_npc_spawned_to_nearby(
                state,
                npc_id,
                f64::from(x),
                f64::from(y),
                aoi_radius,
                show_monster_level,
                outbound,
            );
            let minions = spawn_minions_for_leader(
                npc_id,
                boss_id,
                x,
                y,
                z,
                bp.period,
                &mut state.npc_world,
                &mut state.hot_world,
                &mut state.aoi_grid,
            );
            for (mid, mx, my) in minions {
                state.npc_world.social_assist_spawn_at_ms.insert(mid, now_ms);
                notify_npc_spawned_to_nearby(
                    state,
                    mid,
                    f64::from(mx),
                    f64::from(my),
                    aoi_radius,
                    show_monster_level,
                    outbound,
                );
            }
        }
    }
}

const MAX_QUEST_SPAWNS_PER_OWNER_QUEST: usize = 8;

/// Spawns a temporary quest-owned personal NPC at `(x, y, z)` and schedules its
/// automatic despawn after `despawn_delay_ms` (0 disables auto-despawn until
/// explicit clear or owner disconnect). Enforces a per-owner/per-quest cap to
/// prevent unbounded NPC accumulation from repeated dialogue clicks.
#[allow(clippy::too_many_arguments)]
pub(super) fn spawn_quest_npc(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    owner_char_id: i64,
    quest_id: i32,
    template_id: u32,
    x: i32,
    y: i32,
    z: i32,
    despawn_delay_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> Option<u32> {
    let existing_count = state
        .npc_world
        .quest_spawns
        .values()
        .filter(|meta| meta.owner_char_id == owner_char_id && meta.quest_id == quest_id)
        .count();
    if existing_count >= MAX_QUEST_SPAWNS_PER_OWNER_QUEST {
        return None;
    }
    let tmpl = world_data.npc_templates.get(&template_id)?;
    let npc_id = state.npc_world.next_npc_id;
    state.npc_world.next_npc_id = state.npc_world.next_npc_id.wrapping_add(1).max(INITIAL_NPC_OBJECT_ID);
    let max_hp = tmpl.effective_max_hp().max(1.0);
    let max_mp = tmpl.max_mp.max(0.0);
    let spec = EntitySpec {
        entity_id: npc_id,
        flags: FLAG_ALIVE,
        hp: max_hp as f32,
        max_hp: max_hp as f32,
        mp: max_mp as f32,
        max_mp: max_mp as f32,
        cp: 0.0,
        max_cp: 0.0,
        hp_regen: (tmpl.rev_hp / 3.0) as f32,
        mp_regen: (tmpl.rev_mp / 3.0) as f32,
        cp_regen: 0.0,
        x: x as f32,
        y: y as f32,
        z: z as f32,
        move_speed: tmpl.run_spd as f32,
        aggro_radius: 0.0,
        aggro_eligible_at_ms: 0,
        lod_tier: 0,
    };
    if state.hot_world.upsert_entity(spec).is_err() {
        return None;
    }
    state.aoi_grid.upsert(npc_id, f64::from(x), f64::from(y));
    state.npc_world.npcs.insert(
        npc_id,
        NpcInstance {
            id: npc_id,
            template: Arc::clone(tmpl),
            blueprint: None,
            head: 0,
            dead: false,
            state_run: false,
            show_summon_animation: false,
            state_attack: false,
            combat: None,
            spoil: None,
            sown: None,
            home_x: x,
            home_y: y,
            home_z: z,
        },
    );
    let now_ms = state.wall_clock.now_ms();
    let despawn_at_ms = if despawn_delay_ms > 0 {
        now_ms.saturating_add(despawn_delay_ms)
    } else {
        u64::MAX
    };
    state.npc_world.quest_spawns.insert(
        npc_id,
        QuestOwnedSpawn {
            owner_char_id,
            quest_id,
            template_id,
            despawn_at_ms,
        },
    );
    if despawn_delay_ms > 0 {
        state
            .npc_world
            .pending_quest_despawns
            .push(Reverse(ScheduledDecay {
                at_ms: despawn_at_ms,
                npc_id,
                retry_count: 0,
            }));
    }
    let aoi_radius = state.npc_world.aoi_radius;
    let show_monster_level = state.npc_world.show_monster_level;
    notify_npc_spawned_to_nearby(
        state,
        npc_id,
        f64::from(x),
        f64::from(y),
        aoi_radius,
        show_monster_level,
        outbound,
    );
    Some(npc_id)
}

/// Immediately despawns one quest-owned NPC and cleans all runtime references.
pub(super) fn despawn_quest_npc(
    state: &mut WorldState,
    npc_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let del_pkt = encode_delete_ob(npc_id as i32);
    let npc_i32 = npc_id as i32;
    broadcast_to_npc_viewers(state, npc_id, None, &del_pkt, outbound);
    for session in state.sessions.values_mut() {
        session.known_npcs.remove(&npc_id);
        if session.target_id == Some(npc_i32) {
            session.target_id = None;
        }
        if session
            .active_npc_talk
            .as_ref()
            .is_some_and(|t| t.object_id == npc_id)
        {
            session.active_npc_talk = None;
        }
        if session.player_approach.is_some_and(|a| a.target_id == npc_id) {
            session.player_approach = None;
        }
        if session.skill_approach.is_some_and(|a| a.target_id == npc_id) {
            session.skill_approach = None;
        }
        if session.combat.auto_target_id == Some(npc_id) {
            session.combat.auto_target_id = None;
        }
        if session.combat.repeat_target_id == Some(npc_id) {
            session.combat.repeat_target_id = None;
        }
    }
    if state.npc_world.active_combat_set.remove(&npc_id) {
        state
            .npc_world
            .active_combat_npcs
            .retain(|&id| id != npc_id);
    }
    state.npc_world.active_wander_npcs.remove(&npc_id);
    state.npc_world.remove_npc_runtime_state(npc_id);
    let _ = state.hot_world.remove_entity(npc_id);
    state.aoi_grid.remove(npc_id);
}

/// Despawns all quest-owned NPCs belonging to `owner_char_id`, optionally
/// filtered by `quest_id` and `template_id`.
pub(super) fn clear_quest_spawns_for_owner(
    state: &mut WorldState,
    owner_char_id: i64,
    quest_id: Option<i32>,
    template_id: Option<u32>,
    outbound: &mut Vec<OutboundCmd>,
) {
    let ids: Vec<u32> = state
        .npc_world
        .quest_spawns
        .iter()
        .filter(|(_, meta)| {
            meta.owner_char_id == owner_char_id
                && quest_id.is_none_or(|q| meta.quest_id == q)
                && template_id.is_none_or(|t| meta.template_id == t)
        })
        .map(|(&nid, _)| nid)
        .collect();
    for nid in ids {
        despawn_quest_npc(state, nid, outbound);
    }
}

fn npc_territory_membership(
    blueprint: Option<&Arc<SpawnBlueprint>>,
    nx: f64,
    ny: f64,
    home_x: f64,
    home_y: f64,
) -> (Option<bool>, Option<bool>) {
    let Some(bp) = blueprint else {
        return (None, None);
    };
    if bp.bounds.len() < 3 {
        return (None, None);
    }
    (
        Some(point_in_polygon(nx, ny, &bp.bounds)),
        Some(point_in_polygon(home_x, home_y, &bp.bounds)),
    )
}

/// Spawn territory gate for hostile auto-aggro: when an NPC spawned from a polygon
/// territory (with its own home inside the polygon), only targets inside the polygon
/// and `[min_z, max_z]` may trigger auto-aggro. Fixed-coord spawns or spawns whose
/// home lies outside `bounds` are ungated.
pub(super) fn target_in_npc_spawn_territory(
    npc: &NpcInstance,
    tx: f64,
    ty: f64,
    tz: f64,
) -> bool {
    if !tx.is_finite() || !ty.is_finite() || !tz.is_finite() {
        return false;
    }
    let Some(bp) = npc.blueprint.as_ref() else {
        return true;
    };
    if bp.bounds.len() < 3 {
        return true;
    }
    if !point_in_polygon(f64::from(npc.home_x), f64::from(npc.home_y), &bp.bounds) {
        return true;
    }
    let min_z = bp
        .bounds
        .iter()
        .map(|b| b.min_z)
        .min()
        .unwrap_or(bp.bounds[0].min_z);
    let max_z = bp
        .bounds
        .iter()
        .map(|b| b.max_z)
        .max()
        .unwrap_or(bp.bounds[0].max_z);
    point_in_polygon(tx, ty, &bp.bounds) && tz >= f64::from(min_z) && tz <= f64::from(max_z)
}

fn start_npc_walk(
    state: &mut WorldState,
    npc_id: u32,
    cur_x: f64,
    cur_y: f64,
    cur_z: f64,
    dest_x: f64,
    dest_y: f64,
    dest_z: f64,
    walk_spd: i32,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let ix = f64_to_i32(cur_x);
    let iy = f64_to_i32(cur_y);
    let iz = f64_to_i32(cur_z);
    let dx = f64_to_i32(dest_x);
    let dy = f64_to_i32(dest_y);
    let dz = f64_to_i32(dest_z);
    if dx == ix && dy == iy {
        return false;
    }
    // Reject NPC wander/return moves into virtual obstacles, closed cells, or
    // across geodata walls. Missing `.l2j` regions gracefully allow walking.
    if state.geodata.is_in_virtual_obstacle(dx, dy) {
        return false;
    }
    if state.geodata.has_region_for(dx, dy) && !state.geodata.is_walkable_stand_point(dx, dy, dz) {
        return false;
    }
    if state.geodata.has_region_for(ix, iy)
        && state.geodata.has_region_for(dx, dy)
        && !state
            .geodata
            .can_walk_straight((ix, iy, iz), (dx, dy, dz))
    {
        return false;
    }
    if !state
        .hot_world
        .set_destination(npc_id, dx as f32, dy as f32, dz as f32, walk_spd as f32)
    {
        return false;
    }
    let switched_to_walk = if let Some(npc) = state.npc_world.npcs.get_mut(&npc_id) {
        npc.head = compute_l2_heading(f64::from(dx - ix), f64::from(dy - iy), npc.head);
        let was_running = npc.state_run;
        npc.state_run = false;
        was_running
    } else {
        false
    };
    state.npc_world.active_wander_npcs.insert(npc_id);
    if switched_to_walk {
        let walk_pkt = l2_c4_protocol::game_responses::encode_walk_and_run(npc_id as i32, 0);
        broadcast_to_npc_viewers(state, npc_id, None, &walk_pkt, outbound);
    }
    let move_pkt = encode_move_to_location(npc_id as i32, dx, dy, dz, ix, iy, iz);
    broadcast_to_npc_viewers(state, npc_id, None, &move_pkt, outbound);
    true
}

/// Teleports an NPC immediately to `(x, y, z)` and notifies viewers with `TeleportToLocation (0x28)`.
pub(super) fn teleport_npc_to(
    state: &mut WorldState,
    npc_id: u32,
    x: i32,
    y: i32,
    z: i32,
    head: i32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let _ = state.hot_world.stop_movement(npc_id);
    let _ = state.hot_world.set_position(npc_id, x as f32, y as f32, z as f32);
    state.aoi_grid.upsert(npc_id, f64::from(x), f64::from(y));
    if let Some(npc) = state.npc_world.npcs.get_mut(&npc_id) {
        npc.head = head;
    }
    let tp_pkt = l2_c4_protocol::game_responses::encode_teleport_to_location(
        npc_id as i32,
        x,
        y,
        z,
        head,
    );
    broadcast_to_npc_viewers(state, npc_id, None, &tp_pkt, outbound);
}

/// Resets a living raid boss (and its surviving linked minions) back to spawn home
/// with 100% HP/MP, cleared hate/combat, `TeleportToLocation (0x28)`, and `StatusUpdate (0x0e)`.
pub(super) fn raid_boss_leash_reset_home(
    state: &mut WorldState,
    boss_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((home_x, home_y, home_z, head, max_hp, max_mp)) = state
        .npc_world
        .npcs
        .get(&boss_id)
        .filter(|n| !n.dead)
        .map(|n| (n.home_x, n.home_y, n.home_z, n.head, n.template.effective_max_hp().max(1.0) as f32, n.template.max_mp.max(0.0) as f32))
    else {
        return;
    };
    let reset_one = |state: &mut WorldState, id: u32, x: i32, y: i32, z: i32, h: i32, mhp: f32, mmp: f32, outbound: &mut Vec<OutboundCmd>| {
        teleport_npc_to(state, id, x, y, z, h, outbound);
        let _ = state.hot_world.set_vitals(id, mhp, mhp, mmp, mmp, 0.0, 0.0);
        if let Some(snap) = state.hot_world.get_entity(id) {
            let _ = state.hot_world.set_flags(id, snap.flags & !FLAG_COMBAT);
        }
        state.npc_world.npc_hate.remove(&id);
        state.npc_world.npc_effects.remove(&id);
        state.npc_world.npc_last_debuff_at_ms.remove(&id);
        if let Some(n) = state.npc_world.npcs.get_mut(&id) {
            n.combat = None;
            n.state_attack = false;
            n.state_run = false;
        }
        let su_pkt = l2_c4_protocol::game_responses::encode_status_update(
            id as i32,
            &[9, 10, 11, 12],
            &[
                f64::from(mhp.round()),
                f64::from(mhp.round()),
                f64::from(mmp.round()),
                f64::from(mmp.round()),
            ],
        );
        let stop_stance = l2_c4_protocol::game_responses::encode_auto_attack_stop(id as i32);
        let walk_pkt = l2_c4_protocol::game_responses::encode_walk_and_run(id as i32, 0);
        broadcast_to_npc_viewers(state, id, None, &su_pkt, outbound);
        broadcast_to_npc_viewers(state, id, None, &stop_stance, outbound);
        broadcast_to_npc_viewers(state, id, None, &walk_pkt, outbound);
    };

    reset_one(state, boss_id, home_x, home_y, home_z, head, max_hp, max_mp, outbound);

    let minion_ids = state
        .npc_world
        .minions_by_leader
        .get(&boss_id)
        .cloned()
        .unwrap_or_default();
    let count = minion_ids.len().max(1) as f64;
    for (idx, mid) in minion_ids.into_iter().enumerate() {
        let Some((m_head, m_max_hp, m_max_mp)) = state
            .npc_world
            .npcs
            .get(&mid)
            .filter(|n| !n.dead)
            .map(|n| (n.head, n.template.effective_max_hp().max(1.0) as f32, n.template.max_mp.max(0.0) as f32))
        else {
            continue;
        };
        let angle = (idx as f64 / count) * std::f64::consts::TAU;
        let mx = home_x.saturating_add((angle.cos() * 70.0).round() as i32);
        let my = home_y.saturating_add((angle.sin() * 70.0).round() as i32);
        reset_one(state, mid, mx, my, home_z, m_head, m_max_hp, m_max_mp, outbound);
    }
}

/// Spawns an NPC template (including any linked raid minions) at `(x, y, z)` for GM `.admin`.
#[allow(clippy::too_many_arguments)]
pub(super) fn spawn_admin_npc(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    template_id: u32,
    x: i32,
    y: i32,
    z: i32,
    head: i32,
    outbound: &mut Vec<OutboundCmd>,
) -> Option<u32> {
    let tmpl = world_data.npc_templates.get(&template_id)?;
    let aggro_radius = world_data
        .npc_aggro_ranges
        .get(&template_id)
        .copied()
        .unwrap_or(DEFAULT_HOSTILE_AGGRO_RANGE);
    let (clan_name, help_radius) = world_data
        .npc_clans
        .get(&template_id)
        .map(|c| (Arc::from(c.clan_name.as_str()), c.help_radius))
        .unwrap_or_else(|| (Arc::from(""), 0.0));
    let bp = Arc::new(SpawnBlueprint {
        template: Arc::clone(tmpl),
        fixed_coord: Some(NpcSpawnCoord {
            loc_x: x,
            loc_y: y,
            loc_z: z,
            head,
        }),
        bounds: Arc::from([]),
        respawn_sec: 0,
        bias_sec: 0,
        period: SpawnPeriod::Always,
        aggro_radius,
        clan_name,
        help_radius,
        has_spoils: npc_has_spoils(world_data, template_id),
    });
    let (npc_id, sx, sy, sz) = spawn_instance_from_blueprint(
        &mut state.npc_world,
        &mut state.hot_world,
        &mut state.aoi_grid,
        &bp,
    )?;
    let spawn_now_ms = state.wall_clock.now_ms();
    state
        .npc_world
        .social_assist_spawn_at_ms
        .insert(npc_id, spawn_now_ms);
    let aoi_radius = state.npc_world.aoi_radius;
    let show_monster_level = state.npc_world.show_monster_level;
    notify_npc_spawned_to_nearby(
        state,
        npc_id,
        f64::from(sx),
        f64::from(sy),
        aoi_radius,
        show_monster_level,
        outbound,
    );
    let minions = spawn_minions_for_leader(
        npc_id,
        template_id,
        sx,
        sy,
        sz,
        SpawnPeriod::Always,
        &mut state.npc_world,
        &mut state.hot_world,
        &mut state.aoi_grid,
    );
    for (mid, mx, my) in minions {
        state
            .npc_world
            .social_assist_spawn_at_ms
            .insert(mid, spawn_now_ms);
        notify_npc_spawned_to_nearby(
            state,
            mid,
            f64::from(mx),
            f64::from(my),
            aoi_radius,
            show_monster_level,
            outbound,
        );
    }
    Some(npc_id)
}

/// Checks if a post-combat living NPC is away from its spawn home and starts a
/// walk back toward `(home_x, home_y, home_z)` (`npc.ai.wander_return`).
pub(super) fn npc_return_home_step(
    state: &mut WorldState,
    npc_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    use l2_hot_world_core::npc_ai::{
        compute_wander_destination, npc_is_away_from_home, WANDER_AWAY_THRESHOLD,
    };

    let Some(snap) = state.hot_world.get_entity(npc_id) else {
        return false;
    };
    if (snap.flags & FLAG_ALIVE) == 0 || (snap.flags & FLAG_TOWN_GUARD) != 0 {
        return false;
    }
    let Some(npc) = state.npc_world.npcs.get(&npc_id) else {
        return false;
    };
    let is_regular_raid_boss = npc.template.raid_boss
        && l2_world_data::spawn::grand_boss_respawn_hours(npc.template.self_id).is_none();
    if npc.dead
        || npc.combat.is_some()
        || npc.blueprint.is_none()
        || (!is_regular_raid_boss && (npc.template.kind != "Monster" || npc.template.raid_boss))
        || npc.template.walk_spd <= 0
    {
        return false;
    }
    let nx = f64::from(snap.x);
    let ny = f64::from(snap.y);
    let nz = f64::from(snap.z);
    let hx = f64::from(npc.home_x);
    let hy = f64::from(npc.home_y);
    let hz = f64::from(npc.home_z);
    let dist_home = (nx - hx).hypot(ny - hy);
    let (inside_from, home_inside) =
        npc_territory_membership(npc.blueprint.as_ref(), nx, ny, hx, hy);
    if !npc_is_away_from_home(dist_home, inside_from, home_inside) {
        return false;
    }
    let (away, dest_x, dest_y, _) =
        compute_wander_destination(nx, ny, nz, hx, hy, 0.5, dist_home.max(WANDER_AWAY_THRESHOLD));
    let (tx, ty) = if away { (dest_x, dest_y) } else { (hx, hy) };
    let walk_spd = npc.template.walk_spd;
    start_npc_walk(state, npc_id, nx, ny, nz, tx, ty, hz, walk_spd, outbound)
}

/// Bounded 1 Hz idle NPC wander and return-home sweep (`npc.ai.wander_return`).
///
/// Only evaluates living monster NPCs inside online players' AOI radius and
/// enforces `WANDER_MAX_ACTIVE_WALKS` / `WANDER_MAX_GEO_CHECKS` per tick.
pub(super) fn tick_npc_wander(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    now_ms: u64,
    aoi_radius: f64,
    outbound: &mut Vec<OutboundCmd>,
) {
    use l2_hot_world_core::npc_ai::{
        compute_wander_destination, is_npc_wander_eligible, npc_is_away_from_home,
        should_wander_this_tick, WanderEligibilityInput, WANDER_AWAY_THRESHOLD,
        WANDER_MAX_ACTIVE_WALKS, WANDER_MAX_GEO_CHECKS, WANDER_WALK_RATE,
    };

    if now_ms < state.npc_world.next_wander_tick_ms {
        return;
    }
    state.npc_world.next_wander_tick_ms = now_ms.saturating_add(1_000);

    // Sync AOI positions for active wanderers and prune stopped/dead/fighting ones.
    let mut finished = Vec::new();
    for &npc_id in &state.npc_world.active_wander_npcs {
        let Some(snap) = state.hot_world.get_entity(npc_id) else {
            finished.push(npc_id);
            continue;
        };
        state
            .aoi_grid
            .upsert(npc_id, f64::from(snap.x), f64::from(snap.y));
        let moving = (snap.flags & l2_hot_world_core::FLAG_MOVING) != 0;
        let alive = (snap.flags & FLAG_ALIVE) != 0;
        let in_combat = state
            .npc_world
            .npcs
            .get(&npc_id)
            .is_none_or(|n| n.dead || n.combat.is_some());
        if !moving || !alive || in_combat {
            finished.push(npc_id);
        }
    }
    for npc_id in finished {
        state.npc_world.active_wander_npcs.remove(&npc_id);
    }

    if state.npc_world.active_wander_npcs.len() >= WANDER_MAX_ACTIVE_WALKS {
        return;
    }

    let player_coords: Vec<(f64, f64)> = state
        .char_to_conn
        .keys()
        .filter_map(|&cid| {
            let snap = state.hot_world.get_entity(cid as u32)?;
            Some((f64::from(snap.x), f64::from(snap.y)))
        })
        .collect();
    if player_coords.is_empty() {
        return;
    }

    let mut seen = HashSet::new();
    let mut candidates = Vec::new();
    for (px, py) in player_coords {
        for entity_id in state.aoi_grid.query_radius(px, py, aoi_radius) {
            if entity_id >= INITIAL_NPC_OBJECT_ID
                && state.npc_world.npcs.contains_key(&entity_id)
                && seen.insert(entity_id)
            {
                candidates.push(entity_id);
            }
        }
    }

    let cand_len = candidates.len();
    if cand_len == 0 {
        return;
    }
    let start_idx = state.npc_world.wander_cursor % cand_len;
    let mut visited = 0usize;
    let mut checked = 0usize;
    for offset in 0..cand_len {
        if checked >= WANDER_MAX_GEO_CHECKS
            || state.npc_world.active_wander_npcs.len() >= WANDER_MAX_ACTIVE_WALKS
        {
            break;
        }
        visited += 1;
        let npc_id = candidates[(start_idx + offset) % cand_len];
        let Some(snap) = state.hot_world.get_entity(npc_id) else {
            continue;
        };
        let Some(npc) = state.npc_world.npcs.get(&npc_id) else {
            continue;
        };
        let input = WanderEligibilityInput {
            kind: &npc.template.kind,
            has_spawn_def: npc.blueprint.is_some(),
            siege_guard: false,
            excluded: world_data
                .npc_wander_exclusions
                .contains(&npc.template.self_id),
            raid_boss: npc.template.raid_boss,
            summon: state.npc_world.summons.contains_key(&npc_id),
            pet: false,
            minion: state.npc_world.minion_leader_by_npc.contains_key(&npc_id),
            quest_monster: false,
            town_guard: (snap.flags & FLAG_TOWN_GUARD) != 0,
            alive: !npc.dead && (snap.flags & FLAG_ALIVE) != 0,
            in_combat: npc.combat.is_some() || (snap.flags & FLAG_COMBAT) != 0,
            in_motion: (snap.flags & l2_hot_world_core::FLAG_MOVING) != 0,
            blocked: false,
            invisible: false,
            walk_spd: f64::from(npc.template.walk_spd),
        };
        if !is_npc_wander_eligible(&input) {
            continue;
        }
        checked += 1;

        let nx = f64::from(snap.x);
        let ny = f64::from(snap.y);
        let nz = f64::from(snap.z);
        let hx = f64::from(npc.home_x);
        let hy = f64::from(npc.home_y);
        let hz = f64::from(npc.home_z);
        let walk_spd = npc.template.walk_spd;
        let dist_home = (nx - hx).hypot(ny - hy);
        let (inside_from, home_inside) =
            npc_territory_membership(npc.blueprint.as_ref(), nx, ny, hx, hy);
        let away = npc_is_away_from_home(dist_home, inside_from, home_inside);
        let roll = state.npc_world.rng.next_f64();
        if !away && !should_wander_this_tick(roll, WANDER_WALK_RATE) {
            continue;
        }
        let rand_offset = state.npc_world.rng.next_f64();
        let (computed_away, dest_x, dest_y, _) =
            compute_wander_destination(nx, ny, nz, hx, hy, rand_offset, WANDER_AWAY_THRESHOLD);
        let (tx, ty, tz) = if away && !computed_away {
            (hx, hy, hz)
        } else {
            (dest_x, dest_y, nz)
        };
        if !away {
            if let Some(bp) = npc.blueprint.as_ref() {
                if bp.bounds.len() >= 3 && !point_in_polygon(tx, ty, &bp.bounds) {
                    continue;
                }
            }
        }
        start_npc_walk(state, npc_id, nx, ny, nz, tx, ty, tz, walk_spd, outbound);
    }
    state.npc_world.wander_cursor = (start_idx + visited) % cand_len;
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
        assert!(
            world_data.npc_wander_exclusions.len() > 500,
            "expected C4 wander exclusions from data/Npcs/wander-exclusions.json"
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

    #[test]
    fn npc_wander_moves_eligible_skips_excluded_and_returns_home_after_combat() {
        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = LoadedWorldData::load_from_dir(&data_dir).expect("load real data");
        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let mut state = WorldState {
            sim: WorldSim::default(),
            sessions: HashMap::new(),
            char_to_conn: HashMap::new(),
            hot_world: HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            geodata: geodata::NativeGeodata::new(std::path::PathBuf::new()),
            npc_world: NpcWorld::new(7),
            ground_items: GroundItemWorld::new(),
            arena_duel: None,
            clock: MultiRateClock::new(start_ms),
            wall_clock,
            tick_count: 0,
            last_committed_pos: HashMap::new(),
            last_checkpoint_ms: start_ms,
            closing: false,
            scratch_combat_conns: Vec::new(),
            aoi_online_scratch: Vec::new(),
            aoi_scratch_ids: Vec::new(),
            aoi_desired_actors: HashSet::new(),
            aoi_desired_npcs: HashSet::new(),
            aoi_desired_ground_items: HashSet::new(),
            aoi_arrived_actors: Vec::new(),
            aoi_departed_actors: Vec::new(),
            aoi_arrived_npcs: Vec::new(),
            aoi_departed_npcs: Vec::new(),
            aoi_arrived_ground_items: Vec::new(),
            aoi_departed_ground_items: Vec::new(),
        };

        // Spawn one eligible Monster (Gremlin 5198) and one excluded NPC from wander-exclusions.json.
        let excluded_id = *world_data
            .npc_wander_exclusions
            .iter()
            .find(|id| {
                world_data
                    .npc_templates
                    .get(id)
                    .is_some_and(|t| t.kind == "Monster" && !t.raid_boss && t.walk_spd > 0)
            })
            .expect("at least one excluded Monster template in wander-exclusions.json");
        let gremlin_tmpl = Arc::clone(world_data.npc_templates.get(&5198).expect("Gremlin 5198"));
        let excluded_tmpl = Arc::clone(world_data.npc_templates.get(&excluded_id).expect("excluded"));

        let mk_bp = |tmpl: Arc<NpcTemplate>| {
            Arc::new(SpawnBlueprint {
                template: tmpl,
                fixed_coord: Some(NpcSpawnCoord {
                    loc_x: 1000,
                    loc_y: 1000,
                    loc_z: -100,
                    head: 0,
                }),
                bounds: Arc::from([]),
                respawn_sec: 60,
                bias_sec: 0,
                period: SpawnPeriod::Always,
                aggro_radius: 0.0,
                clan_name: Arc::from(""),
                help_radius: 0.0,
                has_spoils: false,
            })
        };
        let (mob_id, _, _, _) = spawn_instance_from_blueprint(
            &mut state.npc_world,
            &mut state.hot_world,
            &mut state.aoi_grid,
            &mk_bp(gremlin_tmpl),
        )
        .unwrap();
        let (ex_id, _, _, _) = spawn_instance_from_blueprint(
            &mut state.npc_world,
            &mut state.hot_world,
            &mut state.aoi_grid,
            &mk_bp(excluded_tmpl),
        )
        .unwrap();

        // Add an online player watching both NPCs.
        let player_id = 2_000_001u32;
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: player_id,
            flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
            hp: 100.0,
            max_hp: 100.0,
            mp: 100.0,
            max_mp: 100.0,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: 1.0,
            mp_regen: 1.0,
            cp_regen: 0.0,
            x: 1050.0,
            y: 1050.0,
            z: -100.0,
            move_speed: 120.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        let mut session = ConnSession::new([0u8; 8]);
        session.phase = ConnPhase::InWorld;
        session.known_npcs.insert(mob_id);
        session.known_npcs.insert(ex_id);
        state.sessions.insert(1, session);
        state.char_to_conn.insert(i64::from(player_id), 1);

        // Run wander sweeps until eligible Gremlin starts moving; excluded NPC must never move.
        let mut mob_moved = false;
        let mut now_ms = 1_000u64;
        for _ in 0..300 {
            let mut out = Vec::new();
            tick_npc_wander(&world_data, &mut state, now_ms, 3200.0, &mut out);
            now_ms += 1_000;
            if state
                .hot_world
                .get_entity(mob_id)
                .is_some_and(|s| (s.flags & l2_hot_world_core::FLAG_MOVING) != 0)
            {
                mob_moved = true;
                assert!(
                    out.iter().any(|cmd| matches!(cmd, OutboundCmd::Send(1, _))),
                    "wander move must emit MoveToLocation to viewer"
                );
                break;
            }
        }
        assert!(mob_moved, "eligible idle monster must eventually wander");
        assert_eq!(
            state.hot_world.get_entity(ex_id).unwrap().flags & l2_hot_world_core::FLAG_MOVING,
            0,
            "excluded NPC must stay put during wander sweeps"
        );

        // Return-home after combat: move mob >400u from home (1000,1000) and call npc_return_home_step.
        let _ = state.hot_world.stop_movement(mob_id);
        let _ = state.hot_world.set_position(mob_id, 1700.0, 1000.0, -100.0);
        state.npc_world.active_wander_npcs.remove(&mob_id);
        let mut out = Vec::new();
        assert!(
            npc_return_home_step(&mut state, mob_id, &mut out),
            "away-from-home living monster must start walking home"
        );
        assert_ne!(
            state.hot_world.get_entity(mob_id).unwrap().flags & l2_hot_world_core::FLAG_MOVING,
            0
        );
        assert!(
            out.iter().any(|cmd| match cmd {
                OutboundCmd::Send(1, framed) => {
                    unframe_body(framed).is_ok_and(|b| b.first() == Some(&0x01))
                }
                _ => false,
            }),
            "return-home must emit MoveToLocation (0x01)"
        );

        // Negative control: at home (<=400u) does not trigger return-home.
        let _ = state.hot_world.stop_movement(mob_id);
        let _ = state.hot_world.set_position(mob_id, 1100.0, 1000.0, -100.0);
        out.clear();
        assert!(!npc_return_home_step(&mut state, mob_id, &mut out));
        assert!(out.is_empty());

        // Narrow territory polygon check: an idle monster inside a tight box must
        // never step outside its polygon bounds on wander ticks.
        let narrow_bounds: Arc<[NpcTerritoryBound]> = Arc::from([
            NpcTerritoryBound { loc_x: 980, loc_y: 980, min_z: -200, max_z: 0 },
            NpcTerritoryBound { loc_x: 1020, loc_y: 980, min_z: -200, max_z: 0 },
            NpcTerritoryBound { loc_x: 1020, loc_y: 1020, min_z: -200, max_z: 0 },
            NpcTerritoryBound { loc_x: 980, loc_y: 1020, min_z: -200, max_z: 0 },
        ]);
        let narrow_bp = Arc::new(SpawnBlueprint {
            template: Arc::clone(world_data.npc_templates.get(&5198).expect("Gremlin 5198")),
            fixed_coord: Some(NpcSpawnCoord {
                loc_x: 1000,
                loc_y: 1000,
                loc_z: -100,
                head: 0,
            }),
            bounds: Arc::clone(&narrow_bounds),
            respawn_sec: 60,
            bias_sec: 0,
            period: SpawnPeriod::Always,
            aggro_radius: 0.0,
            clan_name: Arc::from(""),
            help_radius: 0.0,
            has_spoils: false,
        });
        let (narrow_id, _, _, _) = spawn_instance_from_blueprint(
            &mut state.npc_world,
            &mut state.hot_world,
            &mut state.aoi_grid,
            &narrow_bp,
        )
        .unwrap();
        state.sessions.get_mut(&1).unwrap().known_npcs.insert(narrow_id);
        for _ in 0..100 {
            let mut wout = Vec::new();
            tick_npc_wander(&world_data, &mut state, now_ms, 3200.0, &mut wout);
            now_ms += 1_000;
            if state
                .hot_world
                .get_entity(narrow_id)
                .is_some_and(|s| (s.flags & l2_hot_world_core::FLAG_MOVING) != 0)
            {
                let mut found_dest = None;
                for cmd in &wout {
                    if let OutboundCmd::Send(1, framed) = cmd {
                        if let Ok(body) = unframe_body(framed) {
                            if body.len() >= 17 && body[0] == 0x01 {
                                let oid = u32::from_le_bytes([body[1], body[2], body[3], body[4]]);
                                if oid == narrow_id {
                                    let tx = i32::from_le_bytes([body[5], body[6], body[7], body[8]]);
                                    let ty = i32::from_le_bytes([body[9], body[10], body[11], body[12]]);
                                    found_dest = Some((tx, ty));
                                }
                            }
                        }
                    }
                }
                if let Some((tx, ty)) = found_dest {
                    assert!(
                        point_in_polygon(f64::from(tx), f64::from(ty), &narrow_bounds),
                        "wander destination ({tx}, {ty}) must stay inside narrow territory polygon"
                    );
                }
                let _ = state.hot_world.stop_movement(narrow_id);
            }
        }

        // Rotating cursor check: with >32 eligible monsters in AOI, wander_cursor advances
        // across ticks so monsters past index 32 are visited instead of starving.
        let mut extra_ids = Vec::new();
        let gremlin_tmpl2 = Arc::clone(world_data.npc_templates.get(&5198).expect("Gremlin 5198"));
        for _ in 0..40 {
            let (id, _, _, _) = spawn_instance_from_blueprint(
                &mut state.npc_world,
                &mut state.hot_world,
                &mut state.aoi_grid,
                &mk_bp(Arc::clone(&gremlin_tmpl2)),
            )
            .unwrap();
            extra_ids.push(id);
        }
        state.npc_world.wander_cursor = 0;
        let mut wout = Vec::new();
        tick_npc_wander(&world_data, &mut state, now_ms, 3200.0, &mut wout);
        let c1 = state.npc_world.wander_cursor;
        assert!(c1 > 0, "wander_cursor must advance after checking first batch");
        now_ms += 1_000;
        wout.clear();
        tick_npc_wander(&world_data, &mut state, now_ms, 3200.0, &mut wout);
        assert_ne!(state.npc_world.wander_cursor, c1, "wander_cursor must keep rotating across ticks");
        let _ = extra_ids;
    }

    #[test]
    fn d4_npc_hate_table_retargets_and_corpse_decay_uses_core_retry_constants() {
        let mut nw = NpcWorld::new(7);
        // Engage seeds 1.0 hate; damage adds aggro; most-hated wins.
        assert_eq!(nw.engage_npc_hate(1001, 10, false), Some(10));
        assert_eq!(nw.record_npc_hate(1001, 20, 150.0), Some(20));
        // Calling engage_npc_hate with skip_aggro=true after damage must not double-count +1.0.
        assert_eq!(nw.engage_npc_hate(1001, 20, true), Some(20));
        assert_eq!(
            nw.npc_hate[&1001]
                .iter()
                .find(|(id, _)| id == "20")
                .map(|(_, h)| *h),
            Some(150.0)
        );
        assert_eq!(nw.record_npc_hate(1001, 10, 200.0), Some(10));
        // Removing top target retargets to next most-hated instead of dropping immediately.
        assert_eq!(nw.remove_npc_hate_target(1001, 10), Some(20));
        assert_eq!(nw.remove_npc_hate_target(1001, 20), None);
        assert!(!nw.npc_hate.contains_key(&1001));
        assert_eq!(CORPSE_DECAY_RETRY_DELAY_MS, 1_000);
        assert_eq!(MAX_CORPSE_DECAY_FAILURES, 3);
    }

    #[test]
    fn day_night_spawn_period_switches_and_territory_geodata_retries() {
        assert!(spawn_period_active(SpawnPeriod::Always, false));
        assert!(spawn_period_active(SpawnPeriod::Always, true));
        assert!(spawn_period_active(SpawnPeriod::Day, false));
        assert!(!spawn_period_active(SpawnPeriod::Day, true));
        assert!(!spawn_period_active(SpawnPeriod::Night, false));
        assert!(spawn_period_active(SpawnPeriod::Night, true));

        use crate::data_loader::NpcSpawnArea;
        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let real = LoadedWorldData::load_from_dir(&data_dir).expect("load real data");
        let mut world_data = LoadedWorldData::minimal_builtin();
        let tmpl = Arc::clone(real.npc_templates.get(&5198).expect("Gremlin 5198"));
        let mut night_tmpl = (*tmpl).clone();
        night_tmpl.self_id = 5199;
        night_tmpl.name = "NightMob".to_string();
        let mut mixed_tmpl = (*tmpl).clone();
        mixed_tmpl.self_id = 5200;
        mixed_tmpl.name = "MixedMob".to_string();
        world_data.add_test_npc(
            (*tmpl).clone(),
            crate::data_loader::NpcSpawnArea {
                self_id: "day_area".to_string(),
                bounds: Vec::new(),
                spawns: vec![NpcSpawnDef {
                    self_id: 5198,
                    name: "DayMob".to_string(),
                    coords: vec![NpcSpawnCoord { loc_x: 100, loc_y: 100, loc_z: 0, head: 0 }],
                    total: 1,
                    respawn_sec: 10,
                    bias_sec: 0,
                    period: SpawnPeriod::Day,
                }],
            },
        );
        world_data.add_test_npc(
            night_tmpl,
            crate::data_loader::NpcSpawnArea {
                self_id: "night_area".to_string(),
                bounds: Vec::new(),
                spawns: vec![NpcSpawnDef {
                    self_id: 5199,
                    name: "NightMob".to_string(),
                    coords: vec![
                        NpcSpawnCoord { loc_x: 120, loc_y: 100, loc_z: 0, head: 0 },
                        NpcSpawnCoord { loc_x: 140, loc_y: 100, loc_z: 0, head: 0 },
                    ],
                    total: 1,
                    respawn_sec: 10,
                    bias_sec: 0,
                    period: SpawnPeriod::Night,
                }],
            },
        );
        world_data.add_test_npc(
            mixed_tmpl,
            crate::data_loader::NpcSpawnArea {
                self_id: "mixed_area".to_string(),
                bounds: Vec::new(),
                spawns: vec![
                    NpcSpawnDef {
                        self_id: 5200,
                        name: "MixedMob".to_string(),
                        coords: vec![NpcSpawnCoord { loc_x: 160, loc_y: 100, loc_z: 0, head: 0 }],
                        total: 1,
                        respawn_sec: 10,
                        bias_sec: 0,
                        period: SpawnPeriod::Day,
                    },
                    NpcSpawnDef {
                        self_id: 5200,
                        name: "MixedMob".to_string(),
                        coords: vec![NpcSpawnCoord { loc_x: 180, loc_y: 100, loc_z: 0, head: 0 }],
                        total: 1,
                        respawn_sec: 10,
                        bias_sec: 0,
                        period: SpawnPeriod::Night,
                    },
                ],
            },
        );

        let mut hot = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut grid = SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut nw = NpcWorld::new(11);
        assert_eq!(spawn_initial_npcs_for_period(&world_data, &mut nw, &mut hot, &mut grid, false), 2);
        assert!(nw.npcs.values().any(|n| n.template.self_id == 5198));
        assert!(!nw.npcs.values().any(|n| n.template.self_id == 5199));
        assert_eq!(nw.npcs.values().filter(|n| n.template.self_id == 5200).count(), 1);

        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let mut state = WorldState {
            sim: WorldSim::default(),
            sessions: HashMap::new(),
            char_to_conn: HashMap::new(),
            hot_world: hot,
            aoi_grid: grid,
            geodata: geodata::NativeGeodata::new(std::path::PathBuf::new()),
            npc_world: nw,
            ground_items: GroundItemWorld::new(),
            arena_duel: None,
            clock: MultiRateClock::new(start_ms),
            wall_clock,
            tick_count: 0,
            last_committed_pos: HashMap::new(),
            last_checkpoint_ms: start_ms,
            closing: false,
            scratch_combat_conns: Vec::new(),
            aoi_online_scratch: Vec::new(),
            aoi_scratch_ids: Vec::new(),
            aoi_desired_actors: HashSet::new(),
            aoi_desired_npcs: HashSet::new(),
            aoi_desired_ground_items: HashSet::new(),
            aoi_arrived_actors: Vec::new(),
            aoi_departed_actors: Vec::new(),
            aoi_arrived_npcs: Vec::new(),
            aoi_departed_npcs: Vec::new(),
            aoi_arrived_ground_items: Vec::new(),
            aoi_departed_ground_items: Vec::new(),
        };
        // Keep the Day instance of mixed self_id 5200 alive in combat across the flip to Night.
        let mixed_day_id = state
            .npc_world
            .npcs
            .values()
            .find(|n| n.template.self_id == 5200)
            .unwrap()
            .id;
        state.npc_world.npcs.get_mut(&mixed_day_id).unwrap().combat = Some(NpcCombatState {
            target_id: 1,
            swing_end_ms: 0,
            combat_active_at_ms: 0,
            combat_start_at_ms: 0,
            pending_hit: None,
            unreachable_since_ms: None,
        });
        let mut out = Vec::new();
        let mut p_sess = ConnSession::new([0u8; 8]);
        p_sess.phase = ConnPhase::InWorld;
        state.sessions.insert(99, p_sess);
        assert!(sync_day_night_spawns(&world_data, &mut state, true, 3200.0, true, &mut out));
        let sent_ops = |cmds: &[OutboundCmd]| -> Vec<u8> {
            cmds.iter()
                .filter_map(|c| match c {
                    OutboundCmd::Send(99, frame) => unframe_body(frame).ok().and_then(|b| b.first().copied()),
                    _ => None,
                })
                .collect()
        };
        assert!(
            sent_ops(&out).contains(&0x1d),
            "Day->Night transition must broadcast SunSet (0x1d)"
        );
        let mut noop_out = Vec::new();
        assert!(!sync_day_night_spawns(&world_data, &mut state, true, 3200.0, true, &mut noop_out));
        assert!(sent_ops(&noop_out).is_empty(), "unchanged period must not re-broadcast");
        assert!(!state.npc_world.npcs.values().any(|n| n.template.self_id == 5198));
        assert_eq!(
            state.npc_world.npcs.values().filter(|n| n.template.self_id == 5199).count(),
            2,
            "multi-coord NightMob spawns both coords"
        );
        assert_eq!(
            state.npc_world.npcs.values().filter(|n| n.template.self_id == 5200).count(),
            2,
            "surviving Day instance of mixed self_id must not suppress its Night spawn"
        );
        // Simulate one multi-coord NightMob surviving in combat across Day flip: flipping back
        // to Night must NOT duplicate the occupied coord AND must still repopulate the empty coord.
        let night_id = state
            .npc_world
            .npcs
            .values()
            .find(|n| n.template.self_id == 5199 && n.blueprint.as_ref().unwrap().fixed_coord.unwrap().loc_x == 120)
            .unwrap()
            .id;
        state.npc_world.npcs.get_mut(&night_id).unwrap().combat = Some(NpcCombatState {
            target_id: 1,
            swing_end_ms: 0,
            combat_active_at_ms: 0,
            combat_start_at_ms: 0,
            pending_hit: None,
            unreachable_since_ms: None,
        });
        let mut day_out = Vec::new();
        assert!(sync_day_night_spawns(&world_data, &mut state, false, 3200.0, true, &mut day_out));
        assert!(
            sent_ops(&day_out).contains(&0x1c),
            "Night->Day transition must broadcast SunRise (0x1c)"
        );
        assert_eq!(
            state.npc_world.npcs.values().filter(|n| n.template.self_id == 5199).count(),
            1,
            "in-combat NightMob survives Day flip while idle coord despawns"
        );
        sync_day_night_spawns(&world_data, &mut state, true, 3200.0, true, &mut out);
        assert_eq!(
            state.npc_world.npcs.values().filter(|n| n.template.self_id == 5199).count(),
            2,
            "flipping back to Night repopulates the missing coord without duplicating the occupied one"
        );
        let mut xs: Vec<i32> = state
            .npc_world
            .npcs
            .values()
            .filter(|n| n.template.self_id == 5199)
            .map(|n| n.blueprint.as_ref().unwrap().fixed_coord.unwrap().loc_x)
            .collect();
        xs.sort();
        assert_eq!(xs, vec![120, 140]);

        // Territory sampling with geodata snaps Z to floor_z inside [min_z, max_z].
        let (idx, bytes) = super::geodata::NativeGeodata::test_region_with_wall_block(-200, 200, 300, 100);
        let mut geo = super::geodata::NativeGeodata::new(std::path::PathBuf::new());
        geo.register_test_region(20, 18, idx, bytes).unwrap();
        let bounds = vec![
            NpcTerritoryBound { loc_x: 64, loc_y: 64, min_z: -260, max_z: -150 },
            NpcTerritoryBound { loc_x: 220, loc_y: 64, min_z: -260, max_z: -150 },
            NpcTerritoryBound { loc_x: 220, loc_y: 220, min_z: -260, max_z: -150 },
            NpcTerritoryBound { loc_x: 64, loc_y: 220, min_z: -260, max_z: -150 },
        ];
        let mut rng = CombatRng::new(9);
        let (_, _, gz) = sample_territory_point(&bounds, Some(&mut geo), &mut rng);
        assert_eq!(gz, -200, "geodata territory sampling must snap Z to floor (-200)");
    }

    #[test]
    fn wave2b_spawns_grand_boss_minions_ambient_and_seal_managed_exclusions() {
        let data_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let mut wd = LoadedWorldData::load_from_dir(&data_dir).expect("load real data");

        // TON14/L2Solo#215: 656 Lesser Giant Scout deduplicated (110 -> 55); sparse catacombs carry full coords.
        let mut scout_656_total = 0u32;
        let mut catacomb_coords = HashMap::new();
        for area in &wd.npc_spawns {
            for s in &area.spawns {
                let real = if s.coords.is_empty() { s.total } else { s.coords.len() as u32 };
                if s.self_id == 656 {
                    scout_656_total += real;
                }
                for key in ["CatacombOfTheHeretic", "CatacombOfTheApostate", "CatacombOfTheForbiddenPath"] {
                    if area.self_id.contains(key) {
                        *catacomb_coords.entry(key).or_insert(0u32) += real;
                    }
                }
            }
        }
        assert_eq!(scout_656_total, 55, "656 Lesser Giant Scout must be deduplicated to 55");
        assert_eq!(catacomb_coords.get("CatacombOfTheHeretic").copied(), Some(244));
        assert_eq!(catacomb_coords.get("CatacombOfTheApostate").copied(), Some(252));
        assert_eq!(catacomb_coords.get("CatacombOfTheForbiddenPath").copied(), Some(124));

        // TON14/L2Solo#355: catalogue retains seal-managed ids [10283, 10286, 8092] while live spawn skips them.
        assert!(wd.npc_spawns.iter().any(|a| a.spawns.iter().any(|s| s.self_id == 10283)));
        assert!(wd.npc_spawns.iter().any(|a| a.spawns.iter().any(|s| s.self_id == 10286)));
        assert!(wd.npc_spawns.iter().any(|a| a.spawns.iter().any(|s| s.self_id == 8092)));
        let ambient_total: u32 = wd
            .grand_boss_ambient_spawns
            .iter()
            .flat_map(|a| a.spawns.iter())
            .map(|s| if s.coords.is_empty() { s.total } else { s.coords.len() as u32 })
            .sum();
        assert_eq!(
            ambient_total, 0,
            "ambient NPCs 12004 (25) and 12173 (2) are already covered by static c4_mobius_monsters.json"
        );

        let mut nw = NpcWorld::new(42);
        let mut hot = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut grid = SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let spawned = spawn_initial_npcs_for_period(&wd, &mut nw, &mut hot, &mut grid, false);
        assert!(spawned > 25_000, "world must spawn full monster + minion roster, got {spawned}");
        let ambient_spawned = spawn_extra_npc_areas(
            &wd.grand_boss_ambient_spawns,
            &wd,
            &mut nw,
            &mut hot,
            &mut grid,
        );
        assert_eq!(ambient_spawned, 0);

        // Exact boot counts for Grand Boss ambient mobs (no double/triple spawn).
        let guard_ant_count = nw.npcs.values().filter(|n| n.template.self_id == 12004).count();
        let riba_iren_count = nw.npcs.values().filter(|n| n.template.self_id == 12173).count();
        assert_eq!(guard_ant_count, 25, "Guard Ant (12004) must spawn exactly 25 times");
        assert_eq!(riba_iren_count, 2, "Riba Iren (12173) must spawn exactly 2 times");

        // Seal-managed ids must not spawn unconditionally in base live world.
        for excluded in l2_world_data::spawn::SEAL_MANAGED_SPAWN_IDS {
            assert!(
                !nw.npcs.values().any(|n| n.template.self_id == excluded),
                "seal-managed id {excluded} must not spawn unconditionally"
            );
        }

        // Queen Ant (12001) spawns with her minions (incl. 12002 Larva with respawn_sec == 0,
        // 12003 Nurse, 12005 Royal Guard with configured offsets/jitter), NOT ambient 12004.
        let qa_oid = nw
            .npcs
            .iter()
            .find_map(|(&id, n)| (n.template.self_id == 12001).then_some(id))
            .expect("Queen Ant must spawn");
        let qa_minions = nw.minions_by_leader.get(&qa_oid).expect("Queen Ant must have minions");
        assert!(!qa_minions.is_empty());
        assert!(
            !qa_minions.iter().any(|mid| nw.npcs.get(mid).is_some_and(|n| n.template.self_id == 12004)),
            "ambient Guard Ant (12004) must not be linked as a Queen Ant minion"
        );
        let royal_guards: Vec<&NpcInstance> = qa_minions
            .iter()
            .filter_map(|mid| nw.npcs.get(mid).filter(|n| n.template.self_id == 12005))
            .collect();
        assert_eq!(royal_guards.len(), 8, "Queen Ant must spawn 8 Royal Guards (12005)");
        assert_eq!(
            royal_guards[0].blueprint.as_ref().unwrap().bias_sec,
            20,
            "Royal Guard (12005) must preserve respawnJitterMs=20000"
        );
        let qa_snap = hot.get_entity(qa_oid).unwrap();
        let rg_snap = hot
            .get_entity(
                *qa_minions
                    .iter()
                    .find(|mid| nw.npcs.get(mid).is_some_and(|n| n.template.self_id == 12005))
                    .unwrap(),
            )
            .unwrap();
        assert_eq!(
            (rg_snap.x as i32 - qa_snap.x as i32, rg_snap.y as i32 - qa_snap.y as i32),
            (400, 0),
            "Royal Guard 0 must use configured offset (400, 0)"
        );
        let larva_oid = qa_minions
            .iter()
            .copied()
            .find(|mid| nw.npcs.get(mid).is_some_and(|n| n.template.self_id == 12002))
            .expect("Queen Ant Larva (12002) must spawn");
        assert_eq!(nw.minion_leader_by_npc.get(&larva_oid).copied(), Some(qa_oid));
        assert_eq!(nw.npcs.get(&larva_oid).unwrap().blueprint.as_ref().unwrap().respawn_sec, 0);
        assert!(
            qa_minions.iter().any(|mid| nw.npcs.get(mid).is_some_and(|n| n.template.self_id == 12003)),
            "Nurse Ant (12003) must spawn with Queen Ant"
        );
        let orfen_oid = nw
            .npcs
            .iter()
            .find_map(|(&id, n)| (n.template.self_id == 12169).then_some(id))
            .expect("Orfen must spawn");
        let orfen_minions = nw.minions_by_leader.get(&orfen_oid).expect("Orfen must have minions");
        assert!(
            !orfen_minions.iter().any(|mid| nw.npcs.get(mid).is_some_and(|n| n.template.self_id == 12173)),
            "ambient Riba Iren (12173) must not be linked as an Orfen minion"
        );

        // Group leader minion positive control: at least one non-boss leader has minions linked.
        assert!(
            nw.minions_by_leader.iter().any(|(&lid, ms)| {
                !ms.is_empty() && nw.npcs.get(&lid).is_some_and(|n| !n.template.raid_boss)
            }),
            "non-boss group leaders must spawn linked minions"
        );

        // Dead minion must not respawn if its leader is dead.
        let nurse_oid = qa_minions
            .iter()
            .copied()
            .find(|mid| nw.npcs.get(mid).is_some_and(|n| n.template.self_id == 12003))
            .expect("Nurse Ant");
        let nurse_bp = Arc::clone(nw.npcs.get(&nurse_oid).unwrap().blueprint.as_ref().unwrap());
        let now_ms = 1_000_000u64;
        nw.npcs.get_mut(&qa_oid).unwrap().dead = true;
        nw.pending_respawns.clear();
        nw.schedule_respawn_for_npc(Some(nurse_oid), nurse_bp, now_ms);
        let before_count = nw.npcs.values().filter(|n| n.template.self_id == 12003).count();
        let mut st = WorldState {
            sim: WorldSim::default(),
            sessions: HashMap::new(),
            char_to_conn: HashMap::new(),
            hot_world: hot,
            aoi_grid: grid,
            geodata: geodata::NativeGeodata::new(std::path::PathBuf::new()),
            npc_world: nw,
            ground_items: GroundItemWorld::new(),
            arena_duel: None,
            clock: MultiRateClock::new(now_ms),
            wall_clock: WallClock::new(),
            tick_count: 0,
            last_committed_pos: HashMap::new(),
            last_checkpoint_ms: now_ms,
            closing: false,
            scratch_combat_conns: Vec::new(),
            aoi_online_scratch: Vec::new(),
            aoi_scratch_ids: Vec::new(),
            aoi_desired_actors: HashSet::new(),
            aoi_desired_npcs: HashSet::new(),
            aoi_desired_ground_items: HashSet::new(),
            aoi_arrived_actors: Vec::new(),
            aoi_departed_actors: Vec::new(),
            aoi_arrived_npcs: Vec::new(),
            aoi_departed_npcs: Vec::new(),
            aoi_arrived_ground_items: Vec::new(),
            aoi_departed_ground_items: Vec::new(),
        };
        let mut out = Vec::new();
        tick_npc_lifecycle(&mut st, now_ms + 600_000, 3200.0, true, &mut out);
        let after_count = st.npc_world.npcs.values().filter(|n| n.template.self_id == 12003).count();
        assert_eq!(after_count, before_count, "dead minion must not respawn while leader is dead");

        // Positive control: dead minion DOES respawn when its leader is alive (respawn_sec > 0).
        let nurse_bp2 = Arc::clone(st.npc_world.npcs.get(&nurse_oid).unwrap().blueprint.as_ref().unwrap());
        st.npc_world.npcs.get_mut(&qa_oid).unwrap().dead = false;
        st.npc_world.schedule_respawn_for_npc(Some(nurse_oid), nurse_bp2, now_ms + 600_000);
        tick_npc_lifecycle(&mut st, now_ms + 1_200_000, 3200.0, true, &mut out);
        let after_alive_count = st.npc_world.npcs.values().filter(|n| n.template.self_id == 12003).count();
        assert_eq!(
            after_alive_count,
            before_count + 1,
            "dead minion must respawn while leader is alive"
        );

        // Day/night leader with a minion in combat must NOT be despawned on period flip.
        // Run this BEFORE any Day->Night flip so Day leaders are still present.
        let dn_leader = st
            .npc_world
            .npcs
            .iter()
            .find_map(|(&id, n)| {
                (!n.dead
                    && n.combat.is_none()
                    && n.blueprint
                        .as_ref()
                        .is_some_and(|bp| bp.period == SpawnPeriod::Day)
                    && st.npc_world.minions_by_leader.get(&id).is_some_and(|ms| !ms.is_empty()))
                .then_some(id)
            })
            .expect("day leader with minions must exist before Day->Night flip");
        let dn_mid = st.npc_world.minions_by_leader.get(&dn_leader).unwrap()[0];
        st.npc_world.npcs.get_mut(&dn_mid).unwrap().combat = Some(NpcCombatState {
            target_id: 1,
            combat_start_at_ms: 0,
            combat_active_at_ms: 0,
            swing_end_ms: 0,
            pending_hit: None,
            unreachable_since_ms: None,
        });
        st.npc_world.last_is_night = Some(false);
        sync_day_night_spawns(&wd, &mut st, true, 3200.0, true, &mut out);
        assert!(
            st.npc_world.npcs.contains_key(&dn_leader),
            "day leader must survive period flip while a linked minion is in combat"
        );
        assert!(
            st.npc_world.npcs.contains_key(&dn_mid),
            "linked minion in combat must survive period flip"
        );
        st.npc_world.npcs.get_mut(&dn_mid).unwrap().combat = None;
        st.npc_world.last_is_night = Some(false);
        sync_day_night_spawns(&wd, &mut st, true, 3200.0, true, &mut out);
        assert!(
            !st.npc_world.npcs.contains_key(&dn_leader),
            "day leader must despawn once minion leaves combat"
        );
        assert!(
            !st.npc_world.npcs.contains_key(&dn_mid),
            "linked minion must despawn with its day/night leader"
        );

        // Non-vacuous 8126 seal-managed exclusion check with paired Night positive control
        // in BOTH initial spawn and day/night sync.
        assert!(
            wd.npc_templates.contains_key(&8126),
            "template 8126 must exist for non-vacuous seal-managed exclusion test"
        );
        let control_night_id = 12003u32;
        assert!(
            !l2_world_data::spawn::is_seal_managed_spawn(control_night_id)
                && wd.npc_templates.contains_key(&control_night_id),
            "positive-control Night spawn template must exist and not be seal-managed"
        );
        wd.npc_spawns.push(crate::data_loader::NpcSpawnArea {
            self_id: "synthetic_8126_test".to_string(),
            bounds: Vec::new(),
            spawns: vec![
                crate::data_loader::NpcSpawnDef {
                    self_id: 8126,
                    name: "Blacksmith of Mammon".to_string(),
                    coords: vec![NpcSpawnCoord { loc_x: 0, loc_y: 0, loc_z: 0, head: 0 }],
                    total: 1,
                    respawn_sec: 60,
                    bias_sec: 0,
                    period: SpawnPeriod::Night,
                },
                crate::data_loader::NpcSpawnDef {
                    self_id: control_night_id,
                    name: "NightControlNurse".to_string(),
                    coords: vec![NpcSpawnCoord { loc_x: 50000, loc_y: 50000, loc_z: -3000, head: 0 }],
                    total: 1,
                    respawn_sec: 60,
                    bias_sec: 0,
                    period: SpawnPeriod::Night,
                },
            ],
        });
        let mut nw2 = NpcWorld::new(7);
        let mut hot2 = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut grid2 = SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        spawn_initial_npcs_for_period(&wd, &mut nw2, &mut hot2, &mut grid2, true);
        assert!(
            !nw2.npcs.values().any(|n| n.template.self_id == 8126),
            "synthetic 8126 must not spawn unconditionally at boot"
        );
        assert!(
            nw2.npcs.values().any(|n| n.template.self_id == control_night_id
                && n.blueprint.as_ref().is_some_and(|bp| bp.period == SpawnPeriod::Night)),
            "positive control: non-seal Night spawn must instantiate at boot"
        );
        let control_before_sync = st
            .npc_world
            .npcs
            .values()
            .filter(|n| n.template.self_id == control_night_id
                && n.blueprint.as_ref().is_some_and(|bp| bp.period == SpawnPeriod::Night))
            .count();
        st.npc_world.last_is_night = Some(false);
        let before_ids: HashSet<u32> = st.npc_world.npcs.keys().copied().collect();
        sync_day_night_spawns(&wd, &mut st, true, 3200.0, true, &mut out);
        assert!(
            !st.npc_world.npcs.values().any(|n| n.template.self_id == 8126),
            "synthetic 8126 must not spawn via sync_day_night_spawns"
        );
        // Every NPC newly spawned during a day/night transition must record social_assist_spawn_at_ms.
        let spawned_night_ids: Vec<u32> = st
            .npc_world
            .npcs
            .keys()
            .copied()
            .filter(|id| !before_ids.contains(id))
            .collect();
        assert!(!spawned_night_ids.is_empty(), "expected at least one night NPC spawned");
        for nid in spawned_night_ids {
            assert!(
                st.npc_world.social_assist_spawn_at_ms.contains_key(&nid),
                "day/night spawned npc {nid} missing from social_assist_spawn_at_ms"
            );
        }

        // Extra Seven Signs areas must skip seal-managed Mammon NPCs (8092, 8113, 8126)
        // while still spawning regular priests (positive control: 8692).
        let mut nw3 = NpcWorld::new(1);
        let mut hw3 = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut g3 = SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let extra_spawned = spawn_extra_npc_areas(&wd.seven_signs_npcs, &wd, &mut nw3, &mut hw3, &mut g3);
        assert!(extra_spawned > 0, "regular Seven Signs NPCs must spawn");
        assert!(
            wd.seven_signs_npcs.iter().any(|a| a.spawns.iter().any(|s| s.self_id == 8113)),
            "precondition: seven_signs_npcs must carry 8113 coordinates for dynamic spawning"
        );
        assert!(
            nw3.npcs.values().any(|n| n.template.self_id == 8131),
            "positive control: Festival Guide 8131 must spawn from seven_signs_npcs"
        );
        assert!(
            wd.seven_signs_npcs.iter().any(|a| a.spawns.iter().any(|s| s.self_id == 8093))
                && wd.seven_signs_npcs.iter().any(|a| a.spawns.iter().any(|s| s.self_id == 8094)),
            "precondition: seven_signs_npcs must carry 8093/8094 coordinates for dynamic Gnosis spawning"
        );
        let leaked: Vec<u32> = nw3.npcs.values().map(|n| n.template.self_id).filter(|id| matches!(id, 8092 | 8093 | 8094 | 8113 | 8126)).collect();
        assert!(
            leaked.is_empty(),
            "seal-managed Seven Signs NPCs (8092, 8093, 8094, 8113, 8126) must not spawn unconditionally at boot: leaked={leaked:?}"
        );
        let control_after_sync = st
            .npc_world
            .npcs
            .values()
            .filter(|n| n.template.self_id == control_night_id
                && n.blueprint.as_ref().is_some_and(|bp| bp.period == SpawnPeriod::Night))
            .count();
        assert_eq!(
            control_after_sync,
            control_before_sync + 1,
            "positive control: non-seal Night spawn must instantiate during Day->Night sync"
        );
        wd.npc_spawns.pop();

        // Leader corpse decay cleans up surviving linked minions while unrelated NPCs survive.
        let survivor_oid = st
            .npc_world
            .minions_by_leader
            .get(&qa_oid)
            .and_then(|ms| ms.first().copied())
            .expect("Queen Ant minion must exist as survival positive control");
        let leader_oid = st
            .npc_world
            .minions_by_leader
            .iter()
            .find_map(|(&lid, ms)| (!ms.is_empty() && lid != qa_oid).then_some(lid))
            .expect("living leader with minions");
        let linked_mids = st.npc_world.minions_by_leader.get(&leader_oid).cloned().unwrap();
        let first_mid = linked_mids[0];
        let mut viewer = ConnSession::new([0u8; 8]);
        viewer.known_npcs.insert(first_mid);
        viewer.target_id = Some(first_mid as i32);
        viewer.player_approach = Some(super::combat::PlayerApproachState {
            target_id: first_mid,
            attack_range: 40.0,
            talk: false,
            next_repath_ms: 0,
        });
        viewer.combat.auto_target_id = Some(first_mid);
        viewer.combat.repeat_target_id = Some(first_mid);
        viewer.combat.pending_hit = Some(super::combat::PlayerPendingHit {
            target_id: first_mid,
            hit_at_ms: 0,
            damage: 10,
            landed: true,
            critical: false,
            critical_anger_hp_cost: 0.0,
            reflected: 0,
            weapon_self_id: 0,
        });
        st.sessions.insert(999, viewer);
        st.npc_world.npcs.get_mut(&leader_oid).unwrap().dead = true;
        st.npc_world.schedule_decay(leader_oid, now_ms + 1_200_000);
        out.clear();
        tick_npc_lifecycle(&mut st, now_ms + 1_200_001, 3200.0, true, &mut out);
        assert!(!st.npc_world.npcs.contains_key(&leader_oid));
        assert!(!st.npc_world.minions_by_leader.contains_key(&leader_oid));
        for mid in &linked_mids {
            assert!(
                !st.npc_world.npcs.contains_key(mid),
                "surviving minion {mid} must despawn when leader {leader_oid} decays"
            );
        }
        assert!(
            st.npc_world.npcs.contains_key(&survivor_oid),
            "positive control: another leader's minion must survive decay"
        );
        let viewer_after = st.sessions.get(&999).unwrap();
        assert_eq!(viewer_after.target_id, None);
        assert!(viewer_after.player_approach.is_none());
        assert_eq!(viewer_after.combat.auto_target_id, None);
        assert_eq!(viewer_after.combat.repeat_target_id, None);
        assert!(viewer_after.combat.pending_hit.is_none());
        assert!(!viewer_after.known_npcs.contains(&first_mid));
        let expected_del = encode_delete_ob(first_mid as i32);
        let saw_del = out.iter().any(|cmd| match cmd {
            OutboundCmd::Send(999, framed) => framed.len() >= 2 && framed[2..].starts_with(&expected_del),
            _ => false,
        });
        assert!(saw_del, "DeleteObject for despawned minion must be sent to viewer");

        // Direct helper check (used by spoil_sweep::remove_swept_corpse): despawns linked
        // minions and clears pending/target state while unrelated NPCs survive.
        let leader2 = st
            .npc_world
            .minions_by_leader
            .iter()
            .find_map(|(&lid, ms)| (!ms.is_empty() && lid != qa_oid).then_some(lid))
            .expect("second leader with minions");
        let mids2 = st.npc_world.minions_by_leader.get(&leader2).cloned().unwrap();
        despawn_linked_minions_of_leader(&mut st, leader2, &mut out);
        for mid in mids2 {
            assert!(!st.npc_world.npcs.contains_key(&mid));
        }
        assert!(st.npc_world.npcs.contains_key(&survivor_oid));
    }

    #[test]
    fn start_npc_walk_blocks_virtual_obstacle_and_geodata_wall() {
        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let mut st = WorldState {
            sim: WorldSim::default(),
            sessions: HashMap::new(),
            char_to_conn: HashMap::new(),
            hot_world: HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            geodata: geodata::NativeGeodata::new(std::path::PathBuf::new()),
            npc_world: NpcWorld::new(7),
            ground_items: GroundItemWorld::new(),
            arena_duel: None,
            clock: MultiRateClock::new(start_ms),
            wall_clock,
            tick_count: 0,
            last_committed_pos: HashMap::new(),
            last_checkpoint_ms: start_ms,
            closing: false,
            scratch_combat_conns: Vec::new(),
            aoi_online_scratch: Vec::new(),
            aoi_scratch_ids: Vec::new(),
            aoi_desired_actors: HashSet::new(),
            aoi_desired_npcs: HashSet::new(),
            aoi_desired_ground_items: HashSet::new(),
            aoi_arrived_actors: Vec::new(),
            aoi_departed_actors: Vec::new(),
            aoi_arrived_npcs: Vec::new(),
            aoi_departed_npcs: Vec::new(),
            aoi_arrived_ground_items: Vec::new(),
            aoi_departed_ground_items: Vec::new(),
        };
        let (idx, bytes) =
            super::super::geodata::NativeGeodata::test_region_with_wall_block(-200, 200, 900, 900);
        st.geodata.register_test_region(20, 18, idx, bytes).unwrap();
        let npc_id = 300_001u32;
        let _ = st.hot_world.upsert_entity(EntitySpec {
            entity_id: npc_id,
            flags: FLAG_ALIVE,
            hp: 100.0,
            max_hp: 100.0,
            mp: 100.0,
            max_mp: 100.0,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: 1.0,
            mp_regen: 1.0,
            cp_regen: 0.0,
            x: 800.0,
            y: 900.0,
            z: -200.0,
            move_speed: 80.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        let mut viewer = ConnSession::new([0u8; 8]);
        viewer.phase = ConnPhase::InWorld;
        viewer.known_npcs.insert(npc_id);
        st.sessions.insert(1, viewer);
        let mut out = Vec::new();
        assert!(
            !start_npc_walk(&mut st, npc_id, 800.0, 900.0, -200.0, -84_260.0, 242_980.0, -3_730.0, 80, &mut out),
            "NPC walk into Talking Island obelisk must be rejected"
        );
        assert!(out.is_empty(), "rejected obelisk walk must emit no packets");
        assert!(
            !start_npc_walk(&mut st, npc_id, 800.0, 900.0, -200.0, 1_100.0, 900.0, -200.0, 80, &mut out),
            "NPC walk across closed geodata wall block must be rejected"
        );
        assert!(out.is_empty(), "rejected wall walk must emit no packets");
        assert!(
            start_npc_walk(&mut st, npc_id, 800.0, 900.0, -200.0, 800.0, 700.0, -200.0, 80, &mut out),
            "positive control: unobstructed NPC walk on loaded region must succeed"
        );
        assert!(
            out.iter().any(|cmd| matches!(
                cmd,
                OutboundCmd::Send(1, pkt) if pkt.len() >= 3 && pkt[2] == 0x01
            )),
            "positive control: accepted NPC walk must emit MoveToLocation (0x01)"
        );
    }

    #[test]
    fn target_in_npc_spawn_territory_gates_polygon_and_z() {
        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = LoadedWorldData::load_from_dir(&data_dir).expect("load real data");
        let base = world_data
            .npc_templates
            .values()
            .next()
            .expect("at least one real NPC template");
        let tmpl = Arc::new(NpcTemplate {
            self_id: 466,
            kind: "Monster".to_string(),
            name: "Test Spider".to_string(),
            title: String::new(),
            level: 17,
            hostile: true,
            ..(**base).clone()
        });
        let poly = Arc::from([
            NpcTerritoryBound { loc_x: 0, loc_y: 0, min_z: -500, max_z: -100 },
            NpcTerritoryBound { loc_x: 1000, loc_y: 0, min_z: -500, max_z: -100 },
            NpcTerritoryBound { loc_x: 1000, loc_y: 1000, min_z: -500, max_z: -100 },
            NpcTerritoryBound { loc_x: 0, loc_y: 1000, min_z: -500, max_z: -100 },
        ]);
        let bp_poly = Arc::new(SpawnBlueprint {
            template: Arc::clone(&tmpl),
            fixed_coord: None,
            bounds: poly,
            respawn_sec: 15,
            bias_sec: 0,
            period: SpawnPeriod::Always,
            aggro_radius: 500.0,
            clan_name: Arc::from(""),
            help_radius: 0.0,
            has_spoils: false,
        });
        let mut npc = NpcInstance {
            id: 1_000_001,
            template: Arc::clone(&tmpl),
            blueprint: Some(bp_poly),
            head: 0,
            dead: false,
            state_run: false,
            state_attack: false,
            show_summon_animation: false,
            combat: None,
            spoil: None,
            sown: None,
            home_x: 500,
            home_y: 500,
            home_z: -300,
        };
        assert!(target_in_npc_spawn_territory(&npc, 500.0, 500.0, -300.0));
        assert!(target_in_npc_spawn_territory(&npc, 100.0, 900.0, -500.0));
        assert!(target_in_npc_spawn_territory(&npc, 900.0, 100.0, -100.0));
        assert!(!target_in_npc_spawn_territory(&npc, -10.0, 500.0, -300.0));
        assert!(!target_in_npc_spawn_territory(&npc, 500.0, 1010.0, -300.0));
        assert!(!target_in_npc_spawn_territory(&npc, 500.0, 500.0, -501.0));
        assert!(!target_in_npc_spawn_territory(&npc, 500.0, 500.0, -99.0));
        assert!(!target_in_npc_spawn_territory(&npc, f64::NAN, 500.0, -300.0));
        // Home outside bounds -> ungated (preserves fixed-coord spawns outside polygons).
        npc.home_x = -200;
        assert!(target_in_npc_spawn_territory(&npc, -10.0, 500.0, -300.0));
        // No blueprint -> ungated.
        npc.blueprint = None;
        assert!(target_in_npc_spawn_territory(&npc, -500.0, -500.0, -900.0));
    }

    #[test]
    fn reduce_npc_hate_subtracts_prunes_zero_and_retargets() {
        let mut world = NpcWorld::new(1);
        assert_eq!(world.record_npc_hate(1_000_001, 10, 200.0), Some(10));
        assert_eq!(world.record_npc_hate(1_000_001, 20, 80.0), Some(10));
        assert_eq!(world.get_npc_hate(1_000_001, 10), 200.0);
        // Partial reduce keeps 10 on top (150 > 80).
        assert_eq!(world.reduce_npc_hate(1_000_001, 10, 50.0), Some(10));
        assert_eq!(world.get_npc_hate(1_000_001, 10), 150.0);
        // Over-reduce prunes 10 and switches to 20.
        assert_eq!(world.reduce_npc_hate(1_000_001, 10, 200.0), Some(20));
        assert_eq!(world.get_npc_hate(1_000_001, 10), 0.0);
        // Final reduce clears table completely.
        assert_eq!(world.reduce_npc_hate(1_000_001, 20, 80.0), None);
        assert!(!world.npc_hate.contains_key(&1_000_001));
    }

    #[test]
    fn spawn_quest_npc_scales_regen_by_one_third() {
        let (npc_hp, npc_mp, quest_hp, quest_mp) = probe_npc_and_quest_regen(9.0, 3.0).unwrap();
        assert!((npc_hp - 3.0).abs() < 1e-6, "regular NPC hp_regen={npc_hp}");
        assert!((npc_mp - 1.0).abs() < 1e-6, "regular NPC mp_regen={npc_mp}");
        assert!(
            (quest_hp - 3.0).abs() < 1e-6,
            "quest NPC hp_regen={quest_hp} must divide rev_hp by 3.0"
        );
        assert!(
            (quest_mp - 1.0).abs() < 1e-6,
            "quest NPC mp_regen={quest_mp} must divide rev_mp by 3.0"
        );
        assert!(quest_hp < 9.0 && quest_mp < 3.0);
    }
}

/// Spawns one regular NPC and one quest NPC into an isolated `WorldState` and
/// returns `(npc_hp_regen, npc_mp_regen, quest_hp_regen, quest_mp_regen)` from
/// `HotWorldEngine` (used by C4 conformance for `regen.posture_residence`).
pub fn probe_npc_and_quest_regen(rev_hp: f64, rev_mp: f64) -> Result<(f32, f32, f32, f32), String> {
    let mut world_data = LoadedWorldData::minimal_builtin();
    let tmpl = NpcTemplate {
        self_id: 999_001,
        display_id: None,
        kind: "Monster".to_string(),
        name: "Regen Probe".to_string(),
        title: String::new(),
        level: 10,
        hostile: false,
        raid_boss: false,
        base_str: 40,
        base_dex: 30,
        base_con: 43,
        base_int: 21,
        base_wit: 20,
        base_men: 25,
        p_atk: 10.0,
        p_atk_rnd: 1.0,
        p_def: 50.0,
        m_atk: 10.0,
        m_def: 50.0,
        accur: 1.0,
        evasion: 1.0,
        crit: 40.0,
        atk_spd: 253,
        cast_spd: 333,
        atk_radius: 40,
        walk_spd: 50,
        run_spd: 120,
        max_hp: 100.0,
        max_mp: 100.0,
        rev_hp,
        rev_mp,
        corpse_time_ms: 7000,
        radius: 10.0,
        size: 20.0,
        weapon: 0,
        shield: 0,
        armor: 0,
        reuse_time: 0,
        exp: 10.0,
        sp: 1,
        strong_type_max_hp_mul: 1.0,
        strong_type_skill_ids: Vec::new(),
        race: String::new(),
        undead: false,
        passive_damage_modifiers: Default::default(),
    };
    world_data.add_test_npc(
        tmpl.clone(),
        crate::data_loader::NpcSpawnArea {
            self_id: "probe_regen".to_string(),
            bounds: Vec::new(),
            spawns: Vec::new(),
        },
    );
    let bp = Arc::new(SpawnBlueprint {
        template: Arc::new(tmpl),
        fixed_coord: Some(NpcSpawnCoord {
            loc_x: 0,
            loc_y: 0,
            loc_z: 0,
            head: 0,
        }),
        bounds: Arc::from([]),
        respawn_sec: 10,
        bias_sec: 0,
        period: SpawnPeriod::Always,
        aggro_radius: 0.0,
        clan_name: Arc::from(""),
        help_radius: 0.0,
        has_spoils: false,
    });
    let hot_world =
        HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).map_err(|e| format!("hot_world: {e:?}"))?;
    let aoi_grid =
        SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).map_err(|e| format!("aoi_grid: {e:?}"))?;
    let wall_clock = WallClock::new();
    let start_ms = wall_clock.now_ms();
    let mut state = WorldState {
        sim: WorldSim::default(),
        sessions: HashMap::new(),
        char_to_conn: HashMap::new(),
        hot_world,
        aoi_grid,
        npc_world: NpcWorld::new(1),
        ground_items: GroundItemWorld::new(),
        geodata: super::geodata::NativeGeodata::new(std::path::PathBuf::new()),
        arena_duel: None,
        clock: MultiRateClock::new(start_ms),
        wall_clock,
        tick_count: 0,
        last_committed_pos: HashMap::new(),
        last_checkpoint_ms: start_ms,
        closing: false,
        scratch_combat_conns: Vec::new(),
        aoi_online_scratch: Vec::new(),
        aoi_scratch_ids: Vec::new(),
        aoi_desired_actors: HashSet::new(),
        aoi_desired_npcs: HashSet::new(),
        aoi_desired_ground_items: HashSet::new(),
        aoi_arrived_actors: Vec::new(),
        aoi_departed_actors: Vec::new(),
        aoi_arrived_npcs: Vec::new(),
        aoi_departed_npcs: Vec::new(),
        aoi_arrived_ground_items: Vec::new(),
        aoi_departed_ground_items: Vec::new(),
    };
    let (npc_id, _, _, _) = spawn_instance_from_blueprint(
        &mut state.npc_world,
        &mut state.hot_world,
        &mut state.aoi_grid,
        &bp,
    )
    .ok_or_else(|| "spawn_instance_from_blueprint failed".to_string())?;
    let (npc_hp_regen, npc_mp_regen, _) = state
        .hot_world
        .get_regen(npc_id)
        .ok_or_else(|| "regular npc regen missing".to_string())?;
    let mut outbound = Vec::new();
    let quest_id = spawn_quest_npc(
        &world_data,
        &mut state,
        1,
        1,
        999_001,
        10,
        10,
        0,
        0,
        &mut outbound,
    )
    .ok_or_else(|| "spawn_quest_npc failed".to_string())?;
    let (quest_hp_regen, quest_mp_regen, _) = state
        .hot_world
        .get_regen(quest_id)
        .ok_or_else(|| "quest npc regen missing".to_string())?;
    Ok((npc_hp_regen, npc_mp_regen, quest_hp_regen, quest_mp_regen))
}
