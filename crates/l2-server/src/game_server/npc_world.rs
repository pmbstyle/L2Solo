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
/// Exclusive upper bound for dynamically allocated NPC/summon/pet object IDs
/// (kept disjoint from player IDs starting at `2_000_000`).
pub(super) const MAX_NPC_OBJECT_ID_EXCLUSIVE: u32 = 2_000_000;
/// Fallback C4 aggro range for NPCs missing from `aggro-ranges.json`
/// (`NpcAggroRange.DEFAULT_RANGE`).
pub(super) const DEFAULT_HOSTILE_AGGRO_RANGE: f32 = 500.0;
/// C4 spawn aggro grace: a newly spawned attackable samples a discrete
/// `3..=7 s` delay before auto-aggroing (`(roll % 5 + 3) * 1000` ms).
pub(super) use l2_hot_world_core::aggro_rules::{
    sample_spawn_aggro_delay_ms, SPAWN_AGGRO_DELAY_BUCKETS,
};
pub(super) use l2_hot_world_core::npc_ai::NPC_COMBAT_START_DELAY_MS;

// Legacy direct-kill fixtures exercise despawn and session cleanup only.
// The server must resolve boss deaths exclusively through live combat.
#[cfg(test)]
pub(super) const OPEN_WORLD_GRAND_BOSS_IDS: [u32; 3] = [
    l2_world_data::spawn::QUEEN_ANT_SELF_ID,
    l2_world_data::spawn::CORE_SELF_ID,
    l2_world_data::spawn::ORFEN_SELF_ID,
];

/// Canonical C4 key-gated Grand Boss template IDs (`Baium 12372`, `Zaken 12374`,
/// `Antharas 12211`, `Valakas 12899`).
#[cfg(test)]
pub(super) const KEY_GATED_GRAND_BOSS_IDS: [u32; 4] = [
    l2_world_data::spawn::BAIUM_SELF_ID,
    l2_world_data::spawn::ZAKEN_SELF_ID,
    l2_world_data::spawn::ANTHARAS_SELF_ID,
    l2_world_data::spawn::VALAKAS_SELF_ID,
];

/// Key-gated Grand Bosses eligible for autonomous single-party/raid-group cold
/// raids once their C4 entry gate passes (`Blooded Fabric 4295` for Baium;
/// `Devil_006 21240006` midnight door + daytime `1x` regen window for Zaken).
/// `Antharas (12211, 13.09M HP)` and `Valakas (12899, 16.66M HP)` are strictly
/// excluded here and routed through the multi-party alliance kill bridge.
#[cfg(test)]
pub(super) const RAIDABLE_KEY_GATED_GRAND_BOSS_IDS: [u32; 2] = [
    l2_world_data::spawn::BAIUM_SELF_ID,
    l2_world_data::spawn::ZAKEN_SELF_ID,
];

/// Alliance-scale Grand Bosses eligible strictly for multi-party cold alliance
/// raids (`Antharas 12211` with Portal Stone `3865`; `Valakas 12899` with
/// Floating Stone `7267`).
#[cfg(test)]
pub(super) const ALLIANCE_GRAND_BOSS_IDS: [u32; 2] = [
    l2_world_data::spawn::ANTHARAS_SELF_ID,
    l2_world_data::spawn::VALAKAS_SELF_ID,
];

/// Returns `true` strictly for open-world Grand Bosses (`12001`, `12052`, `12169`).
#[cfg(test)]
#[inline]
pub(super) fn is_open_world_grand_boss(self_id: u32) -> bool {
    OPEN_WORLD_GRAND_BOSS_IDS.contains(&self_id)
}

/// Returns `true` for all four key-gated Grand Bosses (`12372`, `12374`, `12211`, `12899`).
#[cfg(test)]
#[inline]
pub(super) fn is_key_gated_grand_boss(self_id: u32) -> bool {
    KEY_GATED_GRAND_BOSS_IDS.contains(&self_id)
}

/// Returns `true` strictly for key-gated Grand Bosses enabled for autonomous
/// single-party/raid-group cold raids (`Baium 12372`, `Zaken 12374`).
#[cfg(test)]
#[inline]
pub(super) fn is_raidable_key_gated_grand_boss(self_id: u32) -> bool {
    RAIDABLE_KEY_GATED_GRAND_BOSS_IDS.contains(&self_id)
}

/// Returns `true` strictly for alliance-scale Grand Bosses (`Antharas 12211`,
/// `Valakas 12899`).
#[cfg(test)]
#[inline]
pub(super) fn is_alliance_grand_boss(self_id: u32) -> bool {
    ALLIANCE_GRAND_BOSS_IDS.contains(&self_id)
}

/// Read-only snapshot of an open-world Grand Boss instance present in `NpcWorld`.
#[cfg(test)]
#[derive(Clone, Debug, PartialEq)]
pub(super) struct OpenWorldGrandBossSnapshot {
    pub npc_id: u32,
    pub self_id: u32,
    pub name: String,
    pub level: i32,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub alive: bool,
    pub hp: f64,
    pub max_hp: f64,
    pub engaged: bool,
}

/// Read-only snapshot of a key-gated Grand Boss instance (`12372`, `12374`,
/// `12211`, `12899`) present in `NpcWorld`, including real C4 HP regen, Zaken
/// night/door state, Archangel/minion count, suppression, and pending respawn.
#[cfg(test)]
#[derive(Clone, Debug, PartialEq)]
pub(super) struct KeyGatedGrandBossSnapshot {
    pub npc_id: u32,
    pub self_id: u32,
    pub name: String,
    pub level: i32,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub alive: bool,
    pub suppressed: bool,
    pub hp: f64,
    pub max_hp: f64,
    pub hp_regen_per_sec: f64,
    pub is_night_buffed: bool,
    pub zaken_door_open: bool,
    pub live_minion_count: usize,
    pub engaged: bool,
    pub pending_respawn: bool,
}

/// Kill receipt returned by `NpcWorld::kill_open_world_grand_boss` when an
/// unengaged open-world Grand Boss is cleanly removed and scheduled to respawn.
#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct OpenWorldGrandBossKill {
    pub npc_id: u32,
    pub self_id: u32,
    pub level: i32,
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub respawn_at_ms: i64,
}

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

/// Conditional filter for `NpcWorld::remove_npc_hate_if` (`RemoveAllHateInfoIF`).
#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
pub(super) enum HateClearCondition {
    All,
    Invalid,
    Below(f64),
    BeyondDistSq {
        origin: (f64, f64, f64),
        max_dist_sq: f64,
    },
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

/// Per-NPC Soul Crystal (`Q350` / skill `2096`) priming state keyed by NPC object ID.
#[derive(Clone, Debug)]
pub(super) struct SoulCrystalPrimeEntry {
    pub npc_self_id: i32,
    pub primed_at_ms: u64,
    pub primers: HashSet<i64>,
}

/// Retry delay for failed corpse decay broadcasts (`spawn.corpse_decay`).
#[cfg(test)]
pub(super) const CORPSE_DECAY_RETRY_DELAY_MS: u64 =
    l2_world_data::spawn::DECAY_RETRY_DELAY_MS as u64;
/// Maximum consecutive corpse decay failures before discarding (`spawn.corpse_decay`).
#[cfg(test)]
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

/// Baium's five canonical C4 Archangel (`12373`) spawn positions on Tower of Insolence 14F.
/// Reference: https://l2hub.info/c4/npcs/12372
pub(super) const ARCHANGEL_SELF_ID: u32 = 12_373;
pub(super) const BAIUM_ARCHANGEL_COORDS: [NpcSpawnCoord; 5] = [
    NpcSpawnCoord { loc_x: 115_792, loc_y: 16_608, loc_z: 10_136, head: 0 },
    NpcSpawnCoord { loc_x: 115_168, loc_y: 17_200, loc_z: 10_136, head: 0 },
    NpcSpawnCoord { loc_x: 115_780, loc_y: 15_564, loc_z: 10_136, head: 13_620 },
    NpcSpawnCoord { loc_x: 114_880, loc_y: 16_236, loc_z: 10_136, head: 5_400 },
    NpcSpawnCoord { loc_x: 114_239, loc_y: 17_168, loc_z: 10_136, head: -1_992 },
];

/// Zaken (`12374`) canonical C4 day/night multipliers, safe ship lair bounds,
/// and 15 daytime self-teleport room positions across the three ship decks.
/// Reference: https://l2hub.info/c4/npcs/12374
pub(super) const ZAKEN_NIGHT_HP_REGEN_MUL: f64 = 20.0;
pub(super) const ZAKEN_DAY_HP_REGEN_MUL: f64 = 1.0;
pub(super) const ZAKEN_NIGHT_END_HOUR: i64 = 5;
pub(super) const ZAKEN_DEFAULT_SPAWN: (i32, i32, i32) = (55_275, 218_880, -3_217);
pub(super) const ZAKEN_LAIR_MIN_X: i32 = 50_773;
pub(super) const ZAKEN_LAIR_MAX_X: i32 = 57_669;
pub(super) const ZAKEN_LAIR_MIN_Y: i32 = 213_510;
pub(super) const ZAKEN_LAIR_MAX_Y: i32 = 221_683;
pub(super) const ZAKEN_LAIR_MIN_Z: i32 = -4_815;
pub(super) const ZAKEN_LAIR_MAX_Z: i32 = -315;
// Reserved for L2 Zaken combat AI daytime room self-teleport (skill 4222).
#[allow(dead_code)]
pub(super) const ZAKEN_ROOM_COORDS: [(i32, i32, i32); 15] = [
    (53_950, 219_860, -3_488),
    (55_980, 219_820, -3_488),
    (54_950, 218_790, -3_488),
    (55_970, 217_770, -3_488),
    (53_930, 217_760, -3_488),
    (55_970, 217_770, -3_216),
    (55_980, 219_920, -3_216),
    (54_960, 218_790, -3_216),
    (53_950, 219_860, -3_216),
    (53_930, 217_760, -3_216),
    (55_970, 217_770, -2_944),
    (55_980, 219_920, -2_944),
    (54_960, 218_790, -2_944),
    (53_950, 219_860, -2_944),
    (53_930, 217_760, -2_944),
];

/// Active Zaken day/night regen and self-teleport state tracked per runtime NPC id.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ZakenDayNightState {
    pub is_night: bool,
    pub hp_regen_mul: f64,
    pub self_teleport_enabled: bool,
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

/// Pre-resolved candidate entry inside a mutually exclusive `random_spawn` maker group.
#[derive(Debug, Clone)]
pub(super) struct RandomSpawnCandidateState {
    pub total: u32,
    pub blueprint: Arc<SpawnBlueprint>,
}

/// Runtime state for a mutually exclusive `random_spawn` maker group (e.g. Box vs Mimic).
#[derive(Debug, Clone)]
pub(super) struct RandomSpawnGroupState {
    pub max_npc: u32,
    pub candidates: Vec<RandomSpawnCandidateState>,
    pub living_by_cand: Vec<u32>,
    pub living_plus_pending_total: u32,
}

/// Owns all spawned NPC instances, combat-active IDs, and decay/respawn min-heaps.
pub(super) struct NpcWorld {
    pub next_npc_id: u32,
    pub npcs: HashMap<u32, NpcInstance>,
    /// Excludes quest-owned personal spawns. Never scan the full NPC map on a raid review.
    pub raid_objects: HashSet<u32>,
    /// Public Q503 sources only. Ownership-specific encounters use
    /// quest_spawns. A respawn gets a different runtime object ID.
    #[cfg(feature = "bots")]
    pub clan_quest_sources: HashMap<u32, Vec<u32>>,
    pub npc_effects: HashMap<u32, Vec<super::effects::ActiveEffect>>,
    /// Per-NPC drop-context attacker levels recorded on damage hits.
    pub drop_attacker_levels: HashMap<u32, DropAttackerLevels>,
    #[cfg(feature = "bots")]
    pub(super) hunt_claims: super::bots::competition::Claims,
    /// Per-NPC damage contribution by attacker id: `npc_id -> (attacker_id -> (total_damage, level))`.
    /// Used for Grand Boss normal-drop Deep Blue context (main contributor + `<= npc_level + 8` filter).
    pub npc_damage_contrib: HashMap<u32, HashMap<u32, (f64, f64)>>,
    /// Saved caster origin positions set by `i_save_position` skills (`4108`, `4689`),
    /// keyed by affected target entity id so fear flee keeps using the cast origin.
    pub saved_positions: HashMap<u32, (f64, f64, f64)>,
    /// Per-NPC Soul Crystal (`Q350` / skill `2096`) priming entries, cleared on NPC removal/despawn.
    pub soul_crystal_primes: HashMap<u32, SoulCrystalPrimeEntry>,
    /// Owner entity id for each active `i_summon_npc` runtime NPC id (used for per-player cap).
    pub skill_summon_owner: HashMap<u32, u32>,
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
    pub grand: super::combat::grand::Runtime,
    pub rng: CombatRng,
    /// Wall-clock timestamp used to arm the discrete `3..=7 s` spawn aggro
    /// grace for initial spawns (0 at boot; respawns overwrite it with the
    /// respawn time).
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
    /// Consecutive pathfinding failures per engaged NPC (`>10` raid anti-glitch
    /// teleport when `<1000u`, `>16` normal target drop).
    pub npc_pathfind_fails: HashMap<u32, u32>,
    /// Next timestamp (ms) when a regular raid boss rolls `RandomizeAttackDesire` (60s).
    pub npc_next_randomize_hate_ms: HashMap<u32, u64>,
    /// Next timestamp (ms) when a regular raid minion runs its 2s follow/randomize timer.
    pub npc_next_minion_timer_ms: HashMap<u32, u64>,
    /// 10-slot circular history buffer of recent positions for `GetPassingPosOnSight`.
    pub npc_sight_history: HashMap<u32, l2_hot_world_core::npc_ai::SightPosRing>,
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
    /// Runtime state for mutually exclusive `random_spawn` maker groups.
    pub random_spawn_groups: Vec<RandomSpawnGroupState>,
    /// Live NPC runtime id -> `(group_idx, candidate_idx)` for `random_spawn` members.
    pub random_spawn_member_by_npc: HashMap<u32, (usize, usize)>,
    /// Scheduled respawn seq -> `(group_idx, old_candidate_idx)` for `random_spawn` re-rolls.
    pub random_spawn_respawn_by_seq: HashMap<u64, (usize, usize)>,
    /// Indexed dynamic siege/agit/event/SSQ extra spawn blueprints keyed by `spawnTrigger`.
    pub dynamic_extra_blueprints: HashMap<String, Vec<crate::data_loader::NpcSpawnArea>>,
    /// Active runtime NPC object IDs spawned from `dynamic_extra_blueprints` per trigger key.
    #[allow(dead_code)]
    pub active_dynamic_extra_npcs: HashMap<String, Vec<u32>>,
    /// Active runtime NPC object IDs keyed by `(trigger, area_self_id, spawn_index)` for
    /// exact area-spawn deduplication on empty-`coords` blueprints.
    #[allow(dead_code)]
    pub active_dynamic_extra_slots: HashMap<(String, String, usize), Vec<u32>>,
    /// Active day/night regen and self-teleport state for living Zaken (`12374`) instances.
    pub zaken_state: HashMap<u32, ZakenDayNightState>,
}

impl NpcWorld {
    pub(super) fn new(seed: u64) -> Self {
        Self {
            next_npc_id: INITIAL_NPC_OBJECT_ID,
            npcs: HashMap::new(),
            raid_objects: HashSet::new(),
            #[cfg(feature = "bots")]
            clan_quest_sources: HashMap::new(),
            npc_effects: HashMap::new(),
            drop_attacker_levels: HashMap::new(),
            #[cfg(feature = "bots")]
            hunt_claims: Default::default(),
            npc_damage_contrib: HashMap::new(),
            saved_positions: HashMap::new(),
            soul_crystal_primes: HashMap::new(),
            skill_summon_owner: HashMap::new(),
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
            grand: Default::default(),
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
            npc_pathfind_fails: HashMap::new(),
            npc_next_randomize_hate_ms: HashMap::new(),
            npc_next_minion_timer_ms: HashMap::new(),
            npc_sight_history: HashMap::new(),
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
            random_spawn_groups: Vec::new(),
            random_spawn_member_by_npc: HashMap::new(),
            random_spawn_respawn_by_seq: HashMap::new(),
            dynamic_extra_blueprints: HashMap::new(),
            active_dynamic_extra_npcs: HashMap::new(),
            active_dynamic_extra_slots: HashMap::new(),
            zaken_state: HashMap::new(),
        }
    }

    pub(super) fn clear(&mut self) {
        self.npcs.clear();
        self.raid_objects.clear();
        self.grand = Default::default();
        #[cfg(feature = "bots")]
        self.clan_quest_sources.clear();
        self.npc_effects.clear();
        self.drop_attacker_levels.clear();
        #[cfg(feature = "bots")]
        { self.hunt_claims = Default::default(); }
        self.npc_damage_contrib.clear();
        self.saved_positions.clear();
        self.soul_crystal_primes.clear();
        self.skill_summon_owner.clear();
        self.npc_pet_damage.clear();
        self.saved_cubics.clear();
        self.npc_hate.clear();
        self.npc_skill_cooldowns.clear();
        self.npc_last_debuff_at_ms.clear();
        self.social_assist_spawn_at_ms.clear();
        self.npc_pathfind_fails.clear();
        self.npc_next_randomize_hate_ms.clear();
        self.npc_next_minion_timer_ms.clear();
        self.npc_sight_history.clear();
        self.siege_runtime.clear();
        self.last_is_night = None;
        self.zaken_state.clear();
        self.suppressed_boss_spawns.clear();
        self.respawned_boss_ids.clear();
        self.quest_spawns.clear();
        self.pending_quest_despawns.clear();
        self.spoil_seen_by_player.clear();
        self.minion_leader_by_npc.clear();
        self.minions_by_leader.clear();
        self.minion_respawn_leader_by_seq.clear();
        self.leader_minion_defs.clear();
        self.random_spawn_groups.clear();
        self.random_spawn_member_by_npc.clear();
        self.random_spawn_respawn_by_seq.clear();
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

    #[cfg(feature = "bots")]
    pub(super) fn index_clan_quest_source(&mut self, template: u32, id: u32) {
        if super::bots::living_world::ambition::public_source(template)
            || super::bots::living_world::couriers::public_source(template)
        {
            self.clan_quest_sources.entry(template).or_default().push(id);
        }
    }

    /// Removes an NPC instance and all associated runtime maps (effects, hate,
    /// cooldowns, damage contributions, overhit, drop context) to prevent leaks.
    pub(super) fn remove_npc_runtime_state(&mut self, npc_id: u32) {
        if let Some(n) = self.npcs.remove(&npc_id) {
            if n.template.raid_boss {
                self.raid_objects.remove(&npc_id);
            }
            #[cfg(feature = "bots")]
            if let Some(ids) = self.clan_quest_sources.get_mut(&n.template.self_id)
                && let Some(i) = ids.iter().position(|&id| id == npc_id) {
                ids.swap_remove(i);
            }
        }
        self.active_decay_at.remove(&npc_id);
        self.npc_effects.remove(&npc_id);
        self.drop_attacker_levels.remove(&npc_id);
        self.overhit_context.remove(&npc_id);
        self.npc_pet_damage.remove(&npc_id);
        self.npc_hate.remove(&npc_id);
        #[cfg(feature = "bots")]
        self.hunt_claims.remove(npc_id);
        self.npc_damage_contrib.remove(&npc_id);
        self.saved_positions.remove(&npc_id);
        self.soul_crystal_primes.remove(&npc_id);
        self.skill_summon_owner.remove(&npc_id);
        self.npc_skill_cooldowns.remove(&npc_id);
        self.npc_last_debuff_at_ms.remove(&npc_id);
        self.social_assist_spawn_at_ms.remove(&npc_id);
        self.npc_pathfind_fails.remove(&npc_id);
        self.npc_next_randomize_hate_ms.remove(&npc_id);
        self.npc_next_minion_timer_ms.remove(&npc_id);
        self.npc_sight_history.remove(&npc_id);
        self.quest_spawns.remove(&npc_id);
        self.zaken_state.remove(&npc_id);
        if let Some(leader_id) = self.minion_leader_by_npc.remove(&npc_id) {
            if let Some(list) = self.minions_by_leader.get_mut(&leader_id) {
                list.retain(|&mid| mid != npc_id);
                if list.is_empty() {
                    self.minions_by_leader.remove(&leader_id);
                }
            }
        }
        if let Some((group_idx, cand_idx)) = self.random_spawn_member_by_npc.remove(&npc_id) {
            if let Some(group) = self.random_spawn_groups.get_mut(group_idx) {
                if let Some(cnt) = group.living_by_cand.get_mut(cand_idx) {
                    *cnt = cnt.saturating_sub(1);
                }
                group.living_plus_pending_total =
                    group.living_plus_pending_total.saturating_sub(1);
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
    /// Regular world NPCs and public temporary event spawns (`owner_char_id < 0`)
    /// are visible to everyone while unexpired; personal quest spawns are gated
    /// by `l2_quest_core::runtime_rules::evaluate_quest_spawn_ownership`.
    pub(super) fn is_quest_spawn_visible_to(
        &self,
        npc_id: u32,
        viewer_char_id: i64,
        now_ms: u64,
    ) -> bool {
        let Some(meta) = self.quest_spawns.get(&npc_id) else {
            return true;
        };
        if meta.owner_char_id < 0 {
            return meta.despawn_at_ms == u64::MAX || now_ms < meta.despawn_at_ms;
        }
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

    #[cfg(test)]
    fn is_single_npc_engaged(&self, npc_id: u32, npc: &NpcInstance, hot_world: &HotWorldEngine) -> bool {
        npc.combat.is_some()
            || self.active_combat_set.contains(&npc_id)
            || self
                .npc_hate
                .get(&npc_id)
                .is_some_and(|entries| !entries.is_empty())
            || self
                .npc_damage_contrib
                .get(&npc_id)
                .is_some_and(|contrib| !contrib.is_empty())
            || hot_world
                .get_entity(npc_id)
                .is_some_and(|snap| (snap.flags & l2_hot_world_core::FLAG_COMBAT) != 0)
    }

    #[cfg(test)]
    fn is_boss_or_minion_engaged(&self, npc_id: u32, hot_world: &HotWorldEngine) -> bool {
        if self
            .npcs
            .get(&npc_id)
            .is_some_and(|npc| self.is_single_npc_engaged(npc_id, npc, hot_world))
        {
            return true;
        }
        self.minions_by_leader.get(&npc_id).is_some_and(|mids| {
            mids.iter().any(|&mid| {
                self.npcs
                    .get(&mid)
                    .is_some_and(|m| !m.dead && self.is_single_npc_engaged(mid, m, hot_world))
            })
        })
    }

    #[cfg(test)]
    #[inline]
    fn is_boss_hp_damaged_or_invalid(hp: f64, max_hp: f64) -> bool {
        !hp.is_finite() || !max_hp.is_finite() || (max_hp > 0.0 && hp + 1.0 < max_hp)
    }

    #[cfg(test)]
    fn has_pending_boss_respawn(&self, self_id: u32) -> bool {
        self.pending_respawns.iter().any(|Reverse(ev)| {
            ev.blueprint.template.self_id == self_id
                && !self.minion_respawn_leader_by_seq.contains_key(&ev.seq)
        })
    }

    /// Returns read-only snapshots for all present instances matching
    /// `OPEN_WORLD_GRAND_BOSS_IDS` (`12001`, `12052`, `12169`). Key-gated Grand
    /// Bosses (`12372`, `12374`, `12211`, `12899`) and minions (e.g. `12002`)
    /// are strictly excluded.
    #[cfg(test)]
    pub(super) fn open_world_grand_boss_snapshots(
        &self,
        hot_world: &HotWorldEngine,
    ) -> Vec<OpenWorldGrandBossSnapshot> {
        let mut out = Vec::new();
        for (&npc_id, npc) in &self.npcs {
            let self_id = npc.template.self_id;
            if !is_open_world_grand_boss(self_id) {
                continue;
            }
            let snap = hot_world.get_entity(npc_id);
            let (x, y, z, alive, hp, max_hp) = match snap {
                Some(s) => {
                    let is_alive = !npc.dead && (s.flags & FLAG_ALIVE) != 0 && s.hp > 0.0;
                    let max_hp = if s.max_hp.is_finite() {
                        f64::from(s.max_hp.max(0.0))
                    } else {
                        f64::from(s.max_hp)
                    };
                    (
                        s.x.round() as i32,
                        s.y.round() as i32,
                        s.z.round() as i32,
                        is_alive,
                        if is_alive { f64::from(s.hp.max(0.0)) } else { 0.0 },
                        max_hp,
                    )
                }
                None => (
                    npc.home_x,
                    npc.home_y,
                    npc.home_z,
                    false,
                    0.0,
                    npc.template.effective_max_hp(),
                ),
            };
            let engaged = alive
                && (Self::is_boss_hp_damaged_or_invalid(hp, max_hp)
                    || self.is_boss_or_minion_engaged(npc_id, hot_world));
            out.push(OpenWorldGrandBossSnapshot {
                npc_id,
                self_id,
                name: npc.template.name.clone(),
                level: npc.template.level,
                x,
                y,
                z,
                alive,
                hp,
                max_hp,
                engaged,
            });
        }
        out.sort_unstable_by_key(|s| (s.self_id, s.npc_id));
        out
    }

    #[cfg(test)]
    fn validate_open_world_grand_boss_kill(
        &self,
        hot_world: &HotWorldEngine,
        npc_id: u32,
    ) -> Option<(u32, i32, String, i32, i32, i32, Arc<SpawnBlueprint>)> {
        let npc = self.npcs.get(&npc_id)?;
        let self_id = npc.template.self_id;
        if !is_open_world_grand_boss(self_id) || npc.dead {
            return None;
        }
        let snap = hot_world.get_entity(npc_id)?;
        if (snap.flags & FLAG_ALIVE) == 0 || snap.hp <= 0.0 {
            return None;
        }
        if Self::is_boss_hp_damaged_or_invalid(f64::from(snap.hp), f64::from(snap.max_hp)) {
            return None;
        }
        if self.is_boss_or_minion_engaged(npc_id, hot_world) {
            return None;
        }
        if self.has_pending_boss_respawn(self_id) {
            return None;
        }
        let blueprint = Arc::clone(npc.blueprint.as_ref()?);
        Some((
            self_id,
            npc.template.level,
            npc.template.name.clone(),
            snap.x.round() as i32,
            snap.y.round() as i32,
            snap.z.round() as i32,
            blueprint,
        ))
    }

    /// Single-owner kill/despawn/respawn transition for an unengaged open-world
    /// Grand Boss (`12001`, `12052`, `12169`).
    ///
    /// Rejects key-gated Grand Bosses, minions, dead/missing NPCs, engaged
    /// bosses (or bosses with engaged minions), blueprint-less spawns, and
    /// bosses that already have a pending leader respawn. `mono_now_ms` drives
    /// the in-memory `pending_respawns` heap while `epoch_now_ms` computes the
    /// persisted `respawn_at_ms` returned in [`OpenWorldGrandBossKill`].
    #[cfg(test)]
    pub(super) fn kill_open_world_grand_boss(
        &mut self,
        hot_world: &mut HotWorldEngine,
        aoi_grid: &mut SpatialGrid2D,
        npc_id: u32,
        mono_now_ms: u64,
        epoch_now_ms: i64,
    ) -> Option<OpenWorldGrandBossKill> {
        let validated = self.validate_open_world_grand_boss_kill(hot_world, npc_id)?;
        self.execute_grand_boss_kill(hot_world, aoi_grid, npc_id, validated, false, mono_now_ms, epoch_now_ms)
    }

    #[cfg(test)]
    fn execute_grand_boss_kill(
        &mut self,
        hot_world: &mut HotWorldEngine,
        aoi_grid: &mut SpatialGrid2D,
        npc_id: u32,
        validated: (u32, i32, String, i32, i32, i32, Arc<SpawnBlueprint>),
        suppress_spawn: bool,
        mono_now_ms: u64,
        epoch_now_ms: i64,
    ) -> Option<OpenWorldGrandBossKill> {
        let (self_id, level, name, x, y, z, blueprint) = validated;
        let delay_ms = l2_world_data::spawn::compute_grand_boss_respawn_delay_ms(
            self_id,
            self.rng.next_f64(),
        )?;

        if let Some(minion_ids) = self.minions_by_leader.remove(&npc_id) {
            for mid in minion_ids {
                self.remove_npc_runtime_state(mid);
                self.active_wander_npcs.remove(&mid);
                if self.active_combat_set.remove(&mid) {
                    self.active_combat_npcs.retain(|&id| id != mid);
                }
                hot_world.remove_entity(mid);
                aoi_grid.remove(mid);
            }
        }

        self.remove_npc_runtime_state(npc_id);
        self.active_wander_npcs.remove(&npc_id);
        if self.active_combat_set.remove(&npc_id) {
            self.active_combat_npcs.retain(|&id| id != npc_id);
        }
        hot_world.remove_entity(npc_id);
        aoi_grid.remove(npc_id);

        if suppress_spawn {
            self.suppressed_boss_spawns.insert(self_id);
        }
        self.schedule_respawn_at(blueprint, mono_now_ms.saturating_add(delay_ms));
        let respawn_at_ms = epoch_now_ms.saturating_add(delay_ms.min(i64::MAX as u64) as i64);
        Some(OpenWorldGrandBossKill {
            npc_id,
            self_id,
            level,
            name,
            x,
            y,
            z,
            respawn_at_ms,
        })
    }

    /// Returns `true` when Zaken's door (`Devil_006`, ID `21240006`) is inside
    /// the canonical C4 midnight window, at least one `Devil_006` door entry is
    /// hydrated in `clan_hall_doors`, AND every hydrated `Devil_006` entry is
    /// open (failing closed when missing/unhydrated or closed).
    #[cfg(test)]
    pub(super) fn is_zaken_door_open_live(&self, epoch_now_ms: i64) -> bool {
        if !super::world_time::is_zaken_door_open(epoch_now_ms) {
            return false;
        }
        let mut found = false;
        for door in self.clan_hall_doors.values() {
            if door.door_id == super::clan_hall::ZAKEN_DOOR_ID {
                found = true;
                if !door.open {
                    return false;
                }
            }
        }
        found
    }

    #[cfg(test)]
    fn live_minion_count(&self, leader_id: u32) -> usize {
        self.minions_by_leader.get(&leader_id).map_or(0, |mids| {
            mids.iter()
                .filter(|&&mid| self.npcs.get(&mid).is_some_and(|m| !m.dead))
                .count()
        })
    }

    /// Returns read-only snapshots for all present key-gated Grand Boss
    /// instances (`12372`, `12374`, `12211`, `12899`). Open-world bosses and
    /// minions (including Archangels `12373`) are excluded.
    #[cfg(test)]
    pub(super) fn key_gated_grand_boss_snapshots(
        &self,
        hot_world: &HotWorldEngine,
        epoch_now_ms: i64,
    ) -> Vec<KeyGatedGrandBossSnapshot> {
        let zaken_door_open = self.is_zaken_door_open_live(epoch_now_ms);
        let zaken_night_clock = is_zaken_night_at(epoch_now_ms);
        let mut out = Vec::new();
        for (&npc_id, npc) in &self.npcs {
            let self_id = npc.template.self_id;
            if !is_key_gated_grand_boss(self_id) {
                continue;
            }
            let suppressed = self.suppressed_boss_spawns.contains(&self_id);
            let snap = hot_world.get_entity(npc_id);
            let (x, y, z, alive, hp, max_hp) = match snap {
                Some(s) => {
                    let is_alive =
                        !suppressed && !npc.dead && (s.flags & FLAG_ALIVE) != 0 && s.hp > 0.0;
                    let max_hp = if s.max_hp.is_finite() {
                        f64::from(s.max_hp.max(0.0))
                    } else {
                        f64::from(s.max_hp)
                    };
                    (
                        s.x.round() as i32,
                        s.y.round() as i32,
                        s.z.round() as i32,
                        is_alive,
                        if is_alive {
                            f64::from(s.hp.max(0.0))
                        } else {
                            0.0
                        },
                        max_hp,
                    )
                }
                None => (
                    npc.home_x,
                    npc.home_y,
                    npc.home_z,
                    false,
                    0.0,
                    npc.template.effective_max_hp(),
                ),
            };
            let base_hp_regen = (npc.template.rev_hp / 3.0).max(0.0);
            let is_night_buffed = self_id == l2_world_data::spawn::ZAKEN_SELF_ID
                && (zaken_night_clock
                    || self
                        .zaken_state
                        .get(&npc_id)
                        .is_some_and(|zs| zs.is_night));
            let hp_regen_per_sec = if is_night_buffed {
                base_hp_regen * ZAKEN_NIGHT_HP_REGEN_MUL
            } else {
                base_hp_regen
            };
            let engaged = alive
                && (Self::is_boss_hp_damaged_or_invalid(hp, max_hp)
                    || self.is_boss_or_minion_engaged(npc_id, hot_world));
            out.push(KeyGatedGrandBossSnapshot {
                npc_id,
                self_id,
                name: npc.template.name.clone(),
                level: npc.template.level,
                x,
                y,
                z,
                alive,
                suppressed,
                hp,
                max_hp,
                hp_regen_per_sec,
                is_night_buffed,
                zaken_door_open: self_id == l2_world_data::spawn::ZAKEN_SELF_ID && zaken_door_open,
                live_minion_count: self.live_minion_count(npc_id),
                engaged,
                pending_respawn: self.has_pending_boss_respawn(self_id),
            });
        }
        out.sort_unstable_by_key(|s| (s.self_id, s.npc_id));
        out
    }

    #[cfg(test)]
    fn validate_grand_boss_kill_with_predicate(
        &self,
        hot_world: &HotWorldEngine,
        npc_id: u32,
        allow: fn(u32) -> bool,
    ) -> Option<(u32, i32, String, i32, i32, i32, Arc<SpawnBlueprint>)> {
        let npc = self.npcs.get(&npc_id)?;
        let self_id = npc.template.self_id;
        if !allow(self_id)
            || npc.dead
            || self.suppressed_boss_spawns.contains(&self_id)
        {
            return None;
        }
        let snap = hot_world.get_entity(npc_id)?;
        if (snap.flags & FLAG_ALIVE) == 0 || snap.hp <= 0.0 {
            return None;
        }
        if Self::is_boss_hp_damaged_or_invalid(f64::from(snap.hp), f64::from(snap.max_hp)) {
            return None;
        }
        if self.is_boss_or_minion_engaged(npc_id, hot_world) {
            return None;
        }
        if self.has_pending_boss_respawn(self_id) {
            return None;
        }
        let blueprint = Arc::clone(npc.blueprint.as_ref()?);
        Some((
            self_id,
            npc.template.level,
            npc.template.name.clone(),
            snap.x.round() as i32,
            snap.y.round() as i32,
            snap.z.round() as i32,
            blueprint,
        ))
    }

    #[cfg(test)]
    fn validate_key_gated_grand_boss_kill(
        &self,
        hot_world: &HotWorldEngine,
        npc_id: u32,
    ) -> Option<(u32, i32, String, i32, i32, i32, Arc<SpawnBlueprint>)> {
        self.validate_grand_boss_kill_with_predicate(
            hot_world,
            npc_id,
            is_raidable_key_gated_grand_boss,
        )
    }

    /// Single-owner kill/despawn/respawn transition for an unengaged,
    /// non-suppressed raidable key-gated Grand Boss (`Baium 12372` or
    /// `Zaken 12374`). Strictly rejects `Antharas (12211)`, `Valakas (12899)`,
    /// open-world bosses, minions (including Archangels `12373`), suppressed or
    /// already-pending bosses, and engaged bosses. Inserts `self_id` into
    /// `suppressed_boss_spawns` so portal checks (`Angelic Vortex`) immediately
    /// reflect the slain state until the integer-hour respawn fires.
    #[cfg(test)]
    pub(super) fn kill_key_gated_grand_boss(
        &mut self,
        hot_world: &mut HotWorldEngine,
        aoi_grid: &mut SpatialGrid2D,
        npc_id: u32,
        mono_now_ms: u64,
        epoch_now_ms: i64,
    ) -> Option<OpenWorldGrandBossKill> {
        let validated = self.validate_key_gated_grand_boss_kill(hot_world, npc_id)?;
        self.execute_grand_boss_kill(hot_world, aoi_grid, npc_id, validated, true, mono_now_ms, epoch_now_ms)
    }

    /// Single-owner kill/despawn/respawn transition strictly for alliance-scale
    /// Grand Bosses (`Antharas 12211`, `Valakas 12899`). Rejects open-world
    /// bosses, Baium/Zaken, minions, suppressed/pending bosses, and engaged bosses.
    #[cfg(test)]
    pub(super) fn kill_alliance_grand_boss(
        &mut self,
        hot_world: &mut HotWorldEngine,
        aoi_grid: &mut SpatialGrid2D,
        npc_id: u32,
        mono_now_ms: u64,
        epoch_now_ms: i64,
    ) -> Option<OpenWorldGrandBossKill> {
        let validated = self.validate_grand_boss_kill_with_predicate(
            hot_world,
            npc_id,
            is_alliance_grand_boss,
        )?;
        self.execute_grand_boss_kill(hot_world, aoi_grid, npc_id, validated, true, mono_now_ms, epoch_now_ms)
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
        if self.next_npc_id < INITIAL_NPC_OBJECT_ID || self.next_npc_id >= MAX_NPC_OBJECT_ID_EXCLUSIVE {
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

    /// Enforces `MAX_NPC_HATE_ENTRIES` by evicting the lowest-hate entry when a
    /// new target would exceed capacity.
    fn enforce_hate_cap(entries: &mut Vec<(String, f64)>, incoming_key: &str) {
        if entries.iter().any(|(id, _)| id == incoming_key) {
            return;
        }
        while entries.len() >= l2_hot_world_core::npc_ai::MAX_NPC_HATE_ENTRIES {
            let Some((min_idx, _)) = entries
                .iter()
                .enumerate()
                .min_by(|a, b| a.1.1.total_cmp(&b.1.1))
            else {
                break;
            };
            entries.remove(min_idx);
        }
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
        Self::enforce_hate_cap(cur, &key);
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
        Self::enforce_hate_cap(cur, &key);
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

    /// Conditionally clears hate entries (`RemoveAllHateInfoIF`):
    /// `All`, `Invalid`, `Below(threshold)`, or `BeyondDistSq { origin, max_dist_sq }`.
    pub(super) fn remove_npc_hate_if<F>(
        &mut self,
        npc_id: u32,
        cond: HateClearCondition,
        mut resolve_pos: F,
    ) -> Option<u32>
    where
        F: FnMut(u32) -> Option<(f64, f64, f64)>,
    {
        if matches!(cond, HateClearCondition::All) {
            self.npc_hate.remove(&npc_id);
            return None;
        }
        let cur = self.npc_hate.get_mut(&npc_id)?;
        cur.retain(|(id, hate)| {
            let Ok(actor_id) = id.parse::<u32>() else {
                return false;
            };
            match cond {
                HateClearCondition::All => false,
                HateClearCondition::Invalid => resolve_pos(actor_id).is_some(),
                HateClearCondition::Below(min_hate) => *hate >= min_hate,
                HateClearCondition::BeyondDistSq {
                    origin: (ox, oy, oz),
                    max_dist_sq,
                } => match resolve_pos(actor_id) {
                    Some((ax, ay, az)) => {
                        let dx = ax - ox;
                        let dy = ay - oy;
                        let dz = az - oz;
                        dx * dx + dy * dy + dz * dz <= max_dist_sq
                    }
                    None => false,
                },
            }
        });
        if cur.is_empty() {
            self.npc_hate.remove(&npc_id);
            None
        } else {
            let refs: Vec<(&str, f64)> = cur.iter().map(|(id, h)| (id.as_str(), *h)).collect();
            let (sel, _) = l2_cold_world_core::fight_loop::select_most_hated(&refs);
            sel.and_then(|s| s.parse::<u32>().ok())
        }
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
            if let Some((group_idx, cand_idx)) = self.random_spawn_member_by_npc.remove(&nid) {
                // Free the dead candidate count so the scheduled respawn re-rolls across
                // all candidates, while keeping `living_plus_pending_total` reserved until
                // the respawn timer fires.
                if let Some(group) = self.random_spawn_groups.get_mut(group_idx) {
                    if let Some(cnt) = group.living_by_cand.get_mut(cand_idx) {
                        *cnt = cnt.saturating_sub(1);
                    }
                }
                self.random_spawn_respawn_by_seq
                    .insert(seq, (group_idx, cand_idx));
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
    let z = l2_world_data::spawn::resolve_territory_spawn_z(max_z, None);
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

/// Castle default teleporters (`12325..=12341`) carry canonical `Monster`
/// template kind in data catalogs, so normalize spawned instances to
/// non-attackable `Citizen` templates to prevent players or bots from attacking them.
#[inline]
pub(super) fn is_castle_default_teleporter(self_id: u32) -> bool {
    (12325..=12341).contains(&self_id)
}

#[inline]
fn normalize_castle_default_teleporter(base: &Arc<NpcTemplate>) -> Arc<NpcTemplate> {
    if is_castle_default_teleporter(base.self_id) && base.is_attackable() {
        let mut cloned = (**base).clone();
        cloned.kind = "Citizen".to_string();
        cloned.hostile = false;
        Arc::new(cloned)
    } else {
        Arc::clone(base)
    }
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
    let tmpl = normalize_castle_default_teleporter(&blueprint.template);
    let tmpl = &tmpl;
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
            let roll = u32::try_from(
                npc_world.rng.next_u64() % u64::from(SPAWN_AGGRO_DELAY_BUCKETS),
            )
            .unwrap_or(0);
            npc_world
                .aggro_spawn_at_ms
                .saturating_add(sample_spawn_aggro_delay_ms(roll))
        } else {
            0
        },
        lod_tier: 0,
    };

    if hot_world.upsert_entity(spec).is_err() {
        return None;
    }
    aoi_grid.upsert(npc_id, f64::from(loc_x), f64::from(loc_y));

    if tmpl.raid_boss {
        npc_world.raid_objects.insert(npc_id);
    }
    #[cfg(feature = "bots")]
    npc_world.index_clan_quest_source(tmpl.self_id, npc_id);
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

type TerritorySpawnKey = (u32, SpawnPeriod, Vec<(i32, i32, i32, i32)>);

fn territory_spawn_key(
    self_id: u32,
    period: SpawnPeriod,
    bounds: &[NpcTerritoryBound],
) -> TerritorySpawnKey {
    (
        self_id,
        period,
        bounds
            .iter()
            .map(|b| (b.loc_x, b.loc_y, b.min_z, b.max_z))
            .collect(),
    )
}

/// Synchronizes Day/Night NPC spawns across the real C4 world clock. Despawns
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
    let zaken_night = is_night && is_zaken_night_at(state.epoch_now_ms());
    if prev == Some(is_night) {
        if !state.npc_world.zaken_state.is_empty()
            && state
                .npc_world
                .zaken_state
                .values()
                .any(|s| s.is_night != zaken_night)
        {
            sync_zaken_day_night_state(state, zaken_night, outbound);
        }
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

    // Count already-living NPCs and active non-minion pending respawns keyed by
    // (self_id, period[, fixed_coord | territory bounds]) so:
    // - surviving mobs of one period never suppress the opposite period for mixed Day/Night self_ids,
    // - a single surviving mob on a multi-coord spawn skips only its own occupied coord/slot,
    // - distinct territory polygons sharing a self_id keep independent spawn budgets across transitions,
    // - a killed Day/Night boss or mob on respawn cooldown never respawns early at dusk/dawn.
    let mut alive_fixed: HashMap<(u32, SpawnPeriod, i32, i32, i32), u32> = HashMap::new();
    let mut alive_fixed_by_period: HashMap<(u32, SpawnPeriod), u32> = HashMap::new();
    let mut existing_territory: HashMap<TerritorySpawnKey, u32> = HashMap::new();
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
            *existing_territory
                .entry(territory_spawn_key(npc.template.self_id, bp.period, &bp.bounds))
                .or_default() += 1;
        }
    }
    let mut pending_fixed: HashMap<(u32, SpawnPeriod, i32, i32, i32), u32> = HashMap::new();
    let mut pending_fixed_by_period: HashMap<(u32, SpawnPeriod), u32> = HashMap::new();
    for Reverse(ev) in &state.npc_world.pending_respawns {
        if state.npc_world.minion_respawn_leader_by_seq.contains_key(&ev.seq) {
            continue;
        }
        let bp = &ev.blueprint;
        if let Some(coord) = bp.fixed_coord {
            *pending_fixed
                .entry((bp.template.self_id, bp.period, coord.loc_x, coord.loc_y, coord.loc_z))
                .or_default() += 1;
            *pending_fixed_by_period
                .entry((bp.template.self_id, bp.period))
                .or_default() += 1;
        } else {
            *existing_territory
                .entry(territory_spawn_key(bp.template.self_id, bp.period, &bp.bounds))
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
                        .unwrap_or(0)
                        .saturating_add(
                            pending_fixed_by_period
                                .get(&(spawn_def.self_id, target_period))
                                .copied()
                                .unwrap_or(0),
                        );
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
                            Some(&mut state.geodata),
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
                        let already = alive_fixed
                            .get(&ck)
                            .copied()
                            .unwrap_or(0)
                            .saturating_add(pending_fixed.get(&ck).copied().unwrap_or(0));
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
                            Some(&mut state.geodata),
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
                let key = territory_spawn_key(spawn_def.self_id, target_period, &bounds);
                let deficit = if let Some(existing) = existing_territory.get_mut(&key) {
                    let covered = (*existing).min(spawn_def.total);
                    *existing -= covered;
                    spawn_def.total - covered
                } else {
                    spawn_def.total
                };
                if deficit > 0 {
                    let mut capped_def = spawn_def.clone();
                    capped_def.total = deficit;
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
                        Some(&mut state.geodata),
                    );
                    for (id, x, y, _z) in added {
                        spawned_ids.push((id, f64::from(x), f64::from(y)));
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
                    let adds = spawn_minions_for_leader_with_geo(
                        npc_id,
                        spawn_def.self_id,
                        x.round() as i32,
                        y.round() as i32,
                        lz,
                        target_period,
                        &mut state.npc_world,
                        &mut state.hot_world,
                        &mut state.aoi_grid,
                        Some(&mut state.geodata),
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
    let effective_zaken_night = is_night && is_zaken_night_at(state.epoch_now_ms());
    sync_zaken_day_night_state(state, effective_zaken_night, outbound);
    transitioned
}

/// Canonical C4 Zaken night check: game hours `0..5` (`00:00..04:59`).
/// World day/night ends at hour `6`, so Zaken transitions to day mode one game hour earlier.
pub(super) fn is_zaken_night_hour(game_hour: i64) -> bool {
    (0..ZAKEN_NIGHT_END_HOUR).contains(&game_hour)
}

/// Resolves whether Zaken (`12374`) is in night mode at `unix_ms` using the shared game clock.
pub(super) fn is_zaken_night_at(unix_ms: i64) -> bool {
    let (hour, _, _) = super::world_time::game_clock_hm_and_night(unix_ms);
    is_zaken_night_hour(hour)
}

/// Returns whether `(x, y, z)` lies inside Zaken's safe ship lair bounds.
pub(super) fn is_inside_zaken_lair(x: f32, y: f32, z: f32) -> bool {
    x.is_finite()
        && y.is_finite()
        && z.is_finite()
        && (ZAKEN_LAIR_MIN_X as f32..=ZAKEN_LAIR_MAX_X as f32).contains(&x)
        && (ZAKEN_LAIR_MIN_Y as f32..=ZAKEN_LAIR_MAX_Y as f32).contains(&y)
        && (ZAKEN_LAIR_MIN_Z as f32..=ZAKEN_LAIR_MAX_Z as f32).contains(&z)
}

/// Canonical C4 Zaken day/night profile: night enables 20x HP regen (`4227`)
/// and disables daytime room self-teleport; day restores 1x HP regen (`4242`)
/// and enables room self-teleport (`4222`).
pub(super) const fn zaken_day_night_profile(is_night: bool) -> ZakenDayNightState {
    if is_night {
        ZakenDayNightState {
            is_night: true,
            hp_regen_mul: ZAKEN_NIGHT_HP_REGEN_MUL,
            self_teleport_enabled: false,
        }
    } else {
        ZakenDayNightState {
            is_night: false,
            hp_regen_mul: ZAKEN_DAY_HP_REGEN_MUL,
            self_teleport_enabled: true,
        }
    }
}

/// Updates Zaken's regen multiplier and `zaken_state` directly on `(npc_world, hot_world)`
/// so boot-time spawn paths initialize Zaken before `WorldState` exists.
fn apply_zaken_day_night_state_inner(
    npc_world: &mut NpcWorld,
    hot_world: &mut HotWorldEngine,
    npc_id: u32,
    is_night: bool,
) -> Option<ZakenDayNightState> {
    let base_hp_regen = npc_world
        .npcs
        .get(&npc_id)
        .filter(|n| !n.dead && n.template.self_id == l2_world_data::spawn::ZAKEN_SELF_ID)
        .map(|n| n.template.rev_hp / 3.0)?;
    let profile = zaken_day_night_profile(is_night);
    let (_, mp_regen, cp_regen) = hot_world
        .get_regen(npc_id)
        .unwrap_or((base_hp_regen as f32, 0.0, 0.0));
    let hp_regen = (base_hp_regen * profile.hp_regen_mul).max(0.0) as f32;
    let _ = hot_world.set_regen(npc_id, hp_regen, mp_regen, cp_regen);
    npc_world.zaken_state.insert(npc_id, profile);
    Some(profile)
}

/// Applies Zaken's canonical day/night HP regen multiplier and self-teleport flag
/// to a single living Zaken (`12374`) instance and enforces lair bounds safety.
pub(super) fn apply_zaken_day_night_state(
    state: &mut WorldState,
    npc_id: u32,
    is_night: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> Option<ZakenDayNightState> {
    let profile = apply_zaken_day_night_state_inner(
        &mut state.npc_world,
        &mut state.hot_world,
        npc_id,
        is_night,
    )?;
    enforce_zaken_lair_safety(state, npc_id, outbound);
    Some(profile)
}

/// Synchronizes every living Zaken (`12374`) instance with the current game day/night flag.
pub(super) fn sync_zaken_day_night_state(
    state: &mut WorldState,
    is_night: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> usize {
    let zaken_ids: Vec<u32> = state
        .npc_world
        .npcs
        .iter()
        .filter(|(_, n)| !n.dead && n.template.self_id == l2_world_data::spawn::ZAKEN_SELF_ID)
        .map(|(&id, _)| id)
        .collect();
    let mut updated = 0usize;
    for npc_id in zaken_ids {
        if apply_zaken_day_night_state(state, npc_id, is_night, outbound).is_some() {
            updated += 1;
        }
    }
    updated
}

/// Resets a living Zaken (`12374`) back inside safe ship lair bounds if its
/// position is non-finite or escaped the lair volume. Returns `true` when reset.
pub(super) fn enforce_zaken_lair_safety(
    state: &mut WorldState,
    npc_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let is_living_zaken = state
        .npc_world
        .npcs
        .get(&npc_id)
        .is_some_and(|n| !n.dead && n.template.self_id == l2_world_data::spawn::ZAKEN_SELF_ID);
    if !is_living_zaken {
        return false;
    }
    let Some(snap) = state.hot_world.get_entity(npc_id) else {
        return false;
    };
    if is_inside_zaken_lair(snap.x, snap.y, snap.z) {
        return false;
    }
    raid_boss_leash_reset_home(state, npc_id, outbound);
    true
}

/// Daytime-only Zaken self-teleport (`4222`) into one of the 15 canonical ship rooms.
/// Fails closed during night, unknown period, death, or for non-Zaken NPCs.
// Reserved for L2 Zaken combat AI daytime room self-teleport (skill 4222).
#[allow(dead_code)]
pub(super) fn zaken_teleport_to_room(
    state: &mut WorldState,
    npc_id: u32,
    room_index: usize,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let is_living_zaken = state
        .npc_world
        .npcs
        .get(&npc_id)
        .is_some_and(|n| !n.dead && n.template.self_id == l2_world_data::spawn::ZAKEN_SELF_ID);
    if !is_living_zaken {
        return false;
    }
    let can_teleport = state
        .npc_world
        .zaken_state
        .get(&npc_id)
        .map(|s| s.self_teleport_enabled)
        .unwrap_or_else(|| state.npc_world.last_is_night == Some(false));
    if !can_teleport {
        return false;
    }
    let (rx, ry, rz) = ZAKEN_ROOM_COORDS[room_index % ZAKEN_ROOM_COORDS.len()];
    let head = state.npc_world.npcs.get(&npc_id).map(|n| n.head).unwrap_or(0);
    teleport_npc_to(state, npc_id, rx, ry, rz, head, outbound);
    state.npc_world.npc_hate.remove(&npc_id);
    state.npc_world.npc_pathfind_fails.remove(&npc_id);
    if let Some(snap) = state.hot_world.get_entity(npc_id) {
        let _ = state.hot_world.set_flags(npc_id, snap.flags & !FLAG_COMBAT);
    }
    if let Some(n) = state.npc_world.npcs.get_mut(&npc_id) {
        n.combat = None;
        n.state_attack = false;
        n.state_run = false;
    }
    true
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
#[cfg(test)]
pub(super) fn spawn_initial_npcs(
    world_data: &LoadedWorldData,
    npc_world: &mut NpcWorld,
    hot_world: &mut HotWorldEngine,
    aoi_grid: &mut SpatialGrid2D,
) -> usize {
    spawn_initial_npcs_with_geodata(world_data, npc_world, hot_world, aoi_grid, None)
}

/// Spawns all initial NPCs from `LoadedWorldData` into `HotWorldEngine` and `SpatialGrid2D`,
/// grounding territory spawns and fallback leader minions against `geodata` when supplied.
pub(super) fn spawn_initial_npcs_with_geodata(
    world_data: &LoadedWorldData,
    npc_world: &mut NpcWorld,
    hot_world: &mut HotWorldEngine,
    aoi_grid: &mut SpatialGrid2D,
    geodata: Option<&mut super::geodata::NativeGeodata>,
) -> usize {
    let now_unix_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis().min(i64::MAX as u128) as i64)
        .unwrap_or(0);
    let world_is_night = super::world_time::is_game_night(now_unix_ms);
    let spawned = spawn_initial_npcs_for_period_with_geodata(
        world_data,
        npc_world,
        hot_world,
        aoi_grid,
        world_is_night,
        geodata,
    );
    // Reconcile Zaken immediately for the `05:00..05:59` game-hour window where
    // world spawns remain in night mode while Zaken switches to day mode.
    let zaken_is_night = is_zaken_night_at(now_unix_ms);
    if zaken_is_night != world_is_night {
        let zids: Vec<u32> = npc_world.zaken_state.keys().copied().collect();
        for zid in zids {
            apply_zaken_day_night_state_inner(npc_world, hot_world, zid, zaken_is_night);
        }
    }
    spawned
}

#[cfg(test)]
pub(super) fn spawn_initial_npcs_for_period(
    world_data: &LoadedWorldData,
    npc_world: &mut NpcWorld,
    hot_world: &mut HotWorldEngine,
    aoi_grid: &mut SpatialGrid2D,
    is_night: bool,
) -> usize {
    spawn_initial_npcs_for_period_with_geodata(
        world_data,
        npc_world,
        hot_world,
        aoi_grid,
        is_night,
        None,
    )
}

pub(super) fn spawn_initial_npcs_for_period_with_geodata(
    world_data: &LoadedWorldData,
    npc_world: &mut NpcWorld,
    hot_world: &mut HotWorldEngine,
    aoi_grid: &mut SpatialGrid2D,
    is_night: bool,
    mut geodata: Option<&mut super::geodata::NativeGeodata>,
) -> usize {
    npc_world.last_is_night = Some(is_night);
    hydrate_leader_minion_defs(world_data, npc_world);
    hydrate_dynamic_extra_blueprints(
        &world_data.dynamic_world_extra_spawns,
        &world_data.dynamic_world_extra_triggers,
        npc_world,
    );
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
                geodata.as_deref_mut(),
            );
            spawned += added.len();
            if spawn_def.self_id == l2_world_data::spawn::ZAKEN_SELF_ID {
                for &(zaken_oid, _, _, _) in &added {
                    apply_zaken_day_night_state_inner(npc_world, hot_world, zaken_oid, is_night);
                }
            }
            if !added.is_empty() && npc_world.leader_minion_defs.contains_key(&spawn_def.self_id) {
                for (leader_oid, lx, ly, lz) in added {
                    spawned += spawn_minions_for_leader_with_geo(
                        leader_oid,
                        spawn_def.self_id,
                        lx,
                        ly,
                        lz,
                        spawn_def.period,
                        npc_world,
                        hot_world,
                        aoi_grid,
                        geodata.as_deref_mut(),
                    )
                    .len();
                }
            }
        }
    }
    spawned +=
        spawn_random_spawn_groups(world_data, npc_world, hot_world, aoi_grid, is_night, geodata);
    spawned
}

/// Indexes dynamic world extra spawn blueprints (`dynamic: true`) by `spawnTrigger`
/// without spawning them at boot (siege/agit/SSQ/on-demand NPCs stay inactive until triggered).
pub(super) fn hydrate_dynamic_extra_blueprints(
    blueprints: &[crate::data_loader::NpcSpawnArea],
    triggers: &HashMap<String, String>,
    npc_world: &mut NpcWorld,
) {
    npc_world.dynamic_extra_blueprints.clear();
    for area in blueprints {
        let key = triggers
            .get(&area.self_id)
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .unwrap_or("on_demand")
            .to_string();
        npc_world
            .dynamic_extra_blueprints
            .entry(key)
            .or_default()
            .push(area.clone());
    }
}

/// Spawns all dynamic extra areas matching `trigger`, deduplicating fixed-coordinate entries
/// within `±2u` (including intra-batch duplicates) and capping empty-`coords` territory entries
/// against currently live spawned NPCs for the same `(trigger, area, spawn_index)` slot.
#[allow(dead_code)]
pub(super) fn spawn_dynamic_extra_by_trigger(
    world_data: &LoadedWorldData,
    trigger: &str,
    npc_world: &mut NpcWorld,
    hot_world: &mut HotWorldEngine,
    aoi_grid: &mut SpatialGrid2D,
) -> usize {
    let Some(areas) = npc_world.dynamic_extra_blueprints.get(trigger).cloned() else {
        return 0;
    };
    let mut existing_coords: HashMap<u32, Vec<(i32, i32, i32)>> = HashMap::new();
    for n in npc_world.npcs.values() {
        if !n.dead {
            existing_coords
                .entry(n.template.self_id)
                .or_default()
                .push((n.home_x, n.home_y, n.home_z));
        }
    }
    let has_nearby_coord = |map: &HashMap<u32, Vec<(i32, i32, i32)>>,
                            self_id: u32,
                            x: i32,
                            y: i32,
                            z: i32|
     -> bool {
        map.get(&self_id).is_some_and(|pts| {
            pts.iter().any(|&(ex, ey, ez)| {
                (ex.saturating_sub(x)).abs() <= 2
                    && (ey.saturating_sub(y)).abs() <= 2
                    && (ez.saturating_sub(z)).abs() <= 2
            })
        })
    };
    let mut spawned_ids = Vec::new();
    for area in &areas {
        let bounds: Arc<[NpcTerritoryBound]> = Arc::from(area.bounds.as_slice());
        for (spawn_idx, spawn_def) in area.spawns.iter().enumerate() {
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
            let slot_key = (trigger.to_string(), area.self_id.clone(), spawn_idx);
            if !spawn_def.coords.is_empty() {
                let mut filtered = spawn_def.clone();
                let mut kept = Vec::with_capacity(spawn_def.coords.len());
                for c in &spawn_def.coords {
                    if has_nearby_coord(&existing_coords, spawn_def.self_id, c.loc_x, c.loc_y, c.loc_z)
                    {
                        continue;
                    }
                    existing_coords
                        .entry(spawn_def.self_id)
                        .or_default()
                        .push((c.loc_x, c.loc_y, c.loc_z));
                    kept.push(*c);
                }
                if kept.is_empty() {
                    continue;
                }
                // `spawn_definition_instances_with_ids` spawns `total` copies per fixed coord.
                filtered.total = 1;
                filtered.coords = kept;
                let added = spawn_definition_instances_with_ids(
                    tmpl,
                    &filtered,
                    &bounds,
                    aggro_radius,
                    clan_name,
                    help_radius,
                    has_spoils,
                    npc_world,
                    hot_world,
                    aoi_grid,
                    None,
                );
                let mut slot_added = Vec::with_capacity(added.len());
                for (oid, _, _, _) in added {
                    spawned_ids.push(oid);
                    slot_added.push(oid);
                }
                if !slot_added.is_empty() {
                    npc_world
                        .active_dynamic_extra_slots
                        .entry(slot_key)
                        .or_default()
                        .extend(slot_added);
                }
            } else {
                let slot_ids = npc_world
                    .active_dynamic_extra_slots
                    .entry(slot_key.clone())
                    .or_default();
                slot_ids.retain(|oid| npc_world.npcs.get(oid).is_some_and(|n| !n.dead));
                let live_count = u32::try_from(slot_ids.len()).unwrap_or(u32::MAX);
                if live_count >= spawn_def.total {
                    continue;
                }
                let mut capped = spawn_def.clone();
                capped.total = spawn_def.total - live_count;
                let added = spawn_definition_instances_with_ids(
                    tmpl,
                    &capped,
                    &bounds,
                    aggro_radius,
                    clan_name,
                    help_radius,
                    has_spoils,
                    npc_world,
                    hot_world,
                    aoi_grid,
                    None,
                );
                let mut slot_added = Vec::with_capacity(added.len());
                for (oid, _, _, _) in added {
                    spawned_ids.push(oid);
                    slot_added.push(oid);
                }
                if !slot_added.is_empty() {
                    npc_world
                        .active_dynamic_extra_slots
                        .entry(slot_key)
                        .or_default()
                        .extend(slot_added);
                }
            }
        }
    }
    let count = spawned_ids.len();
    if !spawned_ids.is_empty() {
        npc_world
            .active_dynamic_extra_npcs
            .entry(trigger.to_string())
            .or_default()
            .extend(spawned_ids);
    }
    count
}

/// Despawns every live dynamic extra NPC spawned under `trigger`.
#[allow(dead_code)]
pub(super) fn despawn_dynamic_extra_by_trigger(
    trigger: &str,
    npc_world: &mut NpcWorld,
    hot_world: &mut HotWorldEngine,
    aoi_grid: &mut SpatialGrid2D,
) -> usize {
    npc_world
        .active_dynamic_extra_slots
        .retain(|(t, _, _), _| t != trigger);
    let Some(ids) = npc_world.active_dynamic_extra_npcs.remove(trigger) else {
        return 0;
    };
    let mut removed = 0usize;
    for npc_id in ids {
        if npc_world.npcs.remove(&npc_id).is_some() {
            npc_world.remove_npc_runtime_state(npc_id);
            npc_world.active_wander_npcs.remove(&npc_id);
            let _ = hot_world.remove_entity(npc_id);
            aoi_grid.remove(npc_id);
            removed += 1;
        }
    }
    removed
}

fn roll_random_group_candidate(
    group: &RandomSpawnGroupState,
    is_night: bool,
    rng: &mut CombatRng,
) -> Option<usize> {
    let eligible: Vec<usize> = group
        .candidates
        .iter()
        .enumerate()
        .filter(|(idx, cand)| {
            group.living_by_cand.get(*idx).copied().unwrap_or(0) < cand.total
                && spawn_period_active(cand.blueprint.period, is_night)
        })
        .map(|(idx, _)| idx)
        .collect();
    if eligible.is_empty() {
        return None;
    }
    let pick = (rng.next_f64() * eligible.len() as f64)
        .floor()
        .clamp(0.0, (eligible.len() - 1) as f64) as usize;
    Some(eligible[pick])
}

/// Initializes and spawns mutually exclusive `random_spawn` maker groups
/// (e.g. Treasure Box vs Mimic), respecting each maker's `maximum_npc` cap.
fn spawn_random_spawn_groups(
    world_data: &LoadedWorldData,
    npc_world: &mut NpcWorld,
    hot_world: &mut HotWorldEngine,
    aoi_grid: &mut SpatialGrid2D,
    is_night: bool,
    mut geodata: Option<&mut super::geodata::NativeGeodata>,
) -> usize {
    npc_world.random_spawn_groups.clear();
    npc_world.random_spawn_member_by_npc.clear();
    npc_world.random_spawn_respawn_by_seq.clear();

    let mut spawned = 0usize;
    for group_def in &world_data.random_spawn_chests {
        let bounds: Arc<[NpcTerritoryBound]> = Arc::from(group_def.bounds.as_slice());
        let mut candidates = Vec::with_capacity(group_def.candidates.len());
        let mut total_cap = 0u32;
        for cand in &group_def.candidates {
            let Some(tmpl) = world_data.npc_templates.get(&cand.self_id) else {
                continue;
            };
            let aggro_radius = world_data
                .npc_aggro_ranges
                .get(&cand.self_id)
                .copied()
                .unwrap_or(DEFAULT_HOSTILE_AGGRO_RANGE);
            let (clan_name, help_radius) = world_data
                .npc_clans
                .get(&cand.self_id)
                .map(|c| (Arc::from(c.clan_name.as_str()), c.help_radius))
                .unwrap_or_else(|| (Arc::from(""), 0.0));
            let has_spoils = npc_has_spoils(world_data, cand.self_id);
            let bp = Arc::new(SpawnBlueprint {
                template: Arc::clone(tmpl),
                fixed_coord: cand.coords.first().copied(),
                bounds: Arc::clone(&bounds),
                respawn_sec: cand.respawn_sec,
                bias_sec: cand.bias_sec,
                period: cand.period,
                aggro_radius,
                clan_name,
                help_radius,
                has_spoils,
            });
            let cand_total = cand.total.max(1);
            total_cap = total_cap.saturating_add(cand_total);
            candidates.push(RandomSpawnCandidateState {
                total: cand_total,
                blueprint: bp,
            });
        }
        if candidates.is_empty() {
            continue;
        }
        let group_idx = npc_world.random_spawn_groups.len();
        let cand_len = candidates.len();
        let max_slots = group_def.maximum_npc.min(total_cap);
        npc_world.random_spawn_groups.push(RandomSpawnGroupState {
            max_npc: group_def.maximum_npc,
            candidates,
            living_by_cand: vec![0; cand_len],
            living_plus_pending_total: 0,
        });
        for _ in 0..max_slots {
            let Some(cand_idx) = roll_random_group_candidate(
                &npc_world.random_spawn_groups[group_idx],
                is_night,
                &mut npc_world.rng,
            ) else {
                break;
            };
            let bp = Arc::clone(&npc_world.random_spawn_groups[group_idx].candidates[cand_idx].blueprint);
            if let Some((npc_id, _, _, _)) = spawn_instance_from_blueprint_with_geodata(
                npc_world,
                hot_world,
                aoi_grid,
                &bp,
                geodata.as_deref_mut(),
            ) {
                let group = &mut npc_world.random_spawn_groups[group_idx];
                group.living_by_cand[cand_idx] = group.living_by_cand[cand_idx].saturating_add(1);
                group.living_plus_pending_total =
                    group.living_plus_pending_total.saturating_add(1);
                npc_world
                    .random_spawn_member_by_npc
                    .insert(npc_id, (group_idx, cand_idx));
                spawned += 1;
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

#[cfg(test)]
fn cleanup_sessions_for_despawned_npc(
    sessions: &mut HashMap<u64, ConnSession>,
    npc_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let del_pkt = encode_delete_ob(npc_id as i32);
    let npc_i32 = npc_id as i32;
    for (&conn_id, session) in sessions.iter_mut() {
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
        if session
            .combat
            .pending_hit
            .is_some_and(|hit| hit.target_id == npc_id)
        {
            session.combat.clear_pending_hits();
        } else {
            session.combat.extra_hits.retain(|hit| hit.target_id != npc_id);
        }
        if session.known_npcs.remove(&npc_id) {
            if let Some(framed) = session.frame_outbound(&del_pkt) {
                outbound.push(OutboundCmd::Send(conn_id, framed));
            }
        }
    }
}

/// Split-borrow single-owner kill bridge used by autonomous cold-epic ticks so
/// `WorldState.sim` can stay borrowed while cleaning up boss, minions, spatial
/// grids, and viewer sessions with `DeleteObject` packets.
#[cfg(test)]
pub(super) fn kill_open_world_grand_boss_with_sessions(
    npc_world: &mut NpcWorld,
    hot_world: &mut HotWorldEngine,
    aoi_grid: &mut SpatialGrid2D,
    sessions: &mut HashMap<u64, ConnSession>,
    npc_id: u32,
    mono_now_ms: u64,
    epoch_now_ms: i64,
    outbound: &mut Vec<OutboundCmd>,
) -> Option<OpenWorldGrandBossKill> {
    if npc_world
        .validate_open_world_grand_boss_kill(hot_world, npc_id)
        .is_none()
    {
        return None;
    }
    let minion_ids = npc_world
        .minions_by_leader
        .get(&npc_id)
        .cloned()
        .unwrap_or_default();
    let kill = npc_world.kill_open_world_grand_boss(
        hot_world,
        aoi_grid,
        npc_id,
        mono_now_ms,
        epoch_now_ms,
    )?;
    cleanup_sessions_for_despawned_npc(sessions, npc_id, outbound);
    for mid in minion_ids {
        cleanup_sessions_for_despawned_npc(sessions, mid, outbound);
    }
    Some(kill)
}

/// Split-borrow single-owner kill bridge used by autonomous key-gated Grand Boss
/// ticks (`Baium 12372`, `Zaken 12374`) so `WorldState.sim` can stay borrowed
/// while cleaning up the boss, minions (e.g. Baium's 5 Archangels `12373`),
/// spatial grids, suppression flag, and viewer sessions with `DeleteObject`.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(super) fn kill_key_gated_grand_boss_with_sessions(
    npc_world: &mut NpcWorld,
    hot_world: &mut HotWorldEngine,
    aoi_grid: &mut SpatialGrid2D,
    sessions: &mut HashMap<u64, ConnSession>,
    npc_id: u32,
    mono_now_ms: u64,
    epoch_now_ms: i64,
    outbound: &mut Vec<OutboundCmd>,
) -> Option<OpenWorldGrandBossKill> {
    let minion_ids = npc_world
        .minions_by_leader
        .get(&npc_id)
        .cloned()
        .unwrap_or_default();
    let kill = npc_world.kill_key_gated_grand_boss(
        hot_world,
        aoi_grid,
        npc_id,
        mono_now_ms,
        epoch_now_ms,
    )?;
    cleanup_sessions_for_despawned_npc(sessions, npc_id, outbound);
    for mid in minion_ids {
        cleanup_sessions_for_despawned_npc(sessions, mid, outbound);
    }
    Some(kill)
}

/// Split-borrow single-owner kill bridge used by autonomous multi-party
/// alliance raids (`Antharas 12211`, `Valakas 12899`).
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(super) fn kill_alliance_grand_boss_with_sessions(
    npc_world: &mut NpcWorld,
    hot_world: &mut HotWorldEngine,
    aoi_grid: &mut SpatialGrid2D,
    sessions: &mut HashMap<u64, ConnSession>,
    npc_id: u32,
    mono_now_ms: u64,
    epoch_now_ms: i64,
    outbound: &mut Vec<OutboundCmd>,
) -> Option<OpenWorldGrandBossKill> {
    let minion_ids = npc_world
        .minions_by_leader
        .get(&npc_id)
        .cloned()
        .unwrap_or_default();
    let kill = npc_world.kill_alliance_grand_boss(
        hot_world,
        aoi_grid,
        npc_id,
        mono_now_ms,
        epoch_now_ms,
    )?;
    cleanup_sessions_for_despawned_npc(sessions, npc_id, outbound);
    for mid in minion_ids {
        cleanup_sessions_for_despawned_npc(sessions, mid, outbound);
    }
    Some(kill)
}

/// Caches resolved minion templates/metadata on `NpcWorld` so boss/leader
/// respawns can spawn minions without borrowing `LoadedWorldData`.
pub(super) fn hydrate_leader_minion_defs(world_data: &LoadedWorldData, npc_world: &mut NpcWorld) {
    if world_data.minion_groups.is_empty()
        && !world_data.npc_templates.contains_key(&ARCHANGEL_SELF_ID)
    {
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
    // Baium (`12372`) spawns five non-respawning Archangels (`12373`) at fixed
    // Tower of Insolence 14F coordinates (kept in code so the static raid-boss
    // minion table row count stays unchanged).
    if !npc_world
        .leader_minion_defs
        .contains_key(&l2_world_data::spawn::BAIUM_SELF_ID)
    {
        if let Some(tmpl) = world_data.npc_templates.get(&ARCHANGEL_SELF_ID) {
            let aggro_radius = world_data
                .npc_aggro_ranges
                .get(&ARCHANGEL_SELF_ID)
                .copied()
                .unwrap_or(DEFAULT_HOSTILE_AGGRO_RANGE);
            let (clan_name, help_radius) = world_data
                .npc_clans
                .get(&ARCHANGEL_SELF_ID)
                .map(|c| (Arc::from(c.clan_name.as_str()), c.help_radius))
                .unwrap_or_else(|| (Arc::from(""), 0.0));
            let spec = ResolvedMinionSpec {
                template: Arc::clone(tmpl),
                min: BAIUM_ARCHANGEL_COORDS.len() as u32,
                max: BAIUM_ARCHANGEL_COORDS.len() as u32,
                respawn_sec: 0,
                respawn_jitter_sec: 0,
                coords: BAIUM_ARCHANGEL_COORDS.to_vec(),
                offsets: Vec::new(),
                aggro_radius,
                clan_name,
                help_radius,
                has_spoils: npc_has_spoils(world_data, ARCHANGEL_SELF_ID),
            };
            npc_world
                .leader_minion_defs
                .insert(l2_world_data::spawn::BAIUM_SELF_ID, Arc::from([spec]));
        }
    }
}

/// Spawns minion adds for a newly spawned boss/leader instance (non-recursive).
/// Returns `(minion_oid, x, y)` tuples so callers can notify nearby players.
#[allow(clippy::too_many_arguments)]
#[cfg(test)]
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
    spawn_minions_for_leader_with_geo(
        leader_oid,
        boss_template_id,
        leader_x,
        leader_y,
        leader_z,
        period,
        npc_world,
        hot_world,
        aoi_grid,
        None,
    )
}

/// Variant of [`spawn_minions_for_leader`] that samples fallback minion offsets
/// from the C4 hollow ring `[-200..=-51] U [50..=199]` and validates up to 10
/// attempts via bidirectional `MoveStraightTest` when geodata is loaded.
#[allow(clippy::too_many_arguments)]
pub(super) fn spawn_minions_for_leader_with_geo(
    leader_oid: u32,
    boss_template_id: u32,
    leader_x: i32,
    leader_y: i32,
    leader_z: i32,
    period: SpawnPeriod,
    npc_world: &mut NpcWorld,
    hot_world: &mut HotWorldEngine,
    aoi_grid: &mut SpatialGrid2D,
    mut geodata: Option<&mut super::geodata::NativeGeodata>,
) -> Vec<(u32, i32, i32)> {
    if npc_world.minion_leader_by_npc.contains_key(&leader_oid)
        || npc_world.minions_by_leader.get(&leader_oid).is_some_and(|mids| {
            mids.iter()
                .any(|mid| npc_world.npcs.get(mid).is_some_and(|n| !n.dead))
        })
    {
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
                let mut chosen = None;
                let leader_pos = (leader_x, leader_y, leader_z);
                for _ in 0..10 {
                    let rx_roll = (npc_world.rng.next_u64() % 300) as u32;
                    let ry_roll = (npc_world.rng.next_u64() % 300) as u32;
                    let (ox, oy) = l2_hot_world_core::npc_ai::sample_hollow_minion_offset(
                        rx_roll, ry_roll,
                    );
                    let cand_x = leader_x.saturating_add(ox);
                    let cand_y = leader_y.saturating_add(oy);
                    let cand_z = if let Some(geo) = geodata.as_deref_mut() {
                        geo.floor_z(cand_x, cand_y, leader_z).unwrap_or(leader_z)
                    } else {
                        leader_z
                    };
                    let ok = if let Some(geo) = geodata.as_deref_mut() {
                        !geo.has_region_for(cand_x, cand_y)
                            || geo.can_walk_straight_bidirectional(
                                leader_pos,
                                (cand_x, cand_y, cand_z),
                            )
                    } else {
                        true
                    };
                    let cand = NpcSpawnCoord {
                        loc_x: cand_x,
                        loc_y: cand_y,
                        loc_z: cand_z,
                        head: 0,
                    };
                    if ok {
                        chosen = Some(cand);
                        break;
                    }
                }
                chosen.unwrap_or(NpcSpawnCoord {
                    loc_x: leader_x,
                    loc_y: leader_y,
                    loc_z: leader_z,
                    head: 0,
                })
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
#[cfg(test)]
pub(super) fn spawn_extra_npc_areas(
    areas: &[crate::data_loader::NpcSpawnArea],
    world_data: &LoadedWorldData,
    npc_world: &mut NpcWorld,
    hot_world: &mut HotWorldEngine,
    aoi_grid: &mut SpatialGrid2D,
) -> usize {
    spawn_extra_npc_areas_with_geodata(areas, world_data, npc_world, hot_world, aoi_grid, None)
}

/// Spawns extra spawn areas, grounding territory spawns against `geodata` when supplied.
pub(super) fn spawn_extra_npc_areas_with_geodata(
    areas: &[crate::data_loader::NpcSpawnArea],
    world_data: &LoadedWorldData,
    npc_world: &mut NpcWorld,
    hot_world: &mut HotWorldEngine,
    aoi_grid: &mut SpatialGrid2D,
    mut geodata: Option<&mut super::geodata::NativeGeodata>,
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
                geodata.as_deref_mut(),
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
    mut geodata: Option<&mut super::geodata::NativeGeodata>,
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
                if let Some(entry) = spawn_instance_from_blueprint_with_geodata(
                    npc_world,
                    hot_world,
                    aoi_grid,
                    &bp,
                    geodata.as_deref_mut(),
                ) {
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
                if let Some(entry) = spawn_instance_from_blueprint_with_geodata(
                    npc_world,
                    hot_world,
                    aoi_grid,
                    &bp,
                    geodata.as_deref_mut(),
                ) {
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
            if let Some(entry) = spawn_instance_from_blueprint_with_geodata(
                npc_world,
                hot_world,
                aoi_grid,
                &bp,
                geodata.as_deref_mut(),
            ) {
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
    geodata: Option<&mut super::geodata::NativeGeodata>,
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
        geodata,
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
    if !state.npc_world.zaken_state.is_empty() {
        let zaken_night = is_zaken_night_at(state.epoch_now_ms());
        let zaken_ids: Vec<u32> = state.npc_world.zaken_state.keys().copied().collect();
        for zid in zaken_ids {
            if state
                .npc_world
                .zaken_state
                .get(&zid)
                .is_some_and(|s| s.is_night != zaken_night)
            {
                apply_zaken_day_night_state(state, zid, zaken_night, outbound);
            } else {
                enforce_zaken_lair_safety(state, zid, outbound);
            }
        }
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
            super::siege::unregister_siege_golem(state, npc_id);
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
        let random_group_opt = state.npc_world.random_spawn_respawn_by_seq.remove(&ev.seq);
        if let Some((group_idx, _old_cand)) = random_group_opt {
            let Some(max_npc) = state.npc_world.random_spawn_groups.get_mut(group_idx).map(|g| {
                g.living_plus_pending_total = g.living_plus_pending_total.saturating_sub(1);
                g.max_npc
            }) else {
                continue;
            };
            if state.npc_world.random_spawn_groups[group_idx].living_plus_pending_total >= max_npc {
                continue;
            }
            let Some(new_cand_idx) = roll_random_group_candidate(
                &state.npc_world.random_spawn_groups[group_idx],
                is_night,
                &mut state.npc_world.rng,
            ) else {
                continue;
            };
            let chosen_bp = Arc::clone(
                &state.npc_world.random_spawn_groups[group_idx].candidates[new_cand_idx].blueprint,
            );
            state.npc_world.aggro_spawn_at_ms = now_ms;
            let spawn_result = spawn_instance_from_blueprint_with_geodata(
                &mut state.npc_world,
                &mut state.hot_world,
                &mut state.aoi_grid,
                &chosen_bp,
                Some(&mut state.geodata),
            );
            if let Some((npc_id, x, y, _z)) = spawn_result {
                let group = &mut state.npc_world.random_spawn_groups[group_idx];
                group.living_by_cand[new_cand_idx] =
                    group.living_by_cand[new_cand_idx].saturating_add(1);
                group.living_plus_pending_total =
                    group.living_plus_pending_total.saturating_add(1);
                state
                    .npc_world
                    .random_spawn_member_by_npc
                    .insert(npc_id, (group_idx, new_cand_idx));
                state
                    .npc_world
                    .social_assist_spawn_at_ms
                    .insert(npc_id, now_ms);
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
            state.npc_world.aggro_spawn_at_ms = 0;
            continue;
        }
        let minion_leader_opt = state.npc_world.minion_respawn_leader_by_seq.remove(&ev.seq);
        if let Some(leader_id) = minion_leader_opt {
            if !state.npc_world.npcs.get(&leader_id).is_some_and(|n| !n.dead) {
                continue;
            }
        }
        if !spawn_period_active(ev.blueprint.period, is_night) {
            continue;
        }
        let bp = ev.blueprint;
        let boss_id = bp.template.self_id;
        // Guard against duplicate fixed-slot raid bosses if one is already alive.
        if minion_leader_opt.is_none() && bp.template.raid_boss {
            if let Some(coord) = bp.fixed_coord {
                let already_alive = state.npc_world.npcs.values().any(|n| {
                    !n.dead
                        && n.template.self_id == boss_id
                        && n.blueprint.as_ref().is_some_and(|existing| {
                            existing.period == bp.period
                                && existing.fixed_coord.is_some_and(|c| {
                                    c.loc_x == coord.loc_x
                                        && c.loc_y == coord.loc_y
                                        && c.loc_z == coord.loc_z
                                })
                        })
                });
                if already_alive {
                    continue;
                }
            }
        }
        // Re-sample territory spawn with loaded geodata when no fixed coordinate is configured.
        state.npc_world.aggro_spawn_at_ms = now_ms;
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
            if state.npc_world.suppressed_boss_spawns.remove(&boss_id)
                || (bp.template.raid_boss && minion_leader_opt.is_none())
                || l2_world_data::spawn::grand_boss_respawn_hours(boss_id).is_some()
            {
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
            let minions = spawn_minions_for_leader_with_geo(
                npc_id,
                boss_id,
                x,
                y,
                z,
                bp.period,
                &mut state.npc_world,
                &mut state.hot_world,
                &mut state.aoi_grid,
                Some(&mut state.geodata),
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
            if boss_id == l2_world_data::spawn::ZAKEN_SELF_ID {
                let zaken_night = is_night && is_zaken_night_at(state.epoch_now_ms());
                apply_zaken_day_night_state(state, npc_id, zaken_night, outbound);
            }
        }
        state.npc_world.aggro_spawn_at_ms = 0;
    }
}

const MAX_QUEST_SPAWNS_PER_OWNER_QUEST: usize = 8;
/// Cap on simultaneous public temporary ambush spawns per namespace tag (e.g. fishing monsters).
const MAX_PUBLIC_AMBUSH_SPAWNS: usize = 64;

/// Sentinel owner ID marking temporary event NPCs (such as Q234 raid boss chests)
/// that are visible to all nearby players and unaffected by single-player logout/abort cleanup.
pub(super) const PUBLIC_TEMP_SPAWN_OWNER: i64 = -1;

/// Spawns a temporary public event NPC (visible to all nearby players) with TTL `despawn_delay_ms`.
/// If a living public spawn for `(quest_id, template_id)` already exists, refreshes its TTL instead
/// of stacking duplicates.
#[allow(clippy::too_many_arguments)]
pub(super) fn spawn_public_temp_npc(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    quest_id: i32,
    template_id: u32,
    x: i32,
    y: i32,
    z: i32,
    despawn_delay_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> Option<u32> {
    if let Some((&existing_id, _)) = state.npc_world.quest_spawns.iter().find(|(nid, meta)| {
        meta.owner_char_id == PUBLIC_TEMP_SPAWN_OWNER
            && meta.quest_id == quest_id
            && meta.template_id == template_id
            && state.npc_world.npcs.get(*nid).is_some_and(|n| !n.dead)
    }) {
        if despawn_delay_ms > 0 {
            let now_ms = state.wall_clock.now_ms();
            let despawn_at_ms = now_ms.saturating_add(despawn_delay_ms);
            if let Some(meta) = state.npc_world.quest_spawns.get_mut(&existing_id) {
                meta.despawn_at_ms = despawn_at_ms;
            }
            state
                .npc_world
                .pending_quest_despawns
                .push(Reverse(ScheduledDecay {
                    at_ms: despawn_at_ms,
                    npc_id: existing_id,
                    retry_count: 0,
                }));
        }
        return Some(existing_id);
    }
    spawn_temp_npc_inner(
        world_data,
        state,
        PUBLIC_TEMP_SPAWN_OWNER,
        quest_id,
        template_id,
        x,
        y,
        z,
        despawn_delay_ms,
        outbound,
    )
}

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
    let alliance_chest = quest_id == l2_clan_core::alliance::QUEST_ID
        && l2_clan_core::clan_rules_ext::alliance_is_chest(f64::from(template_id));
    let limit = if alliance_chest {
        l2_clan_core::clan_rules_ext::ALLIANCE_CHEST_LOCS.len()
    } else {
        MAX_QUEST_SPAWNS_PER_OWNER_QUEST
    };
    if existing_count >= limit {
        return None;
    }
    spawn_temp_npc_inner(
        world_data,
        state,
        owner_char_id,
        quest_id,
        template_id,
        x,
        y,
        z,
        despawn_delay_ms,
        outbound,
    )
}

/// Sentinel `quest_id` tag stored in `quest_spawns` for temporary NPCs summoned
/// by `i_summon_npc` skills (`2003`, `2004`, `2137`, `2138`).
const SKILL_SUMMON_NPC_TAG: i32 = -1;

/// Returns whether `owner_id` may spawn `count` instances of `template_id`
/// via `i_summon_npc` without exceeding per-player or global caps.
pub(super) fn can_spawn_summoned_skill_npc(
    world_data: &LoadedWorldData,
    state: &WorldState,
    owner_id: u32,
    template_id: u32,
    count: u32,
) -> bool {
    if count == 0 || !world_data.npc_templates.contains_key(&template_id) {
        return false;
    }
    let want = count.min(l2_skills_core::lifecycle::MAX_SUMMON_NPC_COUNT) as usize;
    let global_active = state
        .npc_world
        .skill_summon_owner
        .keys()
        .filter(|nid| state.npc_world.npcs.contains_key(nid))
        .count();
    let owner_active = state
        .npc_world
        .skill_summon_owner
        .iter()
        .filter(|&(nid, &oid)| oid == owner_id && state.npc_world.npcs.contains_key(nid))
        .count();
    global_active.saturating_add(want) <= l2_skills_core::lifecycle::MAX_SUMMON_NPCS_GLOBAL
        && owner_active.saturating_add(want) <= l2_skills_core::lifecycle::MAX_SUMMON_NPCS_PER_PLAYER
}

/// Spawns `count` temporary public NPC instances from `i_summon_npc` at `(x, y, z)`,
/// clamped per cast to `MAX_SUMMON_NPC_COUNT` and bounded by per-player and global caps.
#[allow(clippy::too_many_arguments)]
pub(super) fn spawn_summoned_skill_npc(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    owner_id: u32,
    template_id: u32,
    count: u32,
    x: i32,
    y: i32,
    z: i32,
    despawn_delay_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> Vec<u32> {
    let clamped = count.min(l2_skills_core::lifecycle::MAX_SUMMON_NPC_COUNT) as usize;
    let mut spawned = Vec::with_capacity(clamped);
    for _ in 0..clamped {
        if !can_spawn_summoned_skill_npc(world_data, state, owner_id, template_id, 1) {
            break;
        }
        if let Some(npc_id) = spawn_temp_npc_inner(
            world_data,
            state,
            PUBLIC_TEMP_SPAWN_OWNER,
            SKILL_SUMMON_NPC_TAG,
            template_id,
            x,
            y,
            z,
            despawn_delay_ms,
            outbound,
        ) {
            state.npc_world.skill_summon_owner.insert(npc_id, owner_id);
            spawned.push(npc_id);
        } else {
            break;
        }
    }
    spawned
}

/// Spawns a fresh public temporary ambush NPC (visible to all nearby players and
/// party members via [`PUBLIC_TEMP_SPAWN_OWNER`]) without deduplicating concurrent
/// spawns of the same template, bounded by [`MAX_PUBLIC_AMBUSH_SPAWNS`].
#[allow(clippy::too_many_arguments)]
pub(super) fn spawn_public_ambush_npc(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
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
        .filter(|meta| meta.owner_char_id == PUBLIC_TEMP_SPAWN_OWNER && meta.quest_id == quest_id)
        .count();
    if existing_count >= MAX_PUBLIC_AMBUSH_SPAWNS {
        return None;
    }
    spawn_temp_npc_inner(
        world_data,
        state,
        PUBLIC_TEMP_SPAWN_OWNER,
        quest_id,
        template_id,
        x,
        y,
        z,
        despawn_delay_ms,
        outbound,
    )
}

#[allow(clippy::too_many_arguments)]
fn spawn_temp_npc_inner(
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
    let base_tmpl = world_data.npc_templates.get(&template_id)?;
    let tmpl = normalize_castle_default_teleporter(base_tmpl);
    let npc_id = state.npc_world.next_npc_id;
    state.npc_world.next_npc_id = state.npc_world.next_npc_id.wrapping_add(1).max(INITIAL_NPC_OBJECT_ID);
    let alliance_chest = quest_id == l2_clan_core::alliance::QUEST_ID
        && l2_clan_core::clan_rules_ext::alliance_is_chest(f64::from(template_id));
    let max_hp = if alliance_chest { 1.0 } else { tmpl.effective_max_hp().max(1.0) };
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
            template: Arc::clone(&tmpl),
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
        false,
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
    let Some((self_id, mut home_x, mut home_y, mut home_z, head, max_hp, max_mp)) = state
        .npc_world
        .npcs
        .get(&boss_id)
        .filter(|n| !n.dead)
        .map(|n| {
            (
                n.template.self_id,
                n.home_x,
                n.home_y,
                n.home_z,
                n.head,
                n.template.effective_max_hp().max(1.0) as f32,
                n.template.max_mp.max(0.0) as f32,
            )
        })
    else {
        return;
    };
    if self_id == l2_world_data::spawn::ZAKEN_SELF_ID
        && !is_inside_zaken_lair(home_x as f32, home_y as f32, home_z as f32)
    {
        (home_x, home_y, home_z) = ZAKEN_DEFAULT_SPAWN;
        if let Some(n) = state.npc_world.npcs.get_mut(&boss_id) {
            n.home_x = home_x;
            n.home_y = home_y;
            n.home_z = home_z;
        }
    }
    let reset_one = |state: &mut WorldState, id: u32, x: i32, y: i32, z: i32, h: i32, mhp: f32, mmp: f32, outbound: &mut Vec<OutboundCmd>| {
        teleport_npc_to(state, id, x, y, z, h, outbound);
        let _ = state.hot_world.set_vitals(id, mhp, mhp, mmp, mmp, 0.0, 0.0);
        if let Some(snap) = state.hot_world.get_entity(id) {
            let _ = state.hot_world.set_flags(id, snap.flags & !FLAG_COMBAT);
        }
        state.npc_world.npc_hate.remove(&id);
        // A full leash reset ends the encounter for damage ownership too.
        #[cfg(feature = "bots")]
        state.npc_world.hunt_claims.remove(id);
        state.npc_world.npc_damage_contrib.remove(&id);
        state.npc_world.npc_pet_damage.remove(&id);
        state.npc_world.drop_attacker_levels.remove(&id);
        state.npc_world.overhit_context.remove(&id);
        state.npc_world.npc_effects.remove(&id);
        state.npc_world.npc_last_debuff_at_ms.remove(&id);
        state.npc_world.npc_pathfind_fails.remove(&id);
        state.npc_world.npc_next_randomize_hate_ms.remove(&id);
        state.npc_world.npc_next_minion_timer_ms.remove(&id);
        state.npc_world.npc_sight_history.remove(&id);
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
    let minions = spawn_minions_for_leader_with_geo(
        npc_id,
        template_id,
        sx,
        sy,
        sz,
        SpawnPeriod::Always,
        &mut state.npc_world,
        &mut state.hot_world,
        &mut state.aoi_grid,
        Some(&mut state.geodata),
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
    if template_id == l2_world_data::spawn::ZAKEN_SELF_ID {
        let zaken_night = is_zaken_night_at(state.epoch_now_ms());
        apply_zaken_day_night_state(state, npc_id, zaken_night, outbound);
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
        || (npc.blueprint.is_none() && snap.flags & l2_hot_world_core::FLAG_SIEGE_GUARD == 0)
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

    #[test]
    fn real_datapack_spawns_all_npcs_including_talking_island_gremlins() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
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
        assert_eq!(world_data.zones.peace_zones.len(), 107);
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
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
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
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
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
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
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

        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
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

        // TON14/L2Solo#215: 656 Lesser Giant Scout deduplicated (110 -> 55); C4 territory spawns keep all 3 catacombs populated.
        const CATACOMB_BOXES: &[(&str, i32, i32, i32, i32, i32, i32, u32)] = &[
            ("CatacombOfTheHeretic", 42_673, 54_406, 143_218, 154_961, -5_907, -4_875, 244),
            ("CatacombOfTheApostate", 77_378, 89_074, 77_663, 89_393, -5_651, -4_628, 252),
            ("CatacombOfTheForbiddenPath", 113_630, 125_278, 83_809, 89_892, -7_067, -6_044, 124),
        ];
        let mut scout_656_total = 0u32;
        let mut catacomb_counts = [0u32; 3];
        for area in &wd.npc_spawns {
            let bounds_center = (!area.bounds.is_empty()).then(|| {
                let n = area.bounds.len() as i64;
                let sx: i64 = area.bounds.iter().map(|b| i64::from(b.loc_x)).sum();
                let sy: i64 = area.bounds.iter().map(|b| i64::from(b.loc_y)).sum();
                let mz = area.bounds[0].min_z;
                ((sx / n) as i32, (sy / n) as i32, mz)
            });
            for s in &area.spawns {
                let real = if s.coords.is_empty() { s.total } else { s.coords.len() as u32 };
                if s.self_id == 656 {
                    scout_656_total += real;
                }
                for (idx, &(_, x0, x1, y0, y1, z0, z1, _)) in CATACOMB_BOXES.iter().enumerate() {
                    if s.coords.is_empty() {
                        if let Some((cx, cy, cz)) = bounds_center
                            && cx >= x0 && cx <= x1 && cy >= y0 && cy <= y1 && cz >= z0 && cz <= z1
                        {
                            catacomb_counts[idx] += s.total;
                        }
                    } else {
                        for c in &s.coords {
                            if c.loc_x >= x0 && c.loc_x <= x1 && c.loc_y >= y0 && c.loc_y <= y1 && c.loc_z >= z0 && c.loc_z <= z1 {
                                catacomb_counts[idx] += 1;
                            }
                        }
                    }
                }
            }
        }
        assert_eq!(scout_656_total, 55, "656 Lesser Giant Scout must be deduplicated to 55");
        for (idx, &(name, .., min_expected)) in CATACOMB_BOXES.iter().enumerate() {
            assert!(
                catacomb_counts[idx] >= min_expected,
                "{name} must stay populated (got {}, expected >= {min_expected})",
                catacomb_counts[idx]
            );
        }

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

        // Dynamic world extra spawns (219 blueprints) stay inactive at boot and
        // deduplicate cleanly across repeated trigger invocations.
        assert_eq!(
            st.npc_world.dynamic_extra_blueprints.values().map(Vec::len).sum::<usize>(),
            219
        );
        assert!(st.npc_world.active_dynamic_extra_npcs.is_empty());
        let trigger = "agit_defend_warfare_start(34)";
        let first_dyn = spawn_dynamic_extra_by_trigger(
            &wd,
            trigger,
            &mut st.npc_world,
            &mut st.hot_world,
            &mut st.aoi_grid,
        );
        assert!(first_dyn > 0, "expected dynamic spawns for {trigger}");
        let second_dyn = spawn_dynamic_extra_by_trigger(
            &wd,
            trigger,
            &mut st.npc_world,
            &mut st.hot_world,
            &mut st.aoi_grid,
        );
        assert_eq!(second_dyn, 0, "repeated trigger must deduplicate against live spawns");
        let removed_dyn = despawn_dynamic_extra_by_trigger(
            trigger,
            &mut st.npc_world,
            &mut st.hot_world,
            &mut st.aoi_grid,
        );
        assert_eq!(removed_dyn, first_dyn);
        assert!(st.npc_world.active_dynamic_extra_npcs.is_empty());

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
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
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

    #[test]
    fn night_raid_boss_10328_respects_pending_respawn_across_day_night_flips() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let real_data = LoadedWorldData::load_from_dir(&data_dir).expect("load data");
        let real_area = real_data
            .npc_spawns
            .iter()
            .find(|a| a.spawns.iter().any(|s| s.self_id == 10328))
            .expect("10328 spawn area");
        let real_def = real_area
            .spawns
            .iter()
            .find(|s| s.self_id == 10328)
            .expect("10328 spawn def")
            .clone();
        assert_eq!(real_def.period, SpawnPeriod::Night);
        assert_eq!(real_def.total, 1);
        assert_eq!(real_def.respawn_sec, 10800);
        assert_eq!(real_def.bias_sec, 3600);
        let tmpl = Arc::clone(real_data.npc_templates.get(&10328).expect("10328 template"));
        assert!(tmpl.raid_boss);

        let mut world_data = LoadedWorldData::minimal_builtin();
        world_data.npc_templates.insert(10328, Arc::clone(&tmpl));
        world_data.npc_spawns = vec![crate::data_loader::NpcSpawnArea {
            self_id: real_area.self_id.clone(),
            bounds: real_area.bounds.clone(),
            spawns: vec![real_def],
        }];

        let t0 = 1_000_000u64;
        let t_kill = t0 + 50 * 60_000;
        let t_respawn = t0 + 4 * 3_600_000 + 10 * 60_000;
        let mut state = WorldState {
            sim: WorldSim::default(),
            sessions: HashMap::new(),
            char_to_conn: HashMap::new(),
            hot_world: HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            npc_world: NpcWorld::new(t0),
            ground_items: GroundItemWorld::new(),
            geodata: geodata::NativeGeodata::new(std::path::PathBuf::new()),
            arena_duel: None,
            clock: MultiRateClock::new(t0),
            wall_clock: WallClock::new(),
            tick_count: 0,
            last_committed_pos: HashMap::new(),
            last_checkpoint_ms: t0,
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
        let count_10328 = |st: &WorldState| {
            st.npc_world
                .npcs
                .values()
                .filter(|n| !n.dead && n.template.self_id == 10328)
                .count()
        };

        // Positive control: unkilled 10328 spawns on Night 1, despawns at Dawn, respawns at Dusk.
        sync_day_night_spawns(&world_data, &mut state, true, 3200.0, true, &mut out);
        assert_eq!(count_10328(&state), 1);
        sync_day_night_spawns(&world_data, &mut state, false, 3200.0, true, &mut out);
        assert_eq!(count_10328(&state), 0);
        sync_day_night_spawns(&world_data, &mut state, true, 3200.0, true, &mut out);
        assert_eq!(count_10328(&state), 1);

        // Kill 10328 at t = 0:50 with pending respawn at t = 4:10 (Night 2).
        let boss_oid = state
            .npc_world
            .npcs
            .values()
            .find(|n| n.template.self_id == 10328)
            .unwrap()
            .id;
        let boss_bp = Arc::clone(
            state
                .npc_world
                .npcs
                .get(&boss_oid)
                .unwrap()
                .blueprint
                .as_ref()
                .unwrap(),
        );
        state.npc_world.remove_npc_runtime_state(boss_oid);
        let _ = state.hot_world.remove_entity(boss_oid);
        state.aoi_grid.remove(boss_oid);
        state.npc_world.schedule_respawn_at(Arc::clone(&boss_bp), t_respawn);
        assert_eq!(count_10328(&state), 0);
        assert_eq!(state.npc_world.pending_respawns.len(), 1);
        let _ = t_kill;

        // Dawn at t = 1:00 must keep pending_respawns intact.
        sync_day_night_spawns(&world_data, &mut state, false, 3200.0, true, &mut out);
        assert_eq!(state.npc_world.pending_respawns.len(), 1);
        assert_eq!(count_10328(&state), 0);

        // Dusk at t = 4:00 must NOT spawn 10328 early while respawn cooldown is pending.
        sync_day_night_spawns(&world_data, &mut state, true, 3200.0, true, &mut out);
        assert_eq!(count_10328(&state), 0, "10328 must not spawn early at dusk while on cooldown");
        assert_eq!(state.npc_world.pending_respawns.len(), 1);

        // Before 4:10: still 0. At 4:10: exactly 1.
        tick_npc_lifecycle(&mut state, t_respawn - 60_000, 3200.0, true, &mut out);
        assert_eq!(count_10328(&state), 0);
        tick_npc_lifecycle(&mut state, t_respawn, 3200.0, true, &mut out);
        assert_eq!(count_10328(&state), 1, "10328 must spawn once at cooldown expiry");

        // Duplicate guard: stale extra pending respawn must not spawn a second 10328.
        state.npc_world.schedule_respawn_at(boss_bp, t_respawn + 60_000);
        tick_npc_lifecycle(&mut state, t_respawn + 60_000, 3200.0, true, &mut out);
        assert_eq!(count_10328(&state), 1, "duplicate fixed-slot night raid boss must be skipped");
    }

    #[test]
    fn fod_multi_area_territory_day_night_transitions_preserve_exact_totals() {
        let data_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = LoadedWorldData::load_from_dir(&data_dir).expect("load real data");
        let t0 = 1_700_000_000_000_u64;
        let mut state = WorldState {
            sim: WorldSim::default(),
            sessions: HashMap::new(),
            char_to_conn: HashMap::new(),
            hot_world: HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            npc_world: NpcWorld::new(t0),
            ground_items: GroundItemWorld::new(),
            geodata: geodata::NativeGeodata::new(std::path::PathBuf::new()),
            arena_duel: None,
            clock: MultiRateClock::new(t0),
            wall_clock: WallClock::new(),
            tick_count: 0,
            last_committed_pos: HashMap::new(),
            last_checkpoint_ms: t0,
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
        let count_alive = |st: &WorldState, self_id: u32| {
            st.npc_world
                .npcs
                .values()
                .filter(|n| !n.dead && n.template.self_id == self_id)
                .count()
        };
        let assert_day = |st: &WorldState, label: &str| {
            for &(id, want) in &[
                (1548_u32, 7_usize),
                (1553, 6),
                (1554, 8),
                (1558, 11),
                (1575, 20),
                (1584, 10),
            ] {
                assert_eq!(count_alive(st, id), want, "{label}: npc {id} day count");
            }
        };
        let assert_night = |st: &WorldState, label: &str| {
            assert_eq!(count_alive(st, 1548), 10, "{label}: npc 1548 night count");
            for id in [1553_u32, 1554, 1558, 1575, 1584] {
                assert_eq!(count_alive(st, id), 0, "{label}: npc {id} must be despawned at night");
            }
        };

        // Boot (Day) -> Night -> Day -> Night.
        spawn_initial_npcs_for_period(
            &world_data,
            &mut state.npc_world,
            &mut state.hot_world,
            &mut state.aoi_grid,
            false,
        );
        assert_day(&state, "boot day");

        let mut out = Vec::new();
        assert!(sync_day_night_spawns(&world_data, &mut state, true, 3200.0, true, &mut out));
        assert_night(&state, "night 1");
        assert!(!sync_day_night_spawns(&world_data, &mut state, true, 3200.0, true, &mut out));
        assert_night(&state, "night 1 idempotent");

        assert!(sync_day_night_spawns(&world_data, &mut state, false, 3200.0, true, &mut out));
        assert_day(&state, "day 2");

        assert!(sync_day_night_spawns(&world_data, &mut state, true, 3200.0, true, &mut out));
        assert_night(&state, "night 2");

        // Kill one night 1548 and schedule its pending respawn across Day -> Night.
        let killed_id = state
            .npc_world
            .npcs
            .values()
            .find(|n| !n.dead && n.template.self_id == 1548)
            .unwrap()
            .id;
        let killed_bp = Arc::clone(
            state
                .npc_world
                .npcs
                .get(&killed_id)
                .unwrap()
                .blueprint
                .as_ref()
                .unwrap(),
        );
        state.npc_world.remove_npc_runtime_state(killed_id);
        let _ = state.hot_world.remove_entity(killed_id);
        state.aoi_grid.remove(killed_id);
        state.npc_world.schedule_respawn_at(killed_bp, t0 + 300_000);

        assert!(sync_day_night_spawns(&world_data, &mut state, false, 3200.0, true, &mut out));
        assert_day(&state, "day 3 with pending night 1548");
        assert!(sync_day_night_spawns(&world_data, &mut state, true, 3200.0, true, &mut out));
        assert_eq!(
            count_alive(&state, 1548),
            9,
            "pending night 1548 must suppress only its own territory slot at dusk"
        );
    }

    #[test]
    fn spawn_aggro_grace_samples_discrete_3_to_7s() {
        let mut hostile_tmpl = NpcTemplate {
            self_id: 999_002,
            display_id: None,
            kind: "Monster".to_string(),
            name: "Grace Probe".to_string(),
            title: String::new(),
            level: 10,
            hostile: true,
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
            rev_hp: 2.0,
            rev_mp: 1.0,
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
            passive_abnormal_mods: Default::default(),
        };
        let spawn_at_ms = 5_000_u64;
        let bp_hostile = Arc::new(SpawnBlueprint {
            template: Arc::new(hostile_tmpl.clone()),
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
            aggro_radius: 500.0,
            clan_name: Arc::from(""),
            help_radius: 0.0,
            has_spoils: false,
        });
        hostile_tmpl.kind = "Citizen".to_string();
        hostile_tmpl.hostile = false;
        let bp_non_attackable = Arc::new(SpawnBlueprint {
            template: Arc::new(hostile_tmpl),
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

        let mut npc_world = NpcWorld::new(42);
        npc_world.aggro_spawn_at_ms = spawn_at_ms;
        let mut hot_world = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut aoi_grid = SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();

        let (non_atk_id, _, _, _) =
            spawn_instance_from_blueprint(&mut npc_world, &mut hot_world, &mut aoi_grid, &bp_non_attackable)
                .expect("spawn non-attackable");
        assert_eq!(
            hot_world.aggro_eligible_at_ms(non_atk_id),
            Some(0),
            "non-attackable NPC must not arm spawn aggro grace"
        );

        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..64 {
            let (npc_id, _, _, _) =
                spawn_instance_from_blueprint(&mut npc_world, &mut hot_world, &mut aoi_grid, &bp_hostile)
                    .expect("spawn hostile");
            let elig = hot_world
                .aggro_eligible_at_ms(npc_id)
                .expect("aggro_eligible_at_ms");
            let delay = elig - spawn_at_ms;
            assert!(
                (3_000..=7_000).contains(&delay) && delay % 1_000 == 0,
                "spawn grace delay {delay} outside discrete {{3000..=7000}}"
            );
            seen.insert(delay);
        }
        assert_eq!(
            seen.into_iter().collect::<Vec<_>>(),
            vec![3_000, 4_000, 5_000, 6_000, 7_000],
            "all 5 discrete 1s buckets should be sampled across 64 spawns"
        );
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
        passive_abnormal_mods: Default::default(),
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

#[cfg(test)]
mod random_spawn_tests {
    use super::*;
    use crate::data_loader::{NpcSpawnDef, RandomSpawnGroupDef};

    fn dummy_template(self_id: u32, name: &str, kind: &str, hostile: bool) -> Arc<NpcTemplate> {
        Arc::new(NpcTemplate {
            self_id,
            display_id: None,
            kind: kind.to_string(),
            name: name.to_string(),
            title: String::new(),
            level: 21,
            hostile,
            raid_boss: false,
            base_str: 40,
            base_dex: 30,
            base_con: 43,
            base_int: 21,
            base_wit: 20,
            base_men: 10,
            p_atk: 50.0,
            p_atk_rnd: 10.0,
            p_def: 100.0,
            m_atk: 50.0,
            m_def: 100.0,
            accur: 4.75,
            evasion: 0.0,
            crit: 40.0,
            atk_spd: 253,
            cast_spd: 253,
            atk_radius: 40,
            walk_spd: 50,
            run_spd: 120,
            max_hp: 500.0,
            max_mp: 200.0,
            rev_hp: 2.5,
            rev_mp: 1.5,
            corpse_time_ms: 7000,
            radius: 10.0,
            size: 20.0,
            weapon: 0,
            shield: 0,
            armor: 0,
            reuse_time: 0,
            exp: 100.0,
            sp: 10,
            strong_type_max_hp_mul: 1.0,
            strong_type_skill_ids: Vec::new(),
            race: String::new(),
            undead: false,
            passive_damage_modifiers: l2_hot_combat_core::DamageModifierStats::default(),
            passive_abnormal_mods: l2_hot_combat_core::AbnormalResistMods::default(),
        })
    }

    fn make_group_world(max_npc: u32, box_total: u32, mimic_total: u32) -> LoadedWorldData {
        let mut wd = LoadedWorldData::minimal_builtin();
        wd.npc_templates.insert(13100, dummy_template(13100, "Treasure Box", "Monster", false));
        wd.npc_templates.insert(1801, dummy_template(1801, "Treasure Chest", "Monster", false));
        wd.random_spawn_chests.push(RandomSpawnGroupDef {
            self_id: "random_spawn:test_marker".to_string(),
            maximum_npc: max_npc,
            bounds: vec![
                NpcTerritoryBound { loc_x: 0, loc_y: 0, min_z: -100, max_z: 100 },
                NpcTerritoryBound { loc_x: 500, loc_y: 0, min_z: -100, max_z: 100 },
                NpcTerritoryBound { loc_x: 500, loc_y: 500, min_z: -100, max_z: 100 },
                NpcTerritoryBound { loc_x: 0, loc_y: 500, min_z: -100, max_z: 100 },
            ],
            candidates: vec![
                NpcSpawnDef {
                    self_id: 13100,
                    name: "Treasure Box".to_string(),
                    coords: vec![],
                    total: box_total,
                    respawn_sec: 60,
                    bias_sec: 0,
                    period: SpawnPeriod::Always,
                },
                NpcSpawnDef {
                    self_id: 1801,
                    name: "Treasure Chest".to_string(),
                    coords: vec![],
                    total: mimic_total,
                    respawn_sec: 60,
                    bias_sec: 0,
                    period: SpawnPeriod::Always,
                },
            ],
        });
        wd
    }

    fn make_state(seed: u64) -> WorldState {
        let hot_world =
            HotWorldEngine::new(l2_hot_world_core::DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let aoi_grid =
            SpatialGrid2D::new(l2_hot_world_core::DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let wall_clock = WallClock::new();
        WorldState {
            sim: WorldSim::default(),
            sessions: HashMap::new(),
            char_to_conn: HashMap::new(),
            hot_world,
            aoi_grid,
            npc_world: NpcWorld::new(seed),
            ground_items: GroundItemWorld::new(),
            geodata: super::super::geodata::NativeGeodata::new(std::path::PathBuf::new()),
            arena_duel: None,
            clock: MultiRateClock::new(1_000_000),
            wall_clock,
            tick_count: 0,
            last_committed_pos: HashMap::new(),
            last_checkpoint_ms: 1_000_000,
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
        }
    }

    #[test]
    fn random_spawn_chest_and_mimic_never_coexist_and_reroll_on_respawn() {
        let wd = make_group_world(1, 1, 1);
        let mut state = make_state(42);
        let spawned = spawn_initial_npcs_for_period(
            &wd,
            &mut state.npc_world,
            &mut state.hot_world,
            &mut state.aoi_grid,
            false,
        );
        assert_eq!(spawned, 1, "max_npc=1 must spawn strictly 1 instance (never both)");
        assert_eq!(state.npc_world.npcs.len(), 1);
        assert_eq!(state.npc_world.random_spawn_groups[0].living_plus_pending_total, 1);

        let mut seen_box = false;
        let mut seen_mimic = false;
        let mut outbound = Vec::new();
        let mut now_ms = 1_000_000u64;

        for _ in 0..40 {
            let live: Vec<(u32, u32)> = state
                .npc_world
                .npcs
                .values()
                .filter(|n| !n.dead)
                .map(|n| (n.id, n.template.self_id))
                .collect();
            assert_eq!(live.len(), 1, "box and mimic must never coexist at max_npc=1");
            let (oid, tid) = live[0];
            if tid == 13100 {
                seen_box = true;
            } else if tid == 1801 {
                seen_mimic = true;
            } else {
                panic!("unexpected template id {tid}");
            }

            let bp = Arc::clone(state.npc_world.npcs[&oid].blueprint.as_ref().unwrap());
            state.npc_world.npcs.get_mut(&oid).unwrap().dead = true;
            state.npc_world.push_scheduled_respawn(Some(oid), bp, now_ms + 60_000);
            state.npc_world.remove_npc_runtime_state(oid);
            state.hot_world.remove_entity(oid);
            state.aoi_grid.remove(oid);

            // Slot remains reserved during pending respawn; no extra entity exists.
            assert_eq!(state.npc_world.random_spawn_groups[0].living_plus_pending_total, 1);
            assert_eq!(state.npc_world.random_spawn_groups[0].living_by_cand, vec![0, 0]);
            assert!(state.npc_world.npcs.is_empty());

            now_ms += 60_000;
            tick_npc_lifecycle(&mut state, now_ms, 2000.0, false, &mut outbound);
        }
        assert!(seen_box && seen_mimic, "respawns must re-roll both Box (13100) and Mimic (1801)");
    }

    #[test]
    fn random_spawn_respects_max_npc_and_candidate_totals_and_despawn_releases_slot() {
        let wd = make_group_world(2, 1, 2);
        let mut state = make_state(7);
        let spawned = spawn_initial_npcs_for_period(
            &wd,
            &mut state.npc_world,
            &mut state.hot_world,
            &mut state.aoi_grid,
            false,
        );
        assert_eq!(spawned, 2);
        let g = &state.npc_world.random_spawn_groups[0];
        assert_eq!(g.living_plus_pending_total, 2);
        assert!(g.living_by_cand[0] <= 1, "box candidate cap must hold");
        assert!(g.living_by_cand[1] <= 2, "mimic candidate cap must hold");

        let one_oid = *state.npc_world.npcs.keys().next().unwrap();
        state.npc_world.remove_npc_runtime_state(one_oid);
        state.hot_world.remove_entity(one_oid);
        state.aoi_grid.remove(one_oid);
        assert_eq!(state.npc_world.random_spawn_groups[0].living_plus_pending_total, 1);
        assert_eq!(
            state.npc_world.random_spawn_groups[0]
                .living_by_cand
                .iter()
                .sum::<u32>(),
            1
        );
    }

    #[test]
    fn spawn_dynamic_extra_dedups_empty_coords_and_boundary_coords() {
        let mut wd = LoadedWorldData::minimal_builtin();
        let tmpl = Arc::new(NpcTemplate {
            self_id: 99_901,
            display_id: None,
            kind: "Monster".to_string(),
            name: "Dyn Test Guard".to_string(),
            title: String::new(),
            level: 50,
            hostile: false,
            raid_boss: false,
            base_str: 40,
            base_dex: 30,
            base_con: 43,
            base_int: 21,
            base_wit: 20,
            base_men: 10,
            p_atk: 100.0,
            p_atk_rnd: 10.0,
            p_def: 100.0,
            m_atk: 50.0,
            m_def: 50.0,
            accur: 4.75,
            evasion: 0.0,
            crit: 40.0,
            atk_spd: 253,
            cast_spd: 333,
            atk_radius: 40,
            walk_spd: 50,
            run_spd: 120,
            max_hp: 1000.0,
            max_mp: 500.0,
            rev_hp: 5.0,
            rev_mp: 2.0,
            corpse_time_ms: 7000,
            radius: 10.0,
            size: 20.0,
            weapon: 0,
            shield: 0,
            armor: 0,
            reuse_time: 0,
            exp: 0.0,
            sp: 0,
            strong_type_max_hp_mul: 1.0,
            strong_type_skill_ids: Vec::new(),
            passive_damage_modifiers: l2_hot_combat_core::DamageModifierStats::default(),
            passive_abnormal_mods: l2_hot_combat_core::AbnormalResistMods::default(),
            race: String::new(),
            undead: false,
        });
        wd.npc_templates.insert(99_901, tmpl);
        let bounds = vec![
            crate::data_loader::NpcTerritoryBound { loc_x: 0, loc_y: 0, min_z: -500, max_z: 500 },
            crate::data_loader::NpcTerritoryBound { loc_x: 200, loc_y: 0, min_z: -500, max_z: 500 },
            crate::data_loader::NpcTerritoryBound { loc_x: 200, loc_y: 200, min_z: -500, max_z: 500 },
            crate::data_loader::NpcTerritoryBound { loc_x: 0, loc_y: 200, min_z: -500, max_z: 500 },
        ];
        let trigger = "test_dyn_dedup";
        let fixed_area = crate::data_loader::NpcSpawnArea {
            self_id: "dyn_fixed".to_string(),
            bounds: Vec::new(),
            spawns: vec![crate::data_loader::NpcSpawnDef {
                self_id: 99_901,
                name: "Dyn Test Guard".to_string(),
                // (99,100) and (100,100) straddle the old >>1 bucket boundary (1u apart -> dedup);
                // (103,100) is 4u from (99,100) -> kept (positive control).
                coords: vec![
                    crate::data_loader::NpcSpawnCoord { loc_x: 99, loc_y: 100, loc_z: -100, head: 0 },
                    crate::data_loader::NpcSpawnCoord { loc_x: 100, loc_y: 100, loc_z: -100, head: 0 },
                    crate::data_loader::NpcSpawnCoord { loc_x: 103, loc_y: 100, loc_z: -100, head: 0 },
                ],
                total: 3,
                respawn_sec: 60,
                bias_sec: 0,
                period: SpawnPeriod::Always,
            }],
        };
        let empty_area = crate::data_loader::NpcSpawnArea {
            self_id: "dyn_empty".to_string(),
            bounds,
            spawns: vec![crate::data_loader::NpcSpawnDef {
                self_id: 99_901,
                name: "Dyn Test Guard".to_string(),
                coords: Vec::new(),
                total: 2,
                respawn_sec: 60,
                bias_sec: 0,
                period: SpawnPeriod::Always,
            }],
        };
        wd.dynamic_world_extra_spawns = vec![fixed_area, empty_area];
        wd.dynamic_world_extra_triggers.insert("dyn_fixed".to_string(), trigger.to_string());
        wd.dynamic_world_extra_triggers.insert("dyn_empty".to_string(), trigger.to_string());

        let mut nw = NpcWorld::new(11);
        let mut hot = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut grid = SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        hydrate_dynamic_extra_blueprints(
            &wd.dynamic_world_extra_spawns,
            &wd.dynamic_world_extra_triggers,
            &mut nw,
        );

        let first = spawn_dynamic_extra_by_trigger(&wd, trigger, &mut nw, &mut hot, &mut grid);
        assert_eq!(first, 4, "2 deduped fixed coords + 2 empty-coords area spawns");
        let second = spawn_dynamic_extra_by_trigger(&wd, trigger, &mut nw, &mut hot, &mut grid);
        assert_eq!(second, 0, "repeat trigger must spawn 0 for both fixed and empty-coords slots");
        let removed = despawn_dynamic_extra_by_trigger(trigger, &mut nw, &mut hot, &mut grid);
        assert_eq!(removed, 4);
        let third = spawn_dynamic_extra_by_trigger(&wd, trigger, &mut nw, &mut hot, &mut grid);
        assert_eq!(third, 4, "re-trigger after despawn must cleanly respawn all 4");
    }

    #[test]
    fn castle_default_teleporters_spawn_as_non_attackable_citizen() {
        let data_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let wd = LoadedWorldData::load_from_dir(&data_dir).expect("load world data");
        let mut nw = NpcWorld::new(7);
        let mut hot = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut grid = SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let bounds: Arc<[NpcTerritoryBound]> = Arc::from(Vec::new());

        for self_id in 12325..=12341_u32 {
            let base = wd
                .npc_templates
                .get(&self_id)
                .unwrap_or_else(|| panic!("missing teleporter template {self_id}"))
                .as_ref()
                .clone();
            assert_eq!(base.kind, "Monster", "canonical template {self_id} should be Monster");
            assert!(!base.hostile, "canonical template {self_id} should be non-hostile");

            let mut hostile_variant = base.clone();
            hostile_variant.hostile = true;
            for (label, tmpl) in [("canonical", base), ("hostile", hostile_variant)] {
                let bp = Arc::new(SpawnBlueprint {
                    template: Arc::new(tmpl),
                    fixed_coord: Some(crate::data_loader::NpcSpawnCoord {
                        loc_x: -18968,
                        loc_y: 112081,
                        loc_z: -2724,
                        head: 16384,
                    }),
                    bounds: Arc::clone(&bounds),
                    respawn_sec: 10800,
                    bias_sec: 0,
                    period: SpawnPeriod::Always,
                    aggro_radius: 500.0,
                    clan_name: Arc::from(""),
                    help_radius: 0.0,
                    has_spoils: false,
                });
                let (oid, _, _, _) =
                    spawn_instance_from_blueprint(&mut nw, &mut hot, &mut grid, &bp)
                        .expect("teleporter must spawn");
                let npc = nw.npcs.get(&oid).expect("spawned teleporter instance");
                assert_eq!(npc.template.kind, "Citizen", "{self_id} ({label}) must clone to Citizen");
                assert!(!npc.template.hostile, "{self_id} ({label}) must be non-hostile");
                assert!(!npc.template.is_attackable(), "{self_id} ({label}) must not be attackable");
                let snap = hot.get_entity(oid).expect("hot entity");
                assert_eq!(snap.flags & FLAG_HOSTILE, 0, "{self_id} ({label}) must not carry FLAG_HOSTILE");
                assert_eq!(snap.aggro_radius, 0.0, "{self_id} ({label}) must have zero aggro radius");
            }
        }

        // Negative control: hostile Monster template stays attackable and hostile.
        let mut control_tmpl = wd
            .npc_templates
            .get(&5198)
            .expect("control Gremlin template")
            .as_ref()
            .clone();
        control_tmpl.kind = "Monster".to_string();
        control_tmpl.hostile = true;
        let control_bp = Arc::new(SpawnBlueprint {
            template: Arc::new(control_tmpl),
            fixed_coord: Some(crate::data_loader::NpcSpawnCoord {
                loc_x: -18968,
                loc_y: 112081,
                loc_z: -2724,
                head: 0,
            }),
            bounds,
            respawn_sec: 60,
            bias_sec: 0,
            period: SpawnPeriod::Always,
            aggro_radius: 500.0,
            clan_name: Arc::from(""),
            help_radius: 0.0,
            has_spoils: false,
        });
        let (control_oid, _, _, _) =
            spawn_instance_from_blueprint(&mut nw, &mut hot, &mut grid, &control_bp)
                .expect("control mob must spawn");
        let control = nw.npcs.get(&control_oid).expect("control instance");
        assert_eq!(control.template.kind, "Monster");
        assert!(control.template.is_attackable());
        let control_snap = hot.get_entity(control_oid).expect("control hot entity");
        assert_ne!(control_snap.flags & FLAG_HOSTILE, 0);
        assert_eq!(control_snap.aggro_radius, 500.0);
    }

    fn wave6b_test_world_state(seed: u64) -> WorldState {
        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        WorldState {
            sim: WorldSim::default(),
            sessions: HashMap::new(),
            char_to_conn: HashMap::new(),
            hot_world: HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            geodata: geodata::NativeGeodata::new(std::path::PathBuf::new()),
            npc_world: NpcWorld::new(seed),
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
        }
    }

    #[test]
    fn wave6b_key_gated_grand_boss_canonical_skills_load_and_resolve() {
        use std::collections::BTreeSet;
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let wd = LoadedWorldData::load_from_dir(&data_dir).expect("load world data");
        let bindings = crate::data_loader::collect_npc_skill_bindings(&data_dir)
            .expect("collect npc skill bindings");

        let expected: &[(u32, &[(i32, i32)])] = &[
            (
                12_372, // Baium
                &[
                    (4045, 1),
                    (4127, 1),
                    (4128, 1),
                    (4129, 1),
                    (4130, 1),
                    (4131, 1),
                    (4135, 1),
                    (4136, 1),
                    (4256, 1),
                    (4258, 1),
                    (4291, 1),
                ],
            ),
            (
                12_373, // Archangel
                &[(4045, 1), (4132, 1), (4133, 1), (4297, 1)],
            ),
            (
                12_374, // Zaken
                &[
                    (4045, 1),
                    (4216, 1),
                    (4217, 1),
                    (4218, 1),
                    (4219, 1),
                    (4220, 1),
                    (4221, 1),
                    (4222, 1),
                    (4223, 1),
                    (4224, 1),
                    (4227, 1),
                    (4242, 1),
                    (4258, 1),
                    (4290, 1),
                ],
            ),
            (
                12_899, // Valakas
                &[
                    (4045, 1),
                    (4258, 1),
                    (4299, 1),
                    (4679, 1),
                    (4680, 1),
                    (4681, 1),
                    (4682, 1),
                    (4683, 1),
                    (4684, 1),
                    (4685, 1),
                    (4687, 1),
                    (4688, 1),
                    (4689, 1),
                    (4690, 1),
                    (4691, 1),
                    (4691, 2),
                    (4691, 3),
                    (4691, 4),
                ],
            ),
        ];

        for &(npc_id, exp_skills) in expected {
            let actual: BTreeSet<(i32, i32)> = bindings
                .iter()
                .filter(|&&(nid, _, _)| nid == npc_id)
                .map(|&(_, sid, lvl)| (sid, lvl))
                .collect();
            let want: BTreeSet<(i32, i32)> = exp_skills.iter().copied().collect();
            assert_eq!(actual, want, "NPC {npc_id} canonical skill bindings mismatch");
            for &(sid, lvl) in exp_skills {
                let def = wd
                    .skill_def(sid as u32)
                    .unwrap_or_else(|| panic!("NPC {npc_id} skill {sid} missing from skill_defs"));
                assert!(
                    def.resolve_level_def(lvl).is_some(),
                    "NPC {npc_id} skill {sid} lv {lvl} missing from skill_defs"
                );
            }
        }

        // Negative controls: bogus skill ID absent, and no cross-boss or non-canonical bindings.
        assert!(wd.skill_def(999_999).is_none());
        let skills_for = |id: u32| -> BTreeSet<i32> {
            bindings
                .iter()
                .filter(|&&(nid, _, _)| nid == id)
                .map(|&(_, sid, _)| sid)
                .collect()
        };
        assert!(!skills_for(12_372).contains(&4683), "Baium must not have Valakas Breath");
        assert!(!skills_for(12_372).contains(&4227), "Baium must not have Zaken Regen");
        assert!(!skills_for(12_373).contains(&4134), "Archangel must not bind Seal Skill 4134");
        assert!(!skills_for(12_374).contains(&4136), "Zaken must not have Baium's Gift");
        assert!(!skills_for(12_899).contains(&4686), "Valakas must not bind unused 4686");
    }

    #[test]
    fn wave6b_baium_archangel_minions_spawn_exact_count_without_duplicates() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let wd = LoadedWorldData::load_from_dir(&data_dir).expect("load world data");
        let mut state = wave6b_test_world_state(31337);
        let mut out = Vec::new();

        // Idempotent hydration (positive control: 5 Archangel coords, non-respawning).
        hydrate_leader_minion_defs(&wd, &mut state.npc_world);
        hydrate_leader_minion_defs(&wd, &mut state.npc_world);
        let baium_specs = state
            .npc_world
            .leader_minion_defs
            .get(&l2_world_data::spawn::BAIUM_SELF_ID)
            .expect("Baium Archangel minion spec must be hydrated");
        assert_eq!(baium_specs.len(), 1);
        assert_eq!(baium_specs[0].template.self_id, ARCHANGEL_SELF_ID);
        assert_eq!(baium_specs[0].min, 5);
        assert_eq!(baium_specs[0].max, 5);
        assert_eq!(baium_specs[0].respawn_sec, 0);

        let baium_oid = spawn_admin_npc(
            &wd,
            &mut state,
            l2_world_data::spawn::BAIUM_SELF_ID,
            115_213,
            16_623,
            10_080,
            41_740,
            &mut out,
        )
        .expect("Baium must spawn");
        let angels = state
            .npc_world
            .minions_by_leader
            .get(&baium_oid)
            .cloned()
            .expect("Baium must spawn linked Archangels");
        assert_eq!(angels.len(), 5, "Baium must spawn exactly 5 Archangels");
        for (idx, &mid) in angels.iter().enumerate() {
            let m = state.npc_world.npcs.get(&mid).expect("Archangel instance");
            let bp = m.blueprint.as_ref().expect("Archangel blueprint");
            let c = bp.fixed_coord.expect("Archangel fixed coord");
            assert_eq!(m.template.self_id, ARCHANGEL_SELF_ID);
            assert_eq!(bp.respawn_sec, 0);
            assert_eq!(c, BAIUM_ARCHANGEL_COORDS[idx]);
            assert_eq!(
                state.npc_world.minion_leader_by_npc.get(&mid).copied(),
                Some(baium_oid)
            );
        }

        // Negative control 1: re-calling spawn_minions_for_leader on living Baium spawns zero duplicates.
        let dup = spawn_minions_for_leader(
            baium_oid,
            l2_world_data::spawn::BAIUM_SELF_ID,
            115_213,
            16_623,
            10_080,
            SpawnPeriod::Always,
            &mut state.npc_world,
            &mut state.hot_world,
            &mut state.aoi_grid,
        );
        assert!(dup.is_empty(), "living Baium must not spawn duplicate Archangels");
        assert_eq!(
            state
                .npc_world
                .npcs
                .values()
                .filter(|n| !n.dead && n.template.self_id == ARCHANGEL_SELF_ID)
                .count(),
            5
        );

        // Negative control 2: Zaken and Valakas must not spawn Archangels.
        let zaken_oid = spawn_admin_npc(
            &wd,
            &mut state,
            l2_world_data::spawn::ZAKEN_SELF_ID,
            ZAKEN_DEFAULT_SPAWN.0,
            ZAKEN_DEFAULT_SPAWN.1,
            ZAKEN_DEFAULT_SPAWN.2,
            0,
            &mut out,
        )
        .expect("Zaken must spawn");
        let valakas_oid = spawn_admin_npc(
            &wd,
            &mut state,
            l2_world_data::spawn::VALAKAS_SELF_ID,
            212_852,
            -114_842,
            -1_632,
            0,
            &mut out,
        )
        .expect("Valakas must spawn");
        assert!(!state.npc_world.minions_by_leader.contains_key(&zaken_oid));
        assert!(!state.npc_world.minions_by_leader.contains_key(&valakas_oid));

        // Cleanup + respawn control: despawning Baium's minions clears all 5; fresh Baium spawns 5 again.
        despawn_linked_minions_of_leader(&mut state, baium_oid, &mut out);
        assert!(!state.npc_world.minions_by_leader.contains_key(&baium_oid));
        assert_eq!(
            state
                .npc_world
                .npcs
                .values()
                .filter(|n| !n.dead && n.template.self_id == ARCHANGEL_SELF_ID)
                .count(),
            0
        );
        let baium2 = spawn_admin_npc(
            &wd,
            &mut state,
            l2_world_data::spawn::BAIUM_SELF_ID,
            115_213,
            16_623,
            10_080,
            41_740,
            &mut out,
        )
        .expect("second Baium must spawn");
        assert_eq!(
            state
                .npc_world
                .minions_by_leader
                .get(&baium2)
                .map(Vec::len),
            Some(5)
        );

        // Missing-template negative control: minimal world data without 12373 does not inject a spec.
        let empty_wd = LoadedWorldData::minimal_builtin();
        let mut empty_nw = NpcWorld::new(1);
        hydrate_leader_minion_defs(&empty_wd, &mut empty_nw);
        assert!(empty_nw.leader_minion_defs.is_empty());
    }

    #[test]
    fn wave6b_zaken_day_night_regen_teleport_and_leash_safety() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let wd = LoadedWorldData::load_from_dir(&data_dir).expect("load world data");
        let mut state = wave6b_test_world_state(9001);
        let mut out = Vec::new();

        // All 15 canonical room coordinates and default spawn must sit inside safe lair bounds.
        assert!(is_inside_zaken_lair(
            ZAKEN_DEFAULT_SPAWN.0 as f32,
            ZAKEN_DEFAULT_SPAWN.1 as f32,
            ZAKEN_DEFAULT_SPAWN.2 as f32,
        ));
        for &(rx, ry, rz) in &ZAKEN_ROOM_COORDS {
            assert!(
                is_inside_zaken_lair(rx as f32, ry as f32, rz as f32),
                "Zaken room ({rx}, {ry}, {rz}) must be inside lair bounds"
            );
        }

        let zaken_oid = spawn_admin_npc(
            &wd,
            &mut state,
            l2_world_data::spawn::ZAKEN_SELF_ID,
            ZAKEN_DEFAULT_SPAWN.0,
            ZAKEN_DEFAULT_SPAWN.1,
            ZAKEN_DEFAULT_SPAWN.2,
            0,
            &mut out,
        )
        .expect("Zaken must spawn");
        let baium_oid = spawn_admin_npc(
            &wd,
            &mut state,
            l2_world_data::spawn::BAIUM_SELF_ID,
            115_213,
            16_623,
            10_080,
            41_740,
            &mut out,
        )
        .expect("control Baium must spawn");

        let z_base_hp = (state.npc_world.npcs.get(&zaken_oid).unwrap().template.rev_hp / 3.0) as f32;
        let (_, z_base_mp, _) = state.hot_world.get_regen(zaken_oid).expect("Zaken regen");
        let (b_base_hp, b_base_mp, _) = state.hot_world.get_regen(baium_oid).expect("Baium regen");

        // Canonical Zaken night cutoff is game hour < 5 (00:00..04:59), whereas
        // world day/night runs until hour 6 (00:00..05:59).
        assert!(is_zaken_night_hour(0));
        assert!(is_zaken_night_hour(4));
        assert!(!is_zaken_night_hour(5));
        assert!(!is_zaken_night_hour(6));
        assert!(!is_zaken_night_hour(23));
        assert!(!is_zaken_night_hour(-1));

        let (h0, m0, _) = super::world_time::game_clock_hm_and_night(0);
        let cycle_base_ms = -((h0 * 60 + m0) * 10_000);
        let set_game_hm = |st: &mut WorldState, hour: i64, minute: i64| {
            let target_ms = cycle_base_ms + (hour * 60 + minute) * 10_000;
            st.sim.epoch_origin_ms = target_ms - st.now_ms() as i64;
        };

        let (_, _, world_0459) = super::world_time::game_clock_hm_and_night(cycle_base_ms + 299 * 10_000);
        let (_, _, world_0500) = super::world_time::game_clock_hm_and_night(cycle_base_ms + 300 * 10_000);
        let (_, _, world_0559) = super::world_time::game_clock_hm_and_night(cycle_base_ms + 359 * 10_000);
        let (_, _, world_0600) = super::world_time::game_clock_hm_and_night(cycle_base_ms + 360 * 10_000);
        assert!(world_0459 && world_0500 && world_0559 && !world_0600);
        assert!(is_zaken_night_at(cycle_base_ms + 299 * 10_000));
        assert!(!is_zaken_night_at(cycle_base_ms + 300 * 10_000));
        assert!(!is_zaken_night_at(cycle_base_ms + 359 * 10_000));
        assert!(!is_zaken_night_at(cycle_base_ms + 360 * 10_000));

        // 04:59 game time: world night=true, Zaken night=true -> 20x HP regen, teleport blocked.
        set_game_hm(&mut state, 4, 59);
        sync_day_night_spawns(&wd, &mut state, world_0459, 3200.0, true, &mut out);
        let (z_night_hp, z_night_mp, _) = state.hot_world.get_regen(zaken_oid).unwrap();
        assert!((z_night_hp - z_base_hp * 20.0).abs() < 0.05, "night hp_regen={z_night_hp}");
        assert!((z_night_mp - z_base_mp).abs() < 1e-4);
        assert_eq!(
            state.npc_world.zaken_state.get(&zaken_oid).copied(),
            Some(ZakenDayNightState {
                is_night: true,
                hp_regen_mul: 20.0,
                self_teleport_enabled: false,
            })
        );
        assert!(
            !zaken_teleport_to_room(&mut state, zaken_oid, 0, &mut out),
            "Zaken must not self-teleport at 04:59"
        );
        let snap_night = state.hot_world.get_entity(zaken_oid).unwrap();
        assert_eq!(
            (snap_night.x as i32, snap_night.y as i32, snap_night.z as i32),
            ZAKEN_DEFAULT_SPAWN
        );

        // Negative control: Baium regen is unaffected and cannot use Zaken teleport.
        let (b_night_hp, b_night_mp, _) = state.hot_world.get_regen(baium_oid).unwrap();
        assert!((b_night_hp - b_base_hp).abs() < 1e-4);
        assert!((b_night_mp - b_base_mp).abs() < 1e-4);
        assert!(!zaken_teleport_to_room(&mut state, baium_oid, 0, &mut out));

        // 05:00 game time (same world night=true!): Zaken MUST flip to day (1x regen, teleport ON).
        state.npc_world.npc_pathfind_fails.insert(zaken_oid, 9);
        state.npc_world.npc_hate.insert(zaken_oid, vec![("p1".to_string(), 50.0)]);
        set_game_hm(&mut state, 5, 0);
        assert!(
            !sync_day_night_spawns(&wd, &mut state, world_0500, 3200.0, true, &mut out),
            "world period must stay unchanged at 05:00"
        );
        let (z_0500_hp, z_0500_mp, _) = state.hot_world.get_regen(zaken_oid).unwrap();
        assert!((z_0500_hp - z_base_hp).abs() < 0.05, "05:00 hp_regen={z_0500_hp}");
        assert!((z_0500_mp - z_base_mp).abs() < 1e-4);
        assert_eq!(
            state.npc_world.zaken_state.get(&zaken_oid).copied(),
            Some(ZakenDayNightState {
                is_night: false,
                hp_regen_mul: 1.0,
                self_teleport_enabled: true,
            })
        );

        // 05:59 game time: still world night=true, Zaken stays day.
        set_game_hm(&mut state, 5, 59);
        assert!(!sync_day_night_spawns(&wd, &mut state, world_0559, 3200.0, true, &mut out));
        assert_eq!(
            state.npc_world.zaken_state.get(&zaken_oid).map(|s| s.is_night),
            Some(false)
        );

        // 06:00 game time: world flips to day, Zaken stays day (1x regen, teleport ON).
        set_game_hm(&mut state, 6, 0);
        assert!(sync_day_night_spawns(&wd, &mut state, world_0600, 3200.0, true, &mut out));
        let (z_day_hp, z_day_mp, _) = state.hot_world.get_regen(zaken_oid).unwrap();
        assert!((z_day_hp - z_base_hp).abs() < 0.05, "day hp_regen={z_day_hp}");
        assert!((z_day_mp - z_base_mp).abs() < 1e-4);
        assert_eq!(
            state.npc_world.zaken_state.get(&zaken_oid).copied(),
            Some(ZakenDayNightState {
                is_night: false,
                hp_regen_mul: 1.0,
                self_teleport_enabled: true,
            })
        );
        assert!(
            !enforce_zaken_lair_safety(&mut state, zaken_oid, &mut out),
            "in-lair Zaken must not trigger leash reset"
        );
        assert!(zaken_teleport_to_room(&mut state, zaken_oid, 7, &mut out));
        let snap_tp = state.hot_world.get_entity(zaken_oid).unwrap();
        assert_eq!(
            (snap_tp.x as i32, snap_tp.y as i32, snap_tp.z as i32),
            ZAKEN_ROOM_COORDS[7]
        );
        assert!(!state.npc_world.npc_pathfind_fails.contains_key(&zaken_oid));
        assert!(!state.npc_world.npc_hate.contains_key(&zaken_oid));

        // Leash safety positive controls: outside X/Y/Z bounds and NaN coords reset safely inside lair.
        assert!(state.hot_world.set_position(zaken_oid, 100.0, 100.0, -3_217.0));
        state.npc_world.npc_hate.insert(zaken_oid, vec![("p1".to_string(), 99.0)]);
        let max_hp = state.hot_world.get_entity(zaken_oid).unwrap().max_hp;
        assert!(state.hot_world.set_vitals(zaken_oid, 100.0, max_hp, 10.0, 100.0, 0.0, 0.0));
        assert!(
            enforce_zaken_lair_safety(&mut state, zaken_oid, &mut out),
            "out-of-lair Zaken must be reset to safe home"
        );
        let snap_reset = state.hot_world.get_entity(zaken_oid).unwrap();
        assert!(is_inside_zaken_lair(snap_reset.x, snap_reset.y, snap_reset.z));
        assert_eq!(
            (snap_reset.x as i32, snap_reset.y as i32, snap_reset.z as i32),
            ZAKEN_DEFAULT_SPAWN
        );
        assert!((snap_reset.hp - snap_reset.max_hp).abs() < 1.0);
        assert!(!state.npc_world.npc_hate.contains_key(&zaken_oid));

        // Corrupted out-of-lair home clamps to ZAKEN_DEFAULT_SPAWN on leash reset.
        state.npc_world.npcs.get_mut(&zaken_oid).unwrap().home_x = 1_000;
        state.npc_world.npcs.get_mut(&zaken_oid).unwrap().home_y = 1_000;
        assert!(state.hot_world.set_position(zaken_oid, 1_000.0, 1_000.0, -10_000.0));
        assert!(enforce_zaken_lair_safety(&mut state, zaken_oid, &mut out));
        let snap_clamped = state.hot_world.get_entity(zaken_oid).unwrap();
        assert_eq!(
            (snap_clamped.x as i32, snap_clamped.y as i32, snap_clamped.z as i32),
            ZAKEN_DEFAULT_SPAWN
        );

        // Non-finite position safety (NaN).
        assert!(!is_inside_zaken_lair(f32::NAN, 218_880.0, -3_217.0));
        assert!(!is_inside_zaken_lair(55_275.0, f32::INFINITY, -3_217.0));

        // Dead Zaken negative control: ignored by safety reset and rejected by room teleport.
        state.npc_world.npcs.get_mut(&zaken_oid).unwrap().dead = true;
        assert!(state.hot_world.set_position(zaken_oid, 0.0, 0.0, 0.0));
        assert!(!enforce_zaken_lair_safety(&mut state, zaken_oid, &mut out));
        assert!(!zaken_teleport_to_room(&mut state, zaken_oid, 1, &mut out));
    }

    #[test]
    fn wave6b_zaken_boot_init_same_period_sync_and_lifecycle_leash_safety() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let wd = LoadedWorldData::load_from_dir(&data_dir).expect("load world data");
        let (h0, m0, _) = super::world_time::game_clock_hm_and_night(0);
        let cycle_base_ms = -((h0 * 60 + m0) * 10_000);
        let set_game_hm = |st: &mut WorldState, hour: i64, minute: i64| {
            let target_ms = cycle_base_ms + (hour * 60 + minute) * 10_000;
            st.sim.epoch_origin_ms = target_ms - st.now_ms() as i64;
        };

        // Night boot path: spawn_initial_npcs_for_period initializes 20x regen and zaken_state immediately.
        let mut night_state = wave6b_test_world_state(4242);
        spawn_initial_npcs_for_period(
            &wd,
            &mut night_state.npc_world,
            &mut night_state.hot_world,
            &mut night_state.aoi_grid,
            true,
        );
        let zaken_oid = night_state
            .npc_world
            .npcs
            .iter()
            .find_map(|(&id, n)| {
                (n.template.self_id == l2_world_data::spawn::ZAKEN_SELF_ID).then_some(id)
            })
            .expect("Zaken must spawn on boot");
        let z_base_hp = (night_state.npc_world.npcs.get(&zaken_oid).unwrap().template.rev_hp / 3.0) as f32;
        let (boot_hp, _, _) = night_state.hot_world.get_regen(zaken_oid).unwrap();
        assert!((boot_hp - z_base_hp * 20.0).abs() < 0.05, "boot night hp_regen={boot_hp}");
        assert_eq!(
            night_state.npc_world.zaken_state.get(&zaken_oid).copied(),
            Some(ZakenDayNightState {
                is_night: true,
                hp_regen_mul: 20.0,
                self_teleport_enabled: false,
            })
        );

        // Same-period sync at 04:59 keeps 20x night regen intact.
        let mut out = Vec::new();
        set_game_hm(&mut night_state, 4, 59);
        assert!(!sync_day_night_spawns(&wd, &mut night_state, true, 3200.0, true, &mut out));
        let (same_period_hp, _, _) = night_state.hot_world.get_regen(zaken_oid).unwrap();
        assert!((same_period_hp - z_base_hp * 20.0).abs() < 0.05);

        // Boot-time lair leash reset runs on tick_npc_lifecycle_with_store with zero prior flips.
        assert!(night_state.hot_world.set_position(zaken_oid, 0.0, 0.0, -3_217.0));
        let now_ms = night_state.wall_clock.now_ms();
        tick_npc_lifecycle_with_store(Some(&wd), None, &mut night_state, now_ms, 3200.0, true, &mut out);
        let reset_snap = night_state.hot_world.get_entity(zaken_oid).unwrap();
        assert!(is_inside_zaken_lair(reset_snap.x, reset_snap.y, reset_snap.z));
        assert_eq!(
            (reset_snap.x as i32, reset_snap.y as i32, reset_snap.z as i32),
            ZAKEN_DEFAULT_SPAWN
        );

        // Transition to 05:00 inside tick_npc_lifecycle_with_store flips Zaken to day (1x regen)
        // even while world is_game_night remains true.
        set_game_hm(&mut night_state, 5, 0);
        tick_npc_lifecycle_with_store(Some(&wd), None, &mut night_state, now_ms, 3200.0, true, &mut out);
        let (tick_0500_hp, _, _) = night_state.hot_world.get_regen(zaken_oid).unwrap();
        assert!((tick_0500_hp - z_base_hp).abs() < 0.05, "tick 05:00 hp_regen={tick_0500_hp}");
        assert_eq!(
            night_state.npc_world.zaken_state.get(&zaken_oid).copied(),
            Some(ZakenDayNightState {
                is_night: false,
                hp_regen_mul: 1.0,
                self_teleport_enabled: true,
            })
        );

        // Day boot path: zaken_state is populated at 1x regen and lifecycle safety resets escapes.
        let mut day_state = wave6b_test_world_state(4243);
        spawn_initial_npcs_for_period(
            &wd,
            &mut day_state.npc_world,
            &mut day_state.hot_world,
            &mut day_state.aoi_grid,
            false,
        );
        let day_zaken = day_state
            .npc_world
            .npcs
            .iter()
            .find_map(|(&id, n)| {
                (n.template.self_id == l2_world_data::spawn::ZAKEN_SELF_ID).then_some(id)
            })
            .expect("Zaken must spawn on day boot");
        let (day_boot_hp, _, _) = day_state.hot_world.get_regen(day_zaken).unwrap();
        assert!((day_boot_hp - z_base_hp).abs() < 0.05, "boot day hp_regen={day_boot_hp}");
        assert_eq!(
            day_state.npc_world.zaken_state.get(&day_zaken).copied(),
            Some(ZakenDayNightState {
                is_night: false,
                hp_regen_mul: 1.0,
                self_teleport_enabled: true,
            })
        );
        set_game_hm(&mut day_state, 6, 0);
        assert!(day_state.hot_world.set_position(day_zaken, 100.0, 200.0, -9_000.0));
        let day_now_ms = day_state.wall_clock.now_ms();
        tick_npc_lifecycle_with_store(Some(&wd), None, &mut day_state, day_now_ms, 3200.0, true, &mut out);
        let day_reset = day_state.hot_world.get_entity(day_zaken).unwrap();
        assert_eq!(
            (day_reset.x as i32, day_reset.y as i32, day_reset.z as i32),
            ZAKEN_DEFAULT_SPAWN
        );
    }

    #[test]
    fn open_world_grand_boss_bridge_excludes_key_gated_and_cleans_minions() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let wd = LoadedWorldData::load_from_dir(&data_dir).expect("load real data");
        let mut nw = NpcWorld::new(99);
        let mut hot = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut grid = SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let _ = spawn_initial_npcs_for_period(&wd, &mut nw, &mut hot, &mut grid, false);

        // Spawn a synthetic key-gated Grand Boss (Baium/Zaken/Antharas/Valakas) to prove exclusion.
        let empty_bounds: Arc<[NpcTerritoryBound]> = Arc::from([]);
        let mut key_gated_oids = Vec::new();
        for self_id in [
            l2_world_data::spawn::ANTHARAS_SELF_ID,
            l2_world_data::spawn::BAIUM_SELF_ID,
            l2_world_data::spawn::ZAKEN_SELF_ID,
            l2_world_data::spawn::VALAKAS_SELF_ID,
        ] {
            assert!(!is_open_world_grand_boss(self_id));
            if let Some(tmpl) = wd.npc_templates.get(&self_id) {
                let bp = Arc::new(SpawnBlueprint {
                    template: Arc::clone(tmpl),
                    fixed_coord: Some(NpcSpawnCoord {
                        loc_x: 1000,
                        loc_y: 2000,
                        loc_z: -100,
                        head: 0,
                    }),
                    bounds: Arc::clone(&empty_bounds),
                    respawn_sec: 0,
                    bias_sec: 0,
                    period: SpawnPeriod::Always,
                    aggro_radius: 0.0,
                    clan_name: Arc::from(""),
                    help_radius: 0.0,
                    has_spoils: false,
                });
                let (oid, _, _, _) =
                    spawn_instance_from_blueprint(&mut nw, &mut hot, &mut grid, &bp)
                        .expect("spawn key-gated boss");
                key_gated_oids.push((self_id, oid));
            }
        }
        assert_eq!(key_gated_oids.len(), 4, "all 4 key-gated boss templates must be tested");

        // Snapshots contain ONLY Queen Ant (12001), Core (12052), and Orfen (12169) — never minions or key-gated bosses.
        let snaps = nw.open_world_grand_boss_snapshots(&hot);
        let mut snap_self_ids: Vec<u32> = snaps.iter().map(|s| s.self_id).collect();
        snap_self_ids.sort_unstable();
        assert_eq!(
            snap_self_ids,
            vec![
                l2_world_data::spawn::QUEEN_ANT_SELF_ID,
                l2_world_data::spawn::CORE_SELF_ID,
                l2_world_data::spawn::ORFEN_SELF_ID,
            ]
        );
        assert!(snaps.iter().all(|s| s.alive && !s.engaged));

        // Kill bridge strictly rejects all 4 key-gated bosses and Queen Ant Larva (12002).
        for (self_id, oid) in &key_gated_oids {
            assert!(
                nw.kill_open_world_grand_boss(&mut hot, &mut grid, *oid, 5_000, 1_700_000_000_000)
                    .is_none(),
                "key-gated boss {self_id} must never be killed via open-world bridge"
            );
            assert!(nw.npcs.contains_key(oid));
            assert!(hot.get_entity(*oid).is_some());
        }
        let qa_oid = snaps
            .iter()
            .find(|s| s.self_id == l2_world_data::spawn::QUEEN_ANT_SELF_ID)
            .expect("Queen Ant snapshot")
            .npc_id;
        let qa_minions = nw.minions_by_leader.get(&qa_oid).cloned().expect("QA minions");
        assert!(!qa_minions.is_empty());
        let larva_oid = qa_minions
            .iter()
            .copied()
            .find(|mid| nw.npcs.get(mid).is_some_and(|n| n.template.self_id == 12002))
            .expect("Queen Ant Larva");
        assert!(
            nw.kill_open_world_grand_boss(&mut hot, &mut grid, larva_oid, 5_000, 1_700_000_000_000)
                .is_none(),
            "minion 12002 must never be killed via open-world bridge"
        );
        assert!(nw.pending_respawns.is_empty());

        // Engaged check: damage contribution blocks kill until cleared.
        nw.record_npc_damage_contrib(qa_oid, 2_000_001, 40.0, 250.0);
        assert!(
            nw.open_world_grand_boss_snapshots(&hot)
                .iter()
                .find(|s| s.npc_id == qa_oid)
                .unwrap()
                .engaged
        );
        assert!(
            nw.kill_open_world_grand_boss(&mut hot, &mut grid, qa_oid, 5_000, 1_700_000_000_000)
                .is_none(),
            "engaged boss must not be stolen by cold raid"
        );
        nw.npc_damage_contrib.remove(&qa_oid);

        // Wounded-boss check: hp + 1.0 < max_hp with empty hate/contrib/combat
        // marks the snapshot engaged and blocks cold kill; NaN/inf fail closed,
        // while max_hp == 0.0 does not falsely trigger the wound ratio check.
        assert!(!NpcWorld::is_boss_hp_damaged_or_invalid(100.0, 100.0));
        assert!(!NpcWorld::is_boss_hp_damaged_or_invalid(99.5, 100.0));
        assert!(NpcWorld::is_boss_hp_damaged_or_invalid(98.5, 100.0));
        assert!(!NpcWorld::is_boss_hp_damaged_or_invalid(10.0, 0.0));
        assert!(NpcWorld::is_boss_hp_damaged_or_invalid(f64::NAN, 100.0));
        assert!(NpcWorld::is_boss_hp_damaged_or_invalid(100.0, f64::NAN));
        assert!(NpcWorld::is_boss_hp_damaged_or_invalid(f64::INFINITY, 100.0));
        assert!(nw.npc_hate.get(&qa_oid).is_none_or(|h| h.is_empty()));
        assert!(nw.npc_damage_contrib.get(&qa_oid).is_none_or(|c| c.is_empty()));
        let qa_full = hot.get_entity(qa_oid).expect("qa entity");
        assert!(hot.set_vitals(
            qa_oid,
            qa_full.max_hp - 10.0,
            qa_full.max_hp,
            qa_full.mp,
            qa_full.max_mp,
            qa_full.cp,
            qa_full.max_cp,
        ));
        assert!(
            nw.open_world_grand_boss_snapshots(&hot)
                .iter()
                .find(|s| s.npc_id == qa_oid)
                .unwrap()
                .engaged,
            "wounded boss with empty hate/contrib must report engaged"
        );
        assert!(
            nw.kill_open_world_grand_boss(&mut hot, &mut grid, qa_oid, 5_000, 1_700_000_000_000)
                .is_none(),
            "wounded boss with empty hate/contrib must reject cold kill"
        );
        assert!(hot.set_vitals(
            qa_oid,
            qa_full.max_hp,
            qa_full.max_hp,
            qa_full.mp,
            qa_full.max_mp,
            qa_full.cp,
            qa_full.max_cp,
        ));
        assert!(
            !nw.open_world_grand_boss_snapshots(&hot)
                .iter()
                .find(|s| s.npc_id == qa_oid)
                .unwrap()
                .engaged,
            "restored full-HP boss must report unengaged"
        );

        // Clean kill removes boss + all linked minions from npcs/hot_world/aoi_grid,
        // clears runtime maps, emits DeleteObject for viewers, and schedules exact integer-hour respawn.
        let mut sessions = HashMap::new();
        let mut viewer = ConnSession::new([0u8; 8]);
        viewer.known_npcs.insert(qa_oid);
        viewer.known_npcs.insert(larva_oid);
        viewer.target_id = Some(qa_oid as i32);
        viewer.combat.auto_target_id = Some(larva_oid);
        sessions.insert(77, viewer);
        let mut outbound = Vec::new();
        let mono_now = 10_000u64;
        let epoch_now = 1_700_000_000_000i64;
        let kill = kill_open_world_grand_boss_with_sessions(
            &mut nw,
            &mut hot,
            &mut grid,
            &mut sessions,
            qa_oid,
            mono_now,
            epoch_now,
            &mut outbound,
        )
        .expect("kill unengaged Queen Ant");
        assert_eq!(kill.self_id, l2_world_data::spawn::QUEEN_ANT_SELF_ID);
        let delay = kill.respawn_at_ms - epoch_now;
        assert_eq!(delay % 3_600_000, 0, "respawn delay must be integer hours");
        assert!(
            (19 * 3_600_000..=53 * 3_600_000).contains(&delay),
            "Queen Ant respawn delay {delay} out of [19h, 53h]"
        );
        assert!(!nw.npcs.contains_key(&qa_oid));
        assert!(hot.get_entity(qa_oid).is_none());
        assert!(!nw.minions_by_leader.contains_key(&qa_oid));
        assert!(!nw.npc_damage_contrib.contains_key(&qa_oid));
        for mid in &qa_minions {
            assert!(!nw.npcs.contains_key(mid), "minion {mid} must despawn");
            assert!(hot.get_entity(*mid).is_none(), "minion {mid} hot entity must be removed");
            assert!(!nw.minion_leader_by_npc.contains_key(mid));
        }
        assert_eq!(nw.pending_respawns.len(), 1);
        assert_eq!(
            nw.pending_respawns.peek().unwrap().0.at_ms,
            mono_now + delay as u64
        );
        let v_after = sessions.get(&77).unwrap();
        assert!(!v_after.known_npcs.contains(&qa_oid));
        assert!(!v_after.known_npcs.contains(&larva_oid));
        assert_eq!(v_after.target_id, None);
        assert_eq!(v_after.combat.auto_target_id, None);
        assert_eq!(outbound.len(), 2, "must emit DeleteObject for boss and known larva");
    }

    #[test]
    fn key_gated_grand_boss_bridge_gates_archangels_zaken_door_and_suppresses_respawn() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let wd = LoadedWorldData::load_from_dir(&data_dir).expect("load real data");
        let mut nw = NpcWorld::new(101);
        hydrate_leader_minion_defs(&wd, &mut nw);
        let mut hot = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut grid = SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();

        let empty_bounds: Arc<[NpcTerritoryBound]> = Arc::from([]);
        let spawn_boss = |nw: &mut NpcWorld,
                          hot: &mut HotWorldEngine,
                          grid: &mut SpatialGrid2D,
                          self_id: u32,
                          x: i32,
                          y: i32,
                          z: i32|
         -> u32 {
            let tmpl = Arc::clone(wd.npc_templates.get(&self_id).expect("boss template"));
            let bp = Arc::new(SpawnBlueprint {
                template: tmpl,
                fixed_coord: Some(NpcSpawnCoord { loc_x: x, loc_y: y, loc_z: z, head: 0 }),
                bounds: Arc::clone(&empty_bounds),
                respawn_sec: 0,
                bias_sec: 0,
                period: SpawnPeriod::Always,
                aggro_radius: 0.0,
                clan_name: Arc::from(""),
                help_radius: 0.0,
                has_spoils: false,
            });
            let (oid, _, _, _) = spawn_instance_from_blueprint(nw, hot, grid, &bp).expect("spawn boss");
            oid
        };

        let qa_oid = spawn_boss(&mut nw, &mut hot, &mut grid, l2_world_data::spawn::QUEEN_ANT_SELF_ID, -21_610, 181_594, -5_734);
        let baium_oid = spawn_boss(&mut nw, &mut hot, &mut grid, l2_world_data::spawn::BAIUM_SELF_ID, 115_213, 16_623, 10_080);
        let archangels = spawn_minions_for_leader(
            baium_oid,
            l2_world_data::spawn::BAIUM_SELF_ID,
            115_213,
            16_623,
            10_080,
            SpawnPeriod::Always,
            &mut nw,
            &mut hot,
            &mut grid,
        );
        assert_eq!(archangels.len(), 5, "Baium must spawn 5 Archangels (12373)");
        let archangel_oid = archangels[0].0;
        let zaken_oid = spawn_boss(&mut nw, &mut hot, &mut grid, l2_world_data::spawn::ZAKEN_SELF_ID, 55_275, 218_880, -3_217);
        let antharas_oid = spawn_boss(&mut nw, &mut hot, &mut grid, l2_world_data::spawn::ANTHARAS_SELF_ID, 185_708, 114_298, -8_221);
        let valakas_oid = spawn_boss(&mut nw, &mut hot, &mut grid, l2_world_data::spawn::VALAKAS_SELF_ID, 212_852, -114_842, -1_632);

        // Locate a midnight epoch timestamp and a daytime epoch timestamp via the real game clock.
        let base_day_ms = 1_700_000_000_000i64 - (1_700_000_000_000i64 % 86_400_000);
        let midnight_ms = (0..14_400)
            .map(|s| base_day_ms + s * 1_000)
            .find(|&ms| super::world_time::is_zaken_door_open(ms))
            .expect("find real midnight door-open epoch");
        let day_ms = (0..14_400)
            .map(|s| base_day_ms + s * 1_000)
            .find(|&ms| !super::world_time::is_zaken_door_open(ms) && !is_zaken_night_at(ms))
            .expect("find real daytime epoch");

        // Unhydrated Devil_006 (21240006) fails closed even at the midnight clock.
        assert!(!nw.is_zaken_door_open_live(midnight_ms));
        assert!(
            !nw.key_gated_grand_boss_snapshots(&hot, midnight_ms)
                .into_iter()
                .find(|s| s.npc_id == zaken_oid)
                .unwrap()
                .zaken_door_open,
            "missing/unhydrated Devil_006 must fail closed even at midnight"
        );

        // Hydrate a closed Devil_006 (21240006) door -> fails closed even at midnight clock.
        nw.clan_hall_doors.insert(
            700_001,
            super::clan_hall::ClanHallDoorState {
                object_id: 700_001,
                door_id: super::clan_hall::ZAKEN_DOOR_ID,
                hall_id: None,
                x: 52_423.0,
                y: 219_103.0,
                z: -3_209.0,
                max_hp: 150_000,
                open: false,
            },
        );
        let snaps_closed = nw.key_gated_grand_boss_snapshots(&hot, midnight_ms);
        let snap_ids: Vec<u32> = snaps_closed.iter().map(|s| s.self_id).collect();
        assert_eq!(
            snap_ids,
            vec![
                l2_world_data::spawn::ANTHARAS_SELF_ID,
                l2_world_data::spawn::BAIUM_SELF_ID,
                l2_world_data::spawn::ZAKEN_SELF_ID,
                l2_world_data::spawn::VALAKAS_SELF_ID,
            ]
        );
        let baium_snap = snaps_closed.iter().find(|s| s.npc_id == baium_oid).unwrap();
        assert_eq!(baium_snap.live_minion_count, 5);
        let zaken_closed = snaps_closed.iter().find(|s| s.npc_id == zaken_oid).unwrap();
        assert!(!zaken_closed.zaken_door_open, "closed Devil_006 must fail closed even at midnight");
        assert!(zaken_closed.is_night_buffed);
        let expected_day_regen = wd.npc_templates[&l2_world_data::spawn::ZAKEN_SELF_ID].rev_hp / 3.0;
        assert!((zaken_closed.hp_regen_per_sec - expected_day_regen * ZAKEN_NIGHT_HP_REGEN_MUL).abs() < 1e-3);

        // Open Devil_006 at midnight -> zaken_door_open=true; daytime -> zaken_door_open=false & 1x regen.
        nw.clan_hall_doors.get_mut(&700_001).unwrap().open = true;
        let zaken_open_midnight = nw
            .key_gated_grand_boss_snapshots(&hot, midnight_ms)
            .into_iter()
            .find(|s| s.npc_id == zaken_oid)
            .unwrap();
        assert!(zaken_open_midnight.zaken_door_open);
        assert!(zaken_open_midnight.is_night_buffed);
        let zaken_open_day = nw
            .key_gated_grand_boss_snapshots(&hot, day_ms)
            .into_iter()
            .find(|s| s.npc_id == zaken_oid)
            .unwrap();
        assert!(!zaken_open_day.zaken_door_open, "door must report closed outside midnight window");
        assert!(!zaken_open_day.is_night_buffed);
        assert!((zaken_open_day.hp_regen_per_sec - expected_day_regen).abs() < 1e-3);

        // Rejects non-raidable IDs (Antharas, Valakas, Queen Ant) and Archangel minion.
        for bad_oid in [antharas_oid, valakas_oid, qa_oid, archangel_oid] {
            assert!(
                nw.kill_key_gated_grand_boss(&mut hot, &mut grid, bad_oid, 5_000, midnight_ms)
                    .is_none(),
                "oid {bad_oid} must be rejected by key-gated kill bridge"
            );
        }

        // Engaged Archangel minion blocks Baium kill until cleared.
        nw.record_npc_damage_contrib(archangel_oid, 2_000_001, 75.0, 100.0);
        assert!(
            nw.key_gated_grand_boss_snapshots(&hot, midnight_ms)
                .into_iter()
                .find(|s| s.npc_id == baium_oid)
                .unwrap()
                .engaged
        );
        assert!(
            nw.kill_key_gated_grand_boss(&mut hot, &mut grid, baium_oid, 5_000, midnight_ms)
                .is_none()
        );
        nw.npc_damage_contrib.remove(&archangel_oid);

        // Clean kill removes Baium + all 5 Archangels, sets suppressed_boss_spawns, emits DeleteObject,
        // schedules [120h, 216h] respawn, and prevents double-kill.
        let mut sessions = HashMap::new();
        let mut viewer = ConnSession::new([0u8; 8]);
        viewer.known_npcs.insert(baium_oid);
        viewer.known_npcs.insert(archangel_oid);
        sessions.insert(91, viewer);
        let mut outbound = Vec::new();
        let kill = kill_key_gated_grand_boss_with_sessions(
            &mut nw,
            &mut hot,
            &mut grid,
            &mut sessions,
            baium_oid,
            10_000,
            midnight_ms,
            &mut outbound,
        )
        .expect("kill unengaged Baium");
        assert_eq!(kill.self_id, l2_world_data::spawn::BAIUM_SELF_ID);
        let delay = kill.respawn_at_ms - midnight_ms;
        assert_eq!(delay % 3_600_000, 0);
        assert!((120 * 3_600_000..=216 * 3_600_000).contains(&delay));
        assert!(nw.suppressed_boss_spawns.contains(&l2_world_data::spawn::BAIUM_SELF_ID));
        assert!(!nw.npcs.contains_key(&baium_oid));
        for (mid, _, _) in &archangels {
            assert!(!nw.npcs.contains_key(mid), "Archangel {mid} must despawn with Baium");
        }
        assert_eq!(outbound.len(), 2, "must emit DeleteObject for Baium and known Archangel");
        assert!(
            nw.kill_key_gated_grand_boss(&mut hot, &mut grid, baium_oid, 11_000, midnight_ms)
                .is_none(),
            "killed Baium must never be double-killed"
        );

        // Alliance-only kill bridge rejects Zaken/Queen Ant and accepts unengaged Antharas/Valakas.
        for bad_oid in [zaken_oid, qa_oid] {
            assert!(
                nw.kill_alliance_grand_boss(&mut hot, &mut grid, bad_oid, 11_000, midnight_ms)
                    .is_none(),
                "oid {bad_oid} must be rejected by alliance kill bridge"
            );
        }
        let mut a_outbound = Vec::new();
        let a_kill = kill_alliance_grand_boss_with_sessions(
            &mut nw,
            &mut hot,
            &mut grid,
            &mut sessions,
            antharas_oid,
            12_000,
            midnight_ms,
            &mut a_outbound,
        )
        .expect("kill unengaged Antharas via alliance bridge");
        assert_eq!(a_kill.self_id, l2_world_data::spawn::ANTHARAS_SELF_ID);
        let a_delay = a_kill.respawn_at_ms - midnight_ms;
        assert_eq!(a_delay % 3_600_000, 0);
        assert!((192 * 3_600_000..=336 * 3_600_000).contains(&a_delay));
        assert!(nw.suppressed_boss_spawns.contains(&l2_world_data::spawn::ANTHARAS_SELF_ID));
        assert!(
            nw.kill_alliance_grand_boss(&mut hot, &mut grid, antharas_oid, 13_000, midnight_ms)
                .is_none(),
            "killed Antharas must never be double-killed"
        );
        let v_kill = kill_alliance_grand_boss_with_sessions(
            &mut nw,
            &mut hot,
            &mut grid,
            &mut sessions,
            valakas_oid,
            14_000,
            midnight_ms,
            &mut a_outbound,
        )
        .expect("kill unengaged Valakas via alliance bridge");
        assert_eq!(v_kill.self_id, l2_world_data::spawn::VALAKAS_SELF_ID);
        let v_delay = v_kill.respawn_at_ms - midnight_ms;
        assert_eq!(v_delay % 3_600_000, 0);
        assert!((192 * 3_600_000..=336 * 3_600_000).contains(&v_delay));
        assert!(nw.suppressed_boss_spawns.contains(&l2_world_data::spawn::VALAKAS_SELF_ID));
    }

    #[test]
    fn initial_territory_spawns_ground_via_geodata_instead_of_max_z() {
        let mut wd = LoadedWorldData::minimal_builtin();
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let real = LoadedWorldData::load_from_dir(&data_dir).expect("load real data");
        let base_tmpl = (**real.npc_templates.get(&5198).expect("Gremlin 5198")).clone();
        let bounds = vec![
            NpcTerritoryBound { loc_x: 64, loc_y: 64, min_z: -5452, max_z: -5302 },
            NpcTerritoryBound { loc_x: 220, loc_y: 64, min_z: -5452, max_z: -5302 },
            NpcTerritoryBound { loc_x: 220, loc_y: 220, min_z: -5452, max_z: -5302 },
            NpcTerritoryBound { loc_x: 64, loc_y: 220, min_z: -5452, max_z: -5302 },
        ];
        wd.add_test_npc(
            base_tmpl.clone(),
            crate::data_loader::NpcSpawnArea {
                self_id: "terr_initial".to_string(),
                bounds: bounds.clone(),
                spawns: vec![NpcSpawnDef {
                    self_id: 5198,
                    name: "InitialTerrMob".to_string(),
                    coords: vec![],
                    total: 4,
                    respawn_sec: 60,
                    bias_sec: 0,
                    period: SpawnPeriod::Always,
                }],
            },
        );
        let mut chest_tmpl = base_tmpl.clone();
        chest_tmpl.self_id = 13100;
        chest_tmpl.name = "ChestTerrMob".to_string();
        wd.npc_templates.insert(13100, Arc::new(chest_tmpl));
        wd.random_spawn_chests.push(RandomSpawnGroupDef {
            self_id: "random_spawn:terr_test".to_string(),
            maximum_npc: 2,
            bounds: bounds.clone(),
            candidates: vec![NpcSpawnDef {
                self_id: 13100,
                name: "ChestTerrMob".to_string(),
                coords: vec![],
                total: 2,
                respawn_sec: 60,
                bias_sec: 0,
                period: SpawnPeriod::Always,
            }],
        });
        let mut extra_tmpl = base_tmpl;
        extra_tmpl.self_id = 13101;
        extra_tmpl.name = "ExtraTerrMob".to_string();
        wd.npc_templates.insert(13101, Arc::new(extra_tmpl));
        let extra_areas = vec![crate::data_loader::NpcSpawnArea {
            self_id: "terr_extra".to_string(),
            bounds,
            spawns: vec![NpcSpawnDef {
                self_id: 13101,
                name: "ExtraTerrMob".to_string(),
                coords: vec![],
                total: 3,
                respawn_sec: 60,
                bias_sec: 0,
                period: SpawnPeriod::Always,
            }],
        }];

        // Positive control: without geodata, territory spawns fall back to max_z (-5302).
        let mut nw_none = NpcWorld::new(77);
        let mut hot_none = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut grid_none = SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        assert_eq!(
            spawn_initial_npcs_for_period_with_geodata(
                &wd,
                &mut nw_none,
                &mut hot_none,
                &mut grid_none,
                false,
                None,
            ),
            6
        );
        assert_eq!(
            spawn_extra_npc_areas_with_geodata(
                &extra_areas,
                &wd,
                &mut nw_none,
                &mut hot_none,
                &mut grid_none,
                None,
            ),
            3
        );
        for inst in nw_none.npcs.values() {
            assert_eq!(inst.home_z, -5302, "without geodata spawn must land at max_z");
        }

        // With geodata, initial, random_spawn, and extra territory spawns snap to floor_z (-5408).
        let (idx, bytes) =
            super::geodata::NativeGeodata::test_region_with_wall_block(-5408, -5000, 900, 900);
        let mut geo = super::geodata::NativeGeodata::new(std::path::PathBuf::new());
        geo.register_test_region(20, 18, idx, bytes).unwrap();
        let mut nw_geo = NpcWorld::new(77);
        let mut hot_geo = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut grid_geo = SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        assert_eq!(
            spawn_initial_npcs_for_period_with_geodata(
                &wd,
                &mut nw_geo,
                &mut hot_geo,
                &mut grid_geo,
                false,
                Some(&mut geo),
            ),
            6
        );
        assert_eq!(
            spawn_extra_npc_areas_with_geodata(
                &extra_areas,
                &wd,
                &mut nw_geo,
                &mut hot_geo,
                &mut grid_geo,
                Some(&mut geo),
            ),
            3
        );
        for inst in nw_geo.npcs.values() {
            assert_eq!(
                inst.home_z, -5408,
                "npc {} must ground to floor_z (-5408), got {}",
                inst.template.self_id, inst.home_z
            );
        }
    }

    #[test]
    fn catacomb_necropolis_initial_spawns_grounded_in_real_geodata() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let geo_dir = std::env::var_os("L2NODE_GEODATA_DIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| data_dir.join("Geodata"));
        // Real .l2j files are absent in CI checkouts; run whenever local geodata is available.
        if !geo_dir.join("21_21.l2j").is_file() {
            return;
        }
        let wd = LoadedWorldData::load_from_dir(&data_dir).expect("load real C4 world data");

        const CATACOMB_ANCHORS: &[(i32, i32, i32)] = &[
            (-41_564, 209_356, -5_088),
            (45_248, 124_352, -5_408),
            (110_848, 174_016, -5_432),
            (-22_224, 77_376, -5_168),
            (-52_784, 79_104, -4_736),
            (117_872, 132_800, -4_824),
            (82_688, 209_216, -5_432),
            (171_936, -17_600, -4_896),
            (42_590, 143_933, -5_376),
            (45_800, 170_296, -4_976),
            (77_250, 78_388, -5_120),
            (140_052, 79_682, -5_424),
            (-19_847, 13_500, -4_896),
            (113_505, 84_534, -6_536),
        ];

        let is_catacomb_instance = |inst: &NpcInstance| -> bool {
            let Some(bp) = inst.blueprint.as_ref() else {
                return false;
            };
            if bp.fixed_coord.is_some() || bp.bounds.is_empty() {
                return false;
            }
            let min_z = bp.bounds.iter().map(|b| b.min_z).min().unwrap_or(0);
            let n = bp.bounds.len() as i64;
            let cx = (bp.bounds.iter().map(|b| i64::from(b.loc_x)).sum::<i64>() / n) as i32;
            let cy = (bp.bounds.iter().map(|b| i64::from(b.loc_y)).sum::<i64>() / n) as i32;
            CATACOMB_ANCHORS.iter().any(|&(ax, ay, az)| {
                let dx = i64::from(cx - ax);
                let dy = i64::from(cy - ay);
                dx * dx + dy * dy <= 15_000_i64 * 15_000_i64 && (min_z - az).abs() <= 1_200
            })
        };
        let is_monk_1213_in_0525 = |inst: &NpcInstance| -> bool {
            inst.template.self_id == 1213
                && inst.home_x >= 46_202
                && inst.home_x <= 46_860
                && inst.home_y >= 121_973
                && inst.home_y <= 123_799
        };
        let summarize = |label: &str, nw: &NpcWorld, geo: &mut super::geodata::NativeGeodata| {
            let mut monk_dz = Vec::new();
            let mut cat_dz = Vec::new();
            let mut under_dz = Vec::new();
            for inst in nw.npcs.values() {
                let Some(bp) = inst.blueprint.as_ref() else {
                    continue;
                };
                if bp.fixed_coord.is_some() || bp.bounds.is_empty() {
                    continue;
                }
                let Some(fz) = geo.floor_z(inst.home_x, inst.home_y, inst.home_z) else {
                    continue;
                };
                let dz = inst.home_z - fz;
                let min_z = bp.bounds.iter().map(|b| b.min_z).min().unwrap_or(0);
                if is_monk_1213_in_0525(inst) {
                    monk_dz.push((inst.home_z, fz, dz));
                }
                if is_catacomb_instance(inst) {
                    cat_dz.push(dz.abs());
                }
                if min_z > -7_000 && min_z < -4_500 {
                    under_dz.push(dz.abs());
                }
            }
            cat_dz.sort_unstable();
            under_dz.sort_unstable();
            let stats = |v: &[i32]| -> (usize, usize, i32, i32, i32) {
                if v.is_empty() {
                    return (0, 0, 0, 0, 0);
                }
                let over32 = v.iter().filter(|&&d| d > 32).count();
                let p50 = v[v.len() / 2];
                let p95 = v[(v.len() * 95) / 100];
                let max = *v.last().unwrap();
                (v.len(), over32, p50, p95, max)
            };
            let cs = stats(&cat_dz);
            let us = stats(&under_dz);
            eprintln!(
                "[{label}] monk1213={:?} cat(n={}, >32={}, p50={}, p95={}, max={}) under(n={}, >32={}, p50={}, p95={}, max={})",
                monk_dz, cs.0, cs.1, cs.2, cs.3, cs.4, us.0, us.1, us.2, us.3, us.4
            );
            (monk_dz, cs, us)
        };

        let t_none = std::time::Instant::now();
        let mut nw_none = NpcWorld::new(2026);
        let mut hot_none = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut grid_none = SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let count_none = spawn_initial_npcs_for_period_with_geodata(
            &wd,
            &mut nw_none,
            &mut hot_none,
            &mut grid_none,
            false,
            None,
        );
        let elapsed_none_ms = t_none.elapsed().as_millis();

        let t_geo_new = std::time::Instant::now();
        let mut geo = super::geodata::NativeGeodata::new(geo_dir);
        let geo_new_ms = t_geo_new.elapsed().as_millis();
        let t_geo = std::time::Instant::now();
        let mut nw_geo = NpcWorld::new(2026);
        let mut hot_geo = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut grid_geo = SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let count_geo = spawn_initial_npcs_for_period_with_geodata(
            &wd,
            &mut nw_geo,
            &mut hot_geo,
            &mut grid_geo,
            false,
            Some(&mut geo),
        );
        let elapsed_geo_ms = t_geo.elapsed().as_millis();
        eprintln!(
            "spawn_timing: none_ms={elapsed_none_ms} (n={count_none}) geo_new_ms={geo_new_ms} geo_spawn_ms={elapsed_geo_ms} (n={count_geo})"
        );

        let (monk_before, cat_before, under_before) = summarize("before_none", &nw_none, &mut geo);
        let (monk_after, cat_after, under_after) = summarize("after_geo", &nw_geo, &mut geo);

        assert!(!monk_before.is_empty(), "expected NPC 1213 in c4_terr_0525");
        assert!(
            monk_before.iter().all(|&(_, _, dz)| dz > 32),
            "positive control: without geodata NPC 1213 must spawn >32u mid-air: {monk_before:?}"
        );
        assert!(
            cat_before.1 > 0 && under_before.1 > 0,
            "positive control: without geodata Catacomb/Necropolis mobs must spawn >32u mid-air"
        );
        assert_eq!(monk_after.len(), monk_before.len());
        assert!(
            monk_after.iter().all(|&(_, _, dz)| dz.abs() <= 32),
            "with geodata NPC 1213 in c4_terr_0525 must ground within 32u: {monk_after:?}"
        );
        assert!(
            cat_after.0 > 0 && cat_after.1 == 0,
            "with geodata all Catacomb/Necropolis territory spawns must ground within 32u: {cat_after:?}, under={under_after:?}"
        );
    }
}
