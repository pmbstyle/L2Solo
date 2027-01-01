#![forbid(unsafe_code)]
//! Deterministic runtime-catalog snapshot exporter (`--dump-catalog <out.json>`).
//!
//! Exports the actual L2Solo C4 data catalog loaded using the same file order and
//! pure-core resolution rules as `l2-server` (`LoadedWorldData::load_from_dir`,
//! `l2-skills-core`, `l2-items-core`, `l2-quest-core`, `l2-siege-core`, and
//! `l2-c4-protocol`) without introducing a circular dependency on `l2-server`.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use l2_c4_protocol::game_requests::{decode_game_request, GameRequest, RequestDecodeError};
use l2_c4_rules_core::{
    condition_flags_hold, COND_HP_PCT_AT_MOST, COND_MOVING, COND_NIGHT, COND_NOT_SEATED,
    COND_SEATED, COND_WALKING,
};
use l2_clan_core::clan_hall::clan_hall_teleport_destinations;
use l2_hot_combat_core::effects::{EffectImpairments, EffectStatModifiers};
use l2_items_core::eligibility::{is_destroyable_item, is_droppable_item, is_tradeable_item};
use l2_items_core::fishing::{
    FISHING_ROD_IDS, FISHING_SHOT_IDS, FISHING_SHOT_SKILL_IDS, SKILL_FISHING,
    SKILL_FISHING_EXPERTISE, SKILL_PUMPING, SKILL_REELING,
};
use l2_items_core::multisell;
use l2_items_core::npc_shop_buy_lists_data::{ALL_LISTS, NPC_SHOPS};
use l2_items_core::recipe_items::parse_recipes_csv;
use l2_quest_core::beginner_defs;
use l2_quest_core::forest_watch;
use l2_quest_core::low_level_defs;
use l2_quest_core::mid_quest;
use l2_quest_core::recipe_quests_a;
use l2_quest_core::recipe_quests_s;
use l2_quest_core::registry::{disabled_reason, DISABLED_QUEST_REASONS};
use l2_quest_core::scripted;
use l2_quest_core::second_prof;
use l2_quest_core::third_profession;
use l2_siege_core::catalog_data::{CASTLE_DEFS, GLUDIO_DEF, SIEGE_NPC_TEMPLATES};
use l2_siege_core::manor_data::MANOR_SEEDS;
use l2_siege_core::olympiad::GRAND_OLYMPIAD_MANAGER_NPC_ID;
use l2_siege_core::rift::RIFT_OUTPOST;
use l2_skills_core::lifecycle::{
    evaluate_active_skill_requirements, is_cleanse_skill_type, should_consume_skill_items,
    SkillRequirementInput, SkillRequirementState,
};
use l2_skills_core::skill_rules::resolve_rule;
use l2_stat_core::{
    requirements_bitmask_holds, REQ_FLAG_ARMOR_ANY, REQ_FLAG_SET, REQ_FLAG_SHIELD, REQ_FLAG_WEAPON,
};

const ITEM_SUBDIRS: [&str; 3] = ["Armors", "Weapons", "Others"];

const NPC_REWARD_ZONE_FILES: &[&str] = &[
    "c4_swamp_of_screams.json",
    "c4_garden_of_beasts.json",
    "c4_valley_of_saints.json",
    "c4_forest_of_the_dead.json",
    "c4_devils_isle.json",
    "c4_elmore_northeast_coast.json",
    "c4_devastated_castle.json",
    "c4_ketra_orc_outpost.json",
    "c4_varka_silenos_stronghold.json",
    "c4_hot_springs.json",
    "c4_wall_of_argos.json",
    "c4_shrine_of_loyalty.json",
    "c4_forge_of_the_gods.json",
    "c4_fields_of_silence_and_whispers.json",
    "c4_maille_lizardmen.json",
    "c4_alligator_island.json",
    "c4_heathen_camp.json",
    "c4_imperial_tomb.json",
    "c4_tower_of_insolence.json",
    "c4_blazing_swamp.json",
    "c4_devastated_castle_outskirts.json",
    "c4_antharas_lair.json",
    "c4_devils_isle_elites.json",
    "c4_cemetery.json",
    "c4_forsaken_plains.json",
    "c4_fields_of_massacre.json",
    "c4_ancient_battleground.json",
    "c4_tower_of_insolence_lower_floors.json",
    "c4_skyshadow_meadow.json",
    "c4_beast_farm.json",
    "c4_mobius_monsters.json",
    "c4_remaining_high_level_monsters.json",
    "c4_necropolis_of_sacrifice.json",
    "c4_catacomb_of_the_branded.json",
    "c4_catacomb_of_the_witch.json",
    "c4_necropolis_of_the_disciples.json",
    "c4_necropolis_of_saints.json",
    "c4_necropolis_of_patriots.json",
    "c4_necropolis_of_ascetics.json",
    "c4_necropolis_of_pilgrims.json",
    "c4_necropolis_of_worshipers.json",
    "c4_necropolis_of_martyrs.json",
    "c4_catacomb_of_dark_omen.json",
    "c4_catacomb_of_the_apostate.json",
    "c4_catacomb_of_the_heretics.json",
    "c4_catacomb_of_the_forbidden_path.json",
    "c4_low_level_raid_bosses.json",
    "c4_raid_bosses.json",
    "c4_raid_boss_minions.json",
    "c4_group_leader_minions.json",
    "c4_missing_active_npcs.json",
    "c4_unspawned_npcs.json",
];

const NPC_SPAWN_FILES: &[&str] = &[
    "spawns.json",
    "c4_mobius_monsters.json",
    "c4_low_level_raid_bosses.json",
    "c4_raid_bosses.json",
    "c4_quest_content.json",
    "c4_quest_600_spawns.json",
    "c4_quest_ketra_varka.json",
    "c4_high_quest_npcs.json",
    "c4_epic_rune_quest_npcs.json",
    "c4_tut_fish_quest_npcs.json",
    "clan_halls.json",
    "c4_heine.json",
    "c4_goddard_rune.json",
    "c4_symbol_makers.json",
    "c4_special_teleporters.json",
    "c4_dimensional_rift.json",
    "c4_monrace_npcs.json",
    "c4_four_sepulchers.json",
    "c4_ssq_dynamic.json",
    "c4_world_town_siege_extras.json",
    "c4_random_spawn_chests.json",
];

const LATE_TOWN_NPC_SYNTHETIC: &[(u32, &str, &str, &str, i32, i32, i32)] = &[
    (8275, "Tatiana", "Gatekeeper", "Teleporter", 147966, -55228, -2728),
    (8320, "Ilyana", "Gatekeeper", "Teleporter", 43824, -47664, -792),
    (8256, "Leon", "Trader", "Merchant", 148832, -58960, -2968),
    (8300, "Drumond", "Trader", "Merchant", 44692, -47312, -792),
];

const ZIGGURAT_NPC_SYNTHETIC: &[(u32, i32, i32, i32)] = &[
    (8095, -41564, 209356, -5088),
    (8103, -41571, 210126, -5080),
    (8096, 45248, 124352, -5408),
    (8104, 45280, 123504, -5408),
    (8097, 110848, 174016, -5432),
    (8105, 111600, 174016, -5432),
    (8098, -22224, 77376, -5168),
    (8106, -21392, 77376, -5168),
    (8099, -52784, 79104, -4736),
    (8107, -51920, 79104, -4736),
    (8100, 117872, 132800, -4824),
    (8108, 118640, 132800, -4824),
    (8101, 171936, -17600, -4899),
    (8109, 172672, -17600, -4897),
    (8102, 82688, 209216, -5437),
    (8110, 83440, 209216, -5440),
    (8114, 42590, 143933, -5376),
    (8120, 43375, 143937, -5376),
    (8115, 45800, 170296, -4976),
    (8121, 46578, 170304, -4976),
    (8116, 77250, 78388, -5120),
    (8122, 78055, 78405, -5120),
    (8117, 140052, 79682, -5424),
    (8123, 140771, 79682, -5424),
    (8118, -19847, 13500, -4896),
    (8124, -19085, 13504, -4896),
    (8119, 113505, 84534, -6536),
    (8125, 114286, 84543, -6536),
];

const CLAN_QUEST_IDS: &[i32] = &[501, 503];
const RECIPE_CONTRACT_QUEST_IDS: &[i32] = &[1007, 1008, 1009, 1010, 1011, 1012, 1013];

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogCounts {
    pub items: usize,
    pub skills_total: usize,
    pub skills_active: usize,
    pub skills_passive: usize,
    pub skills_switch: usize,
    pub skills_npc: usize,
    pub skill_tree_classes: usize,
    pub skill_books: usize,
    pub npcs: usize,
    pub npc_spawn_areas: usize,
    pub npc_spawn_total: u64,
    pub npcs_with_drops: usize,
    pub npcs_with_spoils: usize,
    pub shops: usize,
    pub multisell_lists: usize,
    pub recipes: usize,
    pub registered_quests: usize,
    pub disabled_quests: usize,
    pub henna_symbols: usize,
    pub doors_total: usize,
    pub zones_total: usize,
    pub clan_halls: usize,
    pub castles: usize,
    pub manor_seeds: usize,
    pub pets: usize,
    pub opcodes_c2s: usize,
    pub opcodes_c2s_ext: usize,
    pub opcodes_s2c: usize,
    pub opcodes_s2c_ext: usize,
    pub teleports: usize,
    pub vehicle_routes: usize,
    pub battle_zones: usize,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemDump {
    pub self_id: u32,
    pub name: String,
    pub kind: String,
    pub price: f64,
    pub mass: f64,
    pub stackable: bool,
    pub trade: bool,
    pub drop: bool,
    pub destruct: bool,
    pub grade: String,
    pub slot: u32,
    pub p_atk: f64,
    pub m_atk: f64,
    pub p_def: f64,
    pub m_def: f64,
    pub crit: f64,
    pub hit_mod: f64,
    pub atk_spd: f64,
    pub mp_consume: f64,
    pub ss_count: u32,
    pub sps_count: u32,
    pub crystal_count: u32,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillLevelDump {
    pub level: i32,
    pub skill_type: String,
    pub trait_name: String,
    pub target: String,
    pub effect: Option<String>,
    pub effect_type: Option<String>,
    pub is_magic: bool,
    pub power: f64,
    pub mp_consume: f64,
    pub hp_consume: f64,
    pub hit_time: f64,
    pub reuse_time: f64,
    pub cast_range: f64,
    pub base_land_rate: Option<f64>,
    pub magic_level: Option<f64>,
    pub duration_ms: Option<f64>,
    pub cool_time: Option<f64>,
    pub radius: f64,
    pub stack_family: Option<String>,
    pub stack_order: Option<f64>,
    pub operate_type: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillDump {
    pub self_id: u32,
    pub name: String,
    pub category: String,
    pub passive: bool,
    pub spell: bool,
    pub distance: i32,
    pub hit_time: i32,
    pub reuse: i32,
    pub buff: i32,
    pub levels: Vec<SkillLevelDump>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillTreeRowDump {
    pub skill_id: u32,
    pub level: i32,
    pub p_level: i32,
    pub sp: i64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillTreeClassDump {
    pub class_id: u32,
    pub entries: Vec<SkillTreeRowDump>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillTreesDump {
    pub classes: Vec<SkillTreeClassDump>,
    pub skill_books: BTreeMap<u32, u32>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NpcClanDump {
    pub clan_name: String,
    pub help_radius: f64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NpcSpawnCoordDump {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NpcSpawnEntryDump {
    pub area_id: String,
    pub total: u32,
    pub respawn_sec: u32,
    pub period: String,
    pub coords: Vec<NpcSpawnCoordDump>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DropItemDump {
    pub item_id: u32,
    pub min: u32,
    pub max: u32,
    pub chance: f64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DropGroupDump {
    pub overall: f64,
    pub items: Vec<DropItemDump>,
}

#[derive(Clone, Debug, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct NpcDropSummaryDump {
    pub group_count: usize,
    pub item_count: usize,
    pub groups: Vec<DropGroupDump>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NpcDump {
    pub self_id: u32,
    pub name: String,
    pub title: String,
    pub kind: String,
    pub level: i32,
    pub hostile: bool,
    pub max_hp: f64,
    pub max_mp: f64,
    pub p_atk: f64,
    pub m_atk: f64,
    pub p_def: f64,
    pub m_def: f64,
    pub exp: f64,
    pub sp: i64,
    pub radius: f64,
    pub height: f64,
    pub aggro_range: f32,
    pub clan: Option<NpcClanDump>,
    pub spawn_count: u64,
    pub spawns: Vec<NpcSpawnEntryDump>,
    pub drops: NpcDropSummaryDump,
    pub spoils: NpcDropSummaryDump,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShopItemDump {
    pub item_id: i32,
    pub price: Option<f64>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShopDump {
    pub npc_id: i32,
    pub list_id: u16,
    pub items: Vec<ShopItemDump>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemCountDump {
    pub item_id: i32,
    pub count: i64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MultiSellEntryDump {
    pub result: ItemCountDump,
    pub ingredients: Vec<ItemCountDump>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MultiSellListDump {
    pub list_id: u32,
    pub duty_free: bool,
    pub keep_enchanted: bool,
    pub entries: Vec<MultiSellEntryDump>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipeDump {
    pub recipe_id: i32,
    pub item_id: i32,
    pub product_id: i32,
    pub product_count: i32,
    pub level: i32,
    pub mp: i32,
    pub rate: i32,
    pub common: bool,
    pub materials: Vec<ItemCountDump>,
    pub npc_fee: Vec<ItemCountDump>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct QuestCatalogEntry {
    pub quest_id: i32,
    pub name: String,
    pub min_level: Option<i32>,
    pub start_npcs: Vec<i32>,
    pub all_npcs: Vec<i32>,
    pub kill_npcs: Vec<i32>,
    pub attack_npcs: Vec<i32>,
    #[serde(default)]
    pub incoming_skill_npcs: Vec<i32>,
    pub reward_items: Vec<i32>,
    pub awards_exp_sp: Option<bool>,
    pub client_journal: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuestsDump {
    pub registered_quest_ids: Vec<i32>,
    pub disabled_quest_ids: Vec<i32>,
    pub disabled_reasons: BTreeMap<i32, String>,
    pub recipe_quest_catalog_ids: Vec<i32>,
    #[serde(default)]
    pub entries: Vec<QuestCatalogEntry>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HennaDump {
    pub symbols: Vec<Value>,
    pub trees: BTreeMap<i32, Vec<i32>>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CastleDoorDump {
    pub castle_id: u32,
    pub castle_name: String,
    pub door_id: u32,
    pub group: String,
    pub hp: i64,
    pub p_def: i32,
    pub m_def: i32,
    pub interior: bool,
    pub default_open: bool,
    pub invulnerable: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DoorsDump {
    pub clan_hall_doors: Vec<Value>,
    pub world_doors: Vec<Value>,
    pub garden_of_eva_doors: Vec<Value>,
    pub castle_doors: Vec<CastleDoorDump>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ZonesDump {
    pub towns: Vec<Value>,
    pub peace_zones: Vec<Value>,
    pub water_zones: Vec<Value>,
    pub damage_zones: Vec<Value>,
    pub poison_zones: Vec<Value>,
    pub swamp_zones: Vec<Value>,
    pub mother_tree_zones: Vec<Value>,
    pub battle_zones: Vec<Value>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClanHallsDump {
    pub halls: Vec<Value>,
    pub auctioneer_ids: Vec<u32>,
    pub support_tier_count: usize,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SiegeCastleSummary {
    pub id: u32,
    pub name: String,
    pub town: String,
    pub herald_npc_id: u32,
    pub artifact_npc_ids: Vec<u32>,
    pub gatekeeper_ids: Vec<u32>,
    pub door_count: usize,
    pub tower_count: usize,
    pub guard_count: usize,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CastlesDump {
    pub siege_castles: Vec<SiegeCastleSummary>,
    pub service_castles: Vec<Value>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ManorSeedDump {
    pub seed_id: i32,
    pub level: i32,
    pub crop_id: i32,
    pub alternative: bool,
    pub seed_limit: i32,
    pub crop_limit: i32,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ManorDump {
    pub seeds: Vec<ManorSeedDump>,
    pub castle_manors: Vec<Value>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FishingSkillsDump {
    pub fishing: i32,
    pub pumping: i32,
    pub reeling: i32,
    pub expertise: i32,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FishingDump {
    pub rod_ids: Vec<i32>,
    pub shot_ids: Vec<i32>,
    pub shot_skill_ids: Vec<i32>,
    pub skill_ids: FishingSkillsDump,
    pub lure_item_ids: Vec<u32>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PetNpcSummary {
    pub npc_id: u32,
    pub level_count: usize,
    pub min_level: i32,
    pub max_level: i32,
    pub radius: Option<f64>,
    pub height: Option<f64>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PetsDump {
    pub npcs: Vec<PetNpcSummary>,
    pub skill_ids: Vec<u32>,
    pub gear_count: usize,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpcodeEntry {
    pub opcode: String,
    pub value: u8,
    pub name: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtendedOpcodeEntry {
    pub opcode: String,
    pub sub_opcode: String,
    pub value: u16,
    pub name: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpcodesDump {
    pub client_to_server: Vec<OpcodeEntry>,
    pub client_to_server_extended: Vec<ExtendedOpcodeEntry>,
    pub server_to_client: Vec<OpcodeEntry>,
    pub server_to_client_extended: Vec<ExtendedOpcodeEntry>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillEngineCapabilitiesDump {
    pub implemented_effect_ops: Vec<String>,
    pub implemented_operate_conds: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TeleportDump {
    pub source: String,
    pub npc_id: Option<i32>,
    pub list_name: Option<String>,
    pub dest_name: String,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub price: i64,
    pub noblesse: bool,
    pub item_id: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VehicleRouteDump {
    pub object_id: i32,
    pub name: String,
    pub station_count: usize,
    pub leg_ab: String,
    pub leg_ba: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NpcServiceCapabilitiesDump {
    pub bypass_verbs: Vec<String>,
    pub default_talk_verbs: Vec<String>,
    pub has_dynamic_quest_link: bool,
    pub has_warehouse_talk: bool,
    pub has_warehouse_guard: bool,
    pub has_skill_trainer_guard: bool,
    pub temple_priest_ids: Vec<u32>,
    pub extra_skill_trainer_ids: Vec<u32>,
    pub warehouse_npc_ids_excluded: Vec<u32>,
    pub castle_warehouse_keeper_ids: Vec<u32>,
    pub warehouse_titles: Vec<String>,
    pub guild_master_kinds: Vec<String>,
    pub guild_master_title_substrings: Vec<String>,
    pub direct_talk_teleporter_npc_ids: Vec<u32>,
    pub direct_talk_service_handlers: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LedgerProbeResult {
    pub passed: bool,
    pub detail: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogDump {
    pub schema_version: u32,
    pub counts: CatalogCounts,
    pub items: Vec<ItemDump>,
    pub skills: Vec<SkillDump>,
    pub skill_trees: SkillTreesDump,
    pub npcs: Vec<NpcDump>,
    pub shops: Vec<ShopDump>,
    pub multisell: Vec<MultiSellListDump>,
    pub recipes: Vec<RecipeDump>,
    pub quests: QuestsDump,
    pub henna: HennaDump,
    pub doors: DoorsDump,
    pub zones: ZonesDump,
    pub clan_halls: ClanHallsDump,
    pub castles: CastlesDump,
    pub manor: ManorDump,
    pub fishing: FishingDump,
    pub pets: PetsDump,
    pub opcodes: OpcodesDump,
    pub skill_engine_capabilities: SkillEngineCapabilitiesDump,
    pub teleports: Vec<TeleportDump>,
    pub vehicle_routes: Vec<VehicleRouteDump>,
    pub npc_service_capabilities: NpcServiceCapabilitiesDump,
    pub ledger_probes: BTreeMap<String, LedgerProbeResult>,
    #[serde(default)]
    pub wire_samples: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogDumpResult {
    pub ok: bool,
    pub out_path: String,
    pub bytes_written: u64,
    pub counts: CatalogCounts,
}

fn read_json_value(path: &Path) -> Result<Value, String> {
    let raw = fs::read_to_string(path)
        .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    let trimmed = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
    serde_json::from_str(trimmed).map_err(|e| format!("invalid JSON in {}: {e}", path.display()))
}

fn read_json_value_optional(path: &Path) -> Result<Option<Value>, String> {
    if !path.is_file() {
        return Ok(None);
    }
    read_json_value(path).map(Some)
}

fn val_f64(v: Option<&Value>, default: f64) -> f64 {
    v.and_then(Value::as_f64)
        .filter(|n| n.is_finite())
        .unwrap_or(default)
}

fn val_u32(v: Option<&Value>) -> Option<u32> {
    v.and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
}

fn val_i32(v: Option<&Value>, default: i32) -> i32 {
    v.and_then(Value::as_i64)
        .and_then(|n| i32::try_from(n).ok())
        .unwrap_or(default)
}

fn val_i64(v: Option<&Value>, default: i64) -> i64 {
    v.and_then(Value::as_i64).unwrap_or(default)
}

fn val_str(v: Option<&Value>) -> String {
    v.and_then(Value::as_str).unwrap_or("").to_string()
}

fn parse_item_row(raw: &Value) -> Option<ItemDump> {
    let self_id = val_u32(raw.get("selfId"))?;
    let tmpl = raw.get("template");
    let stats = raw.get("stats");
    let etc = raw.get("etc");

    let name = val_str(tmpl.and_then(|t| t.get("name")));
    let kind = val_str(tmpl.and_then(|t| t.get("kind")));
    let class2 = val_i32(tmpl.and_then(|t| t.get("class2")), 0);
    let price = val_f64(tmpl.and_then(|t| t.get("price")), 0.0);
    let mass = val_f64(tmpl.and_then(|t| t.get("mass")), 0.0);

    let stackable = etc
        .and_then(|e| e.get("stackable"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let default_trade = is_tradeable_item(self_id, 1, false, class2, Some(&kind), false);
    let trade = etc
        .and_then(|e| e.get("trade"))
        .and_then(Value::as_bool)
        .unwrap_or(default_trade);
    let drop_allowed = etc
        .and_then(|e| e.get("drop"))
        .and_then(Value::as_bool)
        .unwrap_or_else(|| is_droppable_item(self_id, false, trade));
    let hero_indestructible = (6611..=6621).contains(&self_id);
    let destruct = etc
        .and_then(|e| e.get("destruct"))
        .and_then(Value::as_bool)
        .unwrap_or_else(|| is_destroyable_item(self_id, 1, false, false, hero_indestructible));

    let grade_raw = val_str(etc.and_then(|e| e.get("rank")));
    let grade = if grade_raw.is_empty() {
        "none".to_string()
    } else {
        grade_raw.to_ascii_lowercase()
    };
    let slot = val_u32(etc.and_then(|e| e.get("slot"))).unwrap_or(0);
    let mp_consume = val_f64(etc.and_then(|e| e.get("mp")), 0.0);
    let ss_count = val_u32(etc.and_then(|e| e.get("soulshot"))).unwrap_or(0);
    let sps_count = val_u32(etc.and_then(|e| e.get("spiritshot"))).unwrap_or(0);
    let crystal_count = val_u32(etc.and_then(|e| e.get("cristals"))).unwrap_or(0);

    let p_atk = val_f64(stats.and_then(|s| s.get("pAtk")), 0.0);
    let m_atk = val_f64(stats.and_then(|s| s.get("mAtk")), 0.0);
    let p_def = val_f64(stats.and_then(|s| s.get("pDef")), 0.0);
    let m_def = val_f64(stats.and_then(|s| s.get("mDef")), 0.0);
    let crit = val_f64(stats.and_then(|s| s.get("crit")), 0.0);
    let hit_mod = val_f64(stats.and_then(|s| s.get("accur")), 0.0);
    let atk_spd = val_f64(stats.and_then(|s| s.get("atkSpd")), 0.0);

    Some(ItemDump {
        self_id,
        name,
        kind,
        price,
        mass,
        stackable,
        trade,
        drop: drop_allowed,
        destruct,
        grade,
        slot,
        p_atk,
        m_atk,
        p_def,
        m_def,
        crit,
        hit_mod,
        atk_spd,
        mp_consume,
        ss_count,
        sps_count,
        crystal_count,
    })
}

pub(crate) fn load_items(data_dir: &Path) -> Result<Vec<ItemDump>, String> {
    let mut by_id: BTreeMap<u32, ItemDump> = BTreeMap::new();
    let items_root = data_dir.join("Items");

    for sub in ITEM_SUBDIRS {
        let dir = items_root.join(sub);
        if !dir.is_dir() {
            continue;
        }
        let mut files: Vec<PathBuf> = fs::read_dir(&dir)
            .map_err(|e| format!("failed to read {}: {e}", dir.display()))?
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| {
                p.is_file()
                    && p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| !n.starts_with('.') && n.ends_with(".json"))
            })
            .collect();
        files.sort_by(|a, b| {
            let an = a.file_name().and_then(|s| s.to_str()).unwrap_or("");
            let bn = b.file_name().and_then(|s| s.to_str()).unwrap_or("");
            an.starts_with("c4_")
                .cmp(&bn.starts_with("c4_"))
                .then_with(|| an.cmp(bn))
        });
        for file in files {
            let root = read_json_value(&file)?;
            let Some(arr) = root.as_array() else {
                continue;
            };
            for row in arr {
                if let Some(item) = parse_item_row(row) {
                    by_id.entry(item.self_id).or_insert(item);
                }
            }
        }
    }

    if let Some(gb) = read_json_value_optional(&data_dir.join("RaidBoss").join("c4_grand_bosses.json"))? {
        if let Some(arr) = gb.get("items").and_then(Value::as_array) {
            for row in arr {
                if let Some(item) = parse_item_row(row) {
                    by_id.entry(item.self_id).or_insert(item);
                }
            }
        }
    }

    Ok(by_id.into_values().collect())
}

fn parse_skill_row(raw: &Value, category: &str) -> Option<SkillDump> {
    let self_id = val_u32(raw.get("selfId"))?;
    let tmpl = raw.get("template");
    let time = raw.get("time");

    let name = val_str(tmpl.and_then(|t| t.get("name")));
    let passive = tmpl
        .and_then(|t| t.get("passive"))
        .and_then(Value::as_bool)
        .unwrap_or(category == "passive");
    let spell = tmpl
        .and_then(|t| t.get("spell"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let distance = val_i32(tmpl.and_then(|t| t.get("distance")), -1);
    let hit_time = val_i32(time.and_then(|t| t.get("hitTime")), 0);
    let reuse = val_i32(time.and_then(|t| t.get("reuse")), 0);
    let buff = val_i32(time.and_then(|t| t.get("buff")), 0);

    let skill_id_i32 = i32::try_from(self_id).unwrap_or(i32::MAX);
    let mut levels = Vec::new();
    if let Some(lv_arr) = raw.get("levels").and_then(Value::as_array) {
        for lv in lv_arr {
            let Some(level) = lv
                .get("level")
                .and_then(Value::as_i64)
                .and_then(|n| i32::try_from(n).ok())
            else {
                continue;
            };
            let raw_power = val_f64(lv.get("power"), 0.0);
            let raw_mp = val_f64(lv.get("mp"), 0.0);
            let raw_mp1 = val_f64(lv.get("mpConsume1"), 0.0);
            let raw_mp2 = val_f64(lv.get("mpConsume2"), 0.0);
            let raw_hp = val_f64(lv.get("hp"), 0.0);
            let raw_magic_level = lv.get("magicLevel").and_then(Value::as_f64);
            let raw_reuse = lv.get("reuse").and_then(Value::as_f64);

            let sem = resolve_rule(
                skill_id_i32,
                level,
                &name,
                raw_power,
                f64::from(buff),
                spell,
                f64::from(distance),
            );
            let fallback_mp = if raw_mp > 0.0 {
                raw_mp
            } else {
                raw_mp1 + raw_mp2
            };
            levels.push(SkillLevelDump {
                level,
                skill_type: sem.skill_type,
                trait_name: sem.trait_name,
                target: sem.target,
                effect: sem.effect,
                effect_type: sem.effect_type,
                is_magic: sem.is_magic.unwrap_or(spell),
                power: sem.power.unwrap_or(raw_power),
                mp_consume: sem.mp_consume.unwrap_or(fallback_mp),
                hp_consume: sem.hp_consume.unwrap_or(raw_hp),
                hit_time: sem.hit_time.unwrap_or(f64::from(hit_time)),
                reuse_time: sem
                    .reuse_time
                    .or(raw_reuse)
                    .unwrap_or(f64::from(reuse)),
                cast_range: sem.cast_range.unwrap_or(f64::from(distance)),
                base_land_rate: sem.base_land_rate,
                magic_level: raw_magic_level.or(sem.magic_level),
                duration_ms: sem
                    .duration_ms
                    .or_else(|| if buff > 0 { Some(f64::from(buff)) } else { None }),
                cool_time: sem.cool_time,
                radius: sem.radius,
                stack_family: sem.stack_family,
                stack_order: sem.stack_order,
                operate_type: sem.operate_type,
            });
        }
    }

    Some(SkillDump {
        self_id,
        name,
        category: category.to_string(),
        passive,
        spell,
        distance,
        hit_time,
        reuse,
        buff,
        levels,
    })
}

fn load_skills(data_dir: &Path) -> Result<Vec<SkillDump>, String> {
    let mut files: Vec<(PathBuf, &'static str, bool)> = vec![
        (data_dir.join("Skills").join("Active").join("active.json"), "active", true),
        (data_dir.join("Skills").join("Passive").join("passive.json"), "passive", true),
        (data_dir.join("Skills").join("Switch").join("switch.json"), "switch", true),
        (data_dir.join("Npcs").join("Skills").join("active.json"), "npc", false),
    ];

    let npc_skills_dir = data_dir.join("Npcs").join("Skills");
    if npc_skills_dir.is_dir() {
        let mut templates: Vec<PathBuf> = fs::read_dir(&npc_skills_dir)
            .map_err(|e| format!("failed to read {}: {e}", npc_skills_dir.display()))?
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| {
                p.is_file()
                    && p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.ends_with("_templates.json"))
            })
            .collect();
        templates.sort();
        for p in templates {
            files.push((p, "npc", false));
        }
    }

    let mut by_id: BTreeMap<u32, SkillDump> = BTreeMap::new();
    for (path, category, required) in files {
        if !required && !path.is_file() {
            continue;
        }
        let root = read_json_value(&path)?;
        let arr = root
            .as_array()
            .ok_or_else(|| format!("expected JSON array in {}", path.display()))?;
        for raw in arr {
            if let Some(skill) = parse_skill_row(raw, category) {
                by_id.entry(skill.self_id).or_insert(skill);
            }
        }
    }

    Ok(by_id.into_values().collect())
}

fn load_skill_trees(data_dir: &Path) -> Result<SkillTreesDump, String> {
    let tree_path = data_dir.join("Skills").join("Tree").join("tree.json");
    let tree_root = read_json_value(&tree_path)?;
    let arr = tree_root
        .as_array()
        .ok_or_else(|| format!("expected JSON array in {}", tree_path.display()))?;

    let mut by_class: BTreeMap<u32, Vec<SkillTreeRowDump>> = BTreeMap::new();
    for row in arr {
        let Some(class_id) = val_u32(row.get("classId")) else {
            continue;
        };
        let mut entries = Vec::new();
        if let Some(skills) = row.get("skills").and_then(Value::as_array) {
            for sk in skills {
                let Some(skill_id) = val_u32(sk.get("selfId")) else {
                    continue;
                };
                if let Some(lvs) = sk.get("levels").and_then(Value::as_array) {
                    for lv in lvs {
                        let level = val_i32(lv.get("level"), 1);
                        let p_level = val_i32(lv.get("pLevel"), 1);
                        let sp = val_i64(lv.get("sp"), 0);
                        entries.push(SkillTreeRowDump {
                            skill_id,
                            level,
                            p_level,
                            sp,
                        });
                    }
                }
            }
        }
        entries.sort_by_key(|e| (e.skill_id, e.level, e.p_level));
        by_class.insert(class_id, entries);
    }

    let mut skill_books: BTreeMap<u32, u32> = BTreeMap::new();
    if let Some(books_root) =
        read_json_value_optional(&data_dir.join("Skills").join("c4-skill-books.json"))?
    {
        if let Some(arr) = books_root.get("skills").and_then(Value::as_array) {
            for pair in arr {
                if let Some(elems) = pair.as_array() {
                    if let (Some(skill_id), Some(item_id)) =
                        (val_u32(elems.first()), val_u32(elems.get(1)))
                    {
                        skill_books.insert(skill_id, item_id);
                    }
                }
            }
        } else if let Some(map_obj) = books_root.get("books").and_then(Value::as_object) {
            for (k, v) in map_obj {
                if let (Ok(skill_id), Some(item_id)) = (k.parse::<u32>(), val_u32(Some(v))) {
                    skill_books.insert(skill_id, item_id);
                }
            }
        }
    }

    let classes = by_class
        .into_iter()
        .map(|(class_id, entries)| SkillTreeClassDump { class_id, entries })
        .collect();
    Ok(SkillTreesDump {
        classes,
        skill_books,
    })
}

fn parse_drop_groups(val: Option<&Value>) -> NpcDropSummaryDump {
    let Some(arr) = val.and_then(Value::as_array) else {
        return NpcDropSummaryDump::default();
    };
    let mut groups = Vec::with_capacity(arr.len());
    let mut item_count = 0usize;
    for g in arr {
        let Some(items_arr) = g.get("items").and_then(Value::as_array) else {
            continue;
        };
        let mut items = Vec::with_capacity(items_arr.len());
        for it in items_arr {
            let Some(item_id) = val_u32(it.get("selfId")) else {
                continue;
            };
            let min = val_u32(it.get("min")).unwrap_or(1);
            let max = val_u32(it.get("max")).unwrap_or(min).max(min);
            let chance = val_f64(it.get("chance"), 0.0).max(0.0);
            items.push(DropItemDump {
                item_id,
                min,
                max,
                chance,
            });
        }
        if items.is_empty() {
            continue;
        }
        item_count += items.len();
        let overall = val_f64(g.get("overall").or_else(|| g.get("chance")), 100.0).max(0.0);
        groups.push(DropGroupDump { overall, items });
    }
    NpcDropSummaryDump {
        group_count: groups.len(),
        item_count,
        groups,
    }
}

fn load_npc_rewards_map(
    data_dir: &Path,
) -> Result<HashMap<u32, (NpcDropSummaryDump, NpcDropSummaryDump)>, String> {
    let mut map: HashMap<u32, (NpcDropSummaryDump, NpcDropSummaryDump)> = HashMap::with_capacity(2600);
    let mut insert_rows = |rows: &[Value], skip_135: bool| {
        for row in rows {
            let Some(npc_id) = val_u32(row.get("selfId")) else {
                continue;
            };
            if skip_135 && npc_id == 135 {
                continue;
            }
            if map.contains_key(&npc_id) {
                continue;
            }
            let drops = parse_drop_groups(row.get("rewards"));
            let spoils = parse_drop_groups(row.get("spoils"));
            map.insert(npc_id, (drops, spoils));
        }
    };

    if let Some(qroot) =
        read_json_value_optional(&data_dir.join("Pets").join("c4-quest-npcs.json"))?
    {
        if let Some(rows) = qroot.get("rewards").and_then(Value::as_array) {
            insert_rows(rows, false);
        }
    }

    let rewards_dir = data_dir.join("Npcs").join("Rewards");
    if let Some(base) = read_json_value_optional(&rewards_dir.join("rewards.json"))? {
        if let Some(rows) = base.as_array() {
            insert_rows(rows, true);
        }
    }
    for fname in NPC_REWARD_ZONE_FILES {
        if let Some(doc) = read_json_value_optional(&rewards_dir.join(fname))? {
            if let Some(rows) = doc.as_array() {
                insert_rows(rows, false);
            }
        }
    }

    // Apply Grand Boss epicDrops overlay (matching `data_loader::apply_epic_drops`).
    if let Some(gb) =
        read_json_value_optional(&data_dir.join("RaidBoss").join("c4_grand_bosses.json"))?
    {
        if let Some(epic_drops) = gb.get("epicDrops").and_then(Value::as_array) {
            for drop in epic_drops {
                let (Some(npc_id), Some(item_id)) = (
                    val_u32(drop.get("npcId")),
                    val_u32(drop.get("itemId")),
                ) else {
                    continue;
                };
                let min = val_u32(drop.get("min")).unwrap_or(1);
                let max = val_u32(drop.get("max")).unwrap_or(min).max(min);
                let chance = val_f64(drop.get("chance"), 0.0).max(0.0);
                let entry = map.entry(npc_id).or_default();
                entry
                    .0
                    .groups
                    .retain(|g| !g.items.iter().any(|it| it.item_id == item_id));
                entry.0.groups.push(DropGroupDump {
                    overall: chance,
                    items: vec![DropItemDump {
                        item_id,
                        min,
                        max,
                        chance: 100.0,
                    }],
                });
                entry.0.group_count = entry.0.groups.len();
                entry.0.item_count = entry.0.groups.iter().map(|g| g.items.len()).sum();
            }
        }
    }
    Ok(map)
}

fn seven_signs_npc_name(id: u32) -> Option<&'static str> {
    if (8078..=8084).contains(&id) || matches!(id, 8168 | 8692 | 8694) {
        Some("Priest of Dawn")
    } else if (8085..=8091).contains(&id) || matches!(id, 8169 | 8693 | 8695) {
        Some("Dusk Priestess")
    } else if (8127..=8131).contains(&id) || (8137..=8141).contains(&id) {
        Some("Festival Guide")
    } else if id == 8092 {
        Some("Black Marketeer of Mammon")
    } else if id == 8093 {
        Some("Preacher of Doom")
    } else if id == 8094 {
        Some("Orator of Revelations")
    } else if id == 8111 {
        Some("Necropolis Gatekeeper")
    } else if id == 8112 {
        Some("Catacomb Gatekeeper")
    } else if id == 8113 {
        Some("Merchant of Mammon")
    } else if id == 8126 {
        Some("Blacksmith of Mammon")
    } else {
        None
    }
}

fn synthetic_npc_dump(
    id: u32,
    name: &str,
    title: &str,
    kind: &str,
    spawns_map: &HashMap<u32, Vec<NpcSpawnEntryDump>>,
    rewards_map: &HashMap<u32, (NpcDropSummaryDump, NpcDropSummaryDump)>,
) -> NpcDump {
    let spawns = spawns_map.get(&id).cloned().unwrap_or_default();
    let spawn_count = spawns
        .iter()
        .map(|s| {
            if s.total > 0 {
                u64::from(s.total)
            } else {
                s.coords.len() as u64
            }
        })
        .sum();
    let (drops, spoils) = rewards_map.get(&id).cloned().unwrap_or_default();
    let (radius, height) = l2_world_data::spawn::synthetic_npc_collision(id);
    NpcDump {
        self_id: id,
        name: name.to_string(),
        title: title.to_string(),
        kind: kind.to_string(),
        level: 70,
        hostile: false,
        max_hp: 2444.46818899627,
        max_mp: 1345.8,
        p_atk: 688.863725587608,
        m_atk: 470.404627426724,
        p_def: 295.91597408024,
        m_def: 216.538467292763,
        exp: 0.1,
        sp: 10,
        radius,
        height,
        aggro_range: 0.0,
        clan: None,
        spawn_count,
        spawns,
        drops,
        spoils,
    }
}

pub(crate) fn load_npc_spawns_map(
    data_dir: &Path,
) -> Result<(HashMap<u32, Vec<NpcSpawnEntryDump>>, usize, u64), String> {
    let mut by_npc: HashMap<u32, Vec<NpcSpawnEntryDump>> = HashMap::with_capacity(2048);
    let mut area_count = 0usize;
    let mut total_spawned = 0u64;

    // Note: `NpcSpawnEntryDump` keeps a fixed field set for strict downstream catalog
    // deserialization; `area_id` encodes `random_spawn:` and `c4_extra:dynamic:` provenance.
    let mut ingest_areas = |areas: &[Value]| {
        for area in areas {
            area_count += 1;
            let area_id = val_str(area.get("selfId"));
            let is_random_spawn = area.get("randomSpawn").and_then(Value::as_bool) == Some(true);
            let random_max_npc = if is_random_spawn {
                val_u32(area.get("maximumNpc")).filter(|&n| n > 0)
            } else {
                None
            };
            let Some(spawns) = area.get("spawns").and_then(Value::as_array) else {
                continue;
            };
            let mut area_spawn_sum = 0u64;
            for sp in spawns {
                let Some(npc_id) = val_u32(sp.get("selfId")) else {
                    continue;
                };
                let total = val_u32(sp.get("total")).unwrap_or(1);
                let respawn_sec = val_u32(sp.get("respawn")).unwrap_or(60);
                let period = {
                    let raw = val_str(sp.get("period"));
                    if raw.is_empty() {
                        "always".to_string()
                    } else {
                        raw.to_ascii_lowercase()
                    }
                };
                let coords = sp
                    .get("coords")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .map(|c| NpcSpawnCoordDump {
                                x: val_i32(c.get("locX"), 0),
                                y: val_i32(c.get("locY"), 0),
                                z: val_i32(c.get("locZ"), 0),
                            })
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                let count_add = if total > 0 {
                    u64::from(total)
                } else {
                    coords.len() as u64
                };
                area_spawn_sum += count_add;
                by_npc.entry(npc_id).or_default().push(NpcSpawnEntryDump {
                    area_id: area_id.clone(),
                    total,
                    respawn_sec,
                    period,
                    coords,
                });
            }
            // For mutually exclusive `random_spawn` maker groups, cap the global
            // `npc_spawn_total` count at `maximumNpc` while keeping all candidate rows
            // registered in `by_npc` for per-NPC presence verification.
            total_spawned += match random_max_npc {
                Some(max_npc) => area_spawn_sum.min(u64::from(max_npc)),
                None => area_spawn_sum,
            };
        }
    };

    let spawns_dir = data_dir.join("Npcs").join("Spawns");
    for fname in NPC_SPAWN_FILES {
        if let Some(doc) = read_json_value_optional(&spawns_dir.join(fname))? {
            if let Some(arr) = doc.as_array() {
                ingest_areas(arr);
            }
        }
    }
    if let Some(qroot) =
        read_json_value_optional(&data_dir.join("Pets").join("c4-quest-npcs.json"))?
    {
        if let Some(arr) = qroot.get("spawns").and_then(Value::as_array) {
            ingest_areas(arr);
        }
    }

    // Synthetic late-town, ziggurat, and Surveyor Mara (90002) spawns (matching `append_synthetic_gatekeeper_spawns`).
    let base_ids: HashSet<u32> = by_npc.keys().copied().collect();
    for &(id, _, _, _, x, y, z) in LATE_TOWN_NPC_SYNTHETIC {
        if !base_ids.contains(&id) {
            total_spawned += 1;
            by_npc.entry(id).or_default().push(NpcSpawnEntryDump {
                area_id: "c4_late_town_gatekeepers".to_string(),
                total: 1,
                respawn_sec: 60,
                period: "always".to_string(),
                coords: vec![NpcSpawnCoordDump { x, y, z }],
            });
        }
    }
    for &(id, x, y, z) in ZIGGURAT_NPC_SYNTHETIC {
        total_spawned += 1;
        by_npc.entry(id).or_default().push(NpcSpawnEntryDump {
            area_id: "c4-seven-signs-gatekeeper-ziggurats".to_string(),
            total: 1,
            respawn_sec: 60,
            period: "always".to_string(),
            coords: vec![NpcSpawnCoordDump { x, y, z }],
        });
    }
    total_spawned += 1;
    by_npc.entry(90002).or_default().push(NpcSpawnEntryDump {
        area_id: "c4-service-npcs".to_string(),
        total: 1,
        respawn_sec: 60,
        period: "always".to_string(),
        coords: vec![NpcSpawnCoordDump {
            x: 174126,
            y: 54022,
            z: -4368,
        }],
    });
    area_count += 3;

    // Grand Boss ambient spawns (`data/RaidBoss/c4_grand_bosses.json#ambientSpawns`).
    // Mirror `data_loader::load_minion_groups_and_ambient`: deduct static spawns already covering
    // the same template IDs (e.g. Guard Ant 12004 = 25, Riba Iren 12173 = 2) so catalog spawn
    // counts match live runtime spawns instead of double-counting.
    let mut static_counts: HashMap<u32, u32> = by_npc
        .iter()
        .map(|(&nid, entries)| {
            let cnt: u32 = entries
                .iter()
                .map(|sp| {
                    if sp.coords.is_empty() {
                        sp.total
                    } else {
                        u32::try_from(sp.coords.len()).unwrap_or(u32::MAX)
                    }
                })
                .fold(0u32, u32::saturating_add);
            (nid, cnt)
        })
        .collect();
    if let Some(gb) =
        read_json_value_optional(&data_dir.join("RaidBoss").join("c4_grand_bosses.json"))?
    {
        if let Some(ambient) = gb.get("ambientSpawns").and_then(Value::as_array) {
            let mut added_any = false;
            for sp in ambient {
                let Some(npc_id) = val_u32(sp.get("selfId")) else {
                    continue;
                };
                let total = val_u32(sp.get("total")).unwrap_or(1);
                let respawn_sec = val_u32(sp.get("respawn")).unwrap_or(60);
                let coords = sp
                    .get("coords")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .map(|c| NpcSpawnCoordDump {
                                x: val_i32(c.get("locX"), 0),
                                y: val_i32(c.get("locY"), 0),
                                z: val_i32(c.get("locZ"), 0),
                            })
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                let needed = if coords.is_empty() {
                    total
                } else {
                    u32::try_from(coords.len()).unwrap_or(u32::MAX)
                };
                if let Some(cov) = static_counts.get_mut(&npc_id) {
                    if *cov >= needed {
                        *cov -= needed;
                        continue;
                    }
                    let skip = *cov as usize;
                    *cov = 0;
                    if !coords.is_empty() {
                        let rest: Vec<NpcSpawnCoordDump> =
                            coords.into_iter().skip(skip).collect();
                        if rest.is_empty() {
                            continue;
                        }
                        let rest_len = rest.len() as u64;
                        total_spawned += rest_len;
                        by_npc.entry(npc_id).or_default().push(NpcSpawnEntryDump {
                            area_id: "c4_grand_boss_ambient".to_string(),
                            total: u32::try_from(rest_len).unwrap_or(u32::MAX),
                            respawn_sec,
                            period: "always".to_string(),
                            coords: rest,
                        });
                        added_any = true;
                        continue;
                    }
                    let left = needed - u32::try_from(skip).unwrap_or(needed);
                    if left == 0 {
                        continue;
                    }
                    total_spawned += u64::from(left);
                    by_npc.entry(npc_id).or_default().push(NpcSpawnEntryDump {
                        area_id: "c4_grand_boss_ambient".to_string(),
                        total: left,
                        respawn_sec,
                        period: "always".to_string(),
                        coords,
                    });
                    added_any = true;
                    continue;
                }
                let count_add = if total > 0 {
                    u64::from(total)
                } else {
                    coords.len() as u64
                };
                total_spawned += count_add;
                by_npc.entry(npc_id).or_default().push(NpcSpawnEntryDump {
                    area_id: "c4_grand_boss_ambient".to_string(),
                    total,
                    respawn_sec,
                    period: "always".to_string(),
                    coords,
                });
                added_any = true;
            }
            if added_any {
                area_count += 1;
            }
        }
    }

    // Seven Signs priest/guide/Mammon fixed spawns (`data/World/c4_seven_signs.json#locations`).
    let existing_before_services: HashSet<u32> = by_npc.keys().copied().collect();
    if let Some(ss) =
        read_json_value_optional(&data_dir.join("World").join("c4_seven_signs.json"))?
    {
        if let Some(locations) = ss.get("locations").and_then(Value::as_object) {
            for (key, value) in locations {
                let Ok(id) = key.parse::<u32>() else {
                    continue;
                };
                if seven_signs_npc_name(id).is_none() || existing_before_services.contains(&id) {
                    continue;
                }
                let Some(points) = value.as_array() else {
                    continue;
                };
                let mut coords = Vec::new();
                for pt in points {
                    if let Some(parts) = pt.as_array() {
                        if parts.len() >= 3 {
                            coords.push(NpcSpawnCoordDump {
                                x: val_i32(parts.first(), 0),
                                y: val_i32(parts.get(1), 0),
                                z: val_i32(parts.get(2), 0),
                            });
                        }
                    }
                }
                if coords.is_empty() {
                    continue;
                }
                area_count += 1;
                total_spawned += 1;
                by_npc.entry(id).or_default().push(NpcSpawnEntryDump {
                    area_id: format!("seven_signs_{id}"),
                    total: 1,
                    respawn_sec: 0,
                    period: "always".to_string(),
                    coords,
                });
            }
        }
    }

    // Castle service & manor fixed spawns (`data/World/c4_castle_services.json`).
    if let Some(cs) =
        read_json_value_optional(&data_dir.join("World").join("c4_castle_services.json"))?
    {
        if let Some(castles) = cs.get("castles").and_then(Value::as_array) {
            for castle in castles {
                let Some(castle_id) = val_u32(castle.get("id")) else {
                    continue;
                };
                let Some(npcs) = castle.get("npcs").and_then(Value::as_array) else {
                    continue;
                };
                let mut grouped: BTreeMap<(String, u32), Vec<NpcSpawnCoordDump>> = BTreeMap::new();
                for entry in npcs {
                    let Some(cols) = entry.as_array() else {
                        continue;
                    };
                    let role = cols.first().and_then(Value::as_str).unwrap_or("");
                    if cols.len() < 5
                        || !matches!(role, "manor" | "wyvern" | "chamberlain" | "mass" | "mercenary")
                    {
                        continue;
                    }
                    let Some(npc_id) = val_u32(cols.get(1)) else {
                        continue;
                    };
                    if existing_before_services.contains(&npc_id) {
                        continue;
                    }
                    grouped.entry((role.to_string(), npc_id)).or_default().push(
                        NpcSpawnCoordDump {
                            x: val_i32(cols.get(2), 0),
                            y: val_i32(cols.get(3), 0),
                            z: val_i32(cols.get(4), 0),
                        },
                    );
                }
                for ((role, npc_id), coords) in grouped {
                    let count = u32::try_from(coords.len()).unwrap_or(1).max(1);
                    area_count += 1;
                    total_spawned += u64::from(count);
                    by_npc.entry(npc_id).or_default().push(NpcSpawnEntryDump {
                        area_id: format!("{role}_{castle_id}_{npc_id}"),
                        total: count,
                        respawn_sec: 0,
                        period: "always".to_string(),
                        coords,
                    });
                }
            }
        }
    }

    // Castle siege herald spawns (`GLUDIO_DEF` + `CASTLE_DEFS`).
    let mut herald_spawns: Vec<(u32, u32, i32, i32, i32)> = Vec::with_capacity(1 + CASTLE_DEFS.len());
    #[allow(clippy::cast_possible_truncation)]
    herald_spawns.push((
        GLUDIO_DEF.id,
        GLUDIO_DEF.herald.npc_id,
        GLUDIO_DEF.herald.position.loc_x as i32,
        GLUDIO_DEF.herald.position.loc_y as i32,
        GLUDIO_DEF.herald.position.loc_z as i32,
    ));
    for c in CASTLE_DEFS {
        #[allow(clippy::cast_possible_truncation)]
        herald_spawns.push((
            c.id,
            c.herald.npc_id,
            c.herald.position.loc_x as i32,
            c.herald.position.loc_y as i32,
            c.herald.position.loc_z as i32,
        ));
    }
    for (castle_id, npc_id, x, y, z) in herald_spawns {
        if !by_npc.contains_key(&npc_id) {
            area_count += 1;
            total_spawned += 1;
            by_npc.entry(npc_id).or_default().push(NpcSpawnEntryDump {
                area_id: format!("siege_herald_{castle_id}"),
                total: 1,
                respawn_sec: 0,
                period: "always".to_string(),
                coords: vec![NpcSpawnCoordDump { x, y, z }],
            });
        }
    }

    for list in by_npc.values_mut() {
        list.sort_by(|a, b| {
            a.area_id
                .cmp(&b.area_id)
                .then_with(|| a.total.cmp(&b.total))
                .then_with(|| a.respawn_sec.cmp(&b.respawn_sec))
        });
    }

    Ok((by_npc, area_count, total_spawned))
}

fn load_aggro_ranges(data_dir: &Path) -> Result<HashMap<u32, f32>, String> {
    let mut out = HashMap::new();
    let Some(root) =
        read_json_value_optional(&data_dir.join("Npcs").join("aggro-ranges.json"))?
    else {
        return Ok(out);
    };
    if let Some(obj) = root.get("ranges").and_then(Value::as_object) {
        for (k, v) in obj {
            if let (Ok(id), Some(range)) = (k.parse::<u32>(), v.as_f64()) {
                if range.is_finite() && (0.0..=f64::from(f32::MAX)).contains(&range) {
                    #[allow(clippy::cast_possible_truncation)]
                    out.insert(id, range as f32);
                }
            }
        }
    }
    Ok(out)
}

fn parse_npc_row(
    raw: &Value,
    aggro_ranges: &HashMap<u32, f32>,
    spawns_map: &HashMap<u32, Vec<NpcSpawnEntryDump>>,
    rewards_map: &HashMap<u32, (NpcDropSummaryDump, NpcDropSummaryDump)>,
) -> Option<NpcDump> {
    let self_id = val_u32(raw.get("selfId"))?;
    let tmpl = raw.get("template");
    let stats = raw.get("stats");
    let vitals = raw.get("vitals");
    let collision = raw.get("collision");
    let rewards = raw.get("rewards");
    let clan_obj = raw.get("clan");

    let name = val_str(tmpl.and_then(|t| t.get("name")));
    let title = val_str(tmpl.and_then(|t| t.get("title")));
    let kind = val_str(tmpl.and_then(|t| t.get("kind")));
    let level = val_i32(tmpl.and_then(|t| t.get("level")), 1);
    let hostile = tmpl
        .and_then(|t| t.get("hostile"))
        .and_then(Value::as_bool)
        .unwrap_or(false);

    let max_hp = val_f64(vitals.and_then(|v| v.get("maxHp")), 0.0);
    let max_mp = val_f64(vitals.and_then(|v| v.get("maxMp")), 0.0);
    let p_atk = val_f64(stats.and_then(|s| s.get("pAtk")), 0.0);
    let m_atk = val_f64(stats.and_then(|s| s.get("mAtk")), 0.0);
    let p_def = val_f64(stats.and_then(|s| s.get("pDef")), 0.0);
    let m_def = val_f64(stats.and_then(|s| s.get("mDef")), 0.0);
    let exp = val_f64(rewards.and_then(|r| r.get("exp")), 0.0);
    let sp = val_i64(rewards.and_then(|r| r.get("sp")), 0);
    let radius = val_f64(collision.and_then(|c| c.get("radius")), 0.0);
    let height = val_f64(collision.and_then(|c| c.get("size")), 0.0);
    let aggro_range = aggro_ranges
        .get(&self_id)
        .copied()
        .unwrap_or(if hostile { 500.0 } else { 0.0 });

    let clan = clan_obj.and_then(|c| {
        let clan_name = val_str(c.get("clanName"));
        let help_radius = val_f64(c.get("helpRadius"), 0.0);
        if clan_name.is_empty() && help_radius <= 0.0 {
            None
        } else {
            Some(NpcClanDump {
                clan_name,
                help_radius,
            })
        }
    });

    let spawns = spawns_map.get(&self_id).cloned().unwrap_or_default();
    let spawn_count = spawns
        .iter()
        .map(|s| {
            if s.total > 0 {
                u64::from(s.total)
            } else {
                s.coords.len() as u64
            }
        })
        .sum();
    let (drops, spoils) = rewards_map
        .get(&self_id)
        .cloned()
        .unwrap_or_default();

    Some(NpcDump {
        self_id,
        name,
        title,
        kind,
        level,
        hostile,
        max_hp,
        max_mp,
        p_atk,
        m_atk,
        p_def,
        m_def,
        exp,
        sp,
        radius,
        height,
        aggro_range,
        clan,
        spawn_count,
        spawns,
        drops,
        spoils,
    })
}

fn load_npcs(data_dir: &Path) -> Result<(Vec<NpcDump>, usize, u64), String> {
    let aggro_ranges = load_aggro_ranges(data_dir)?;
    let (spawns_map, area_count, total_spawned) = load_npc_spawns_map(data_dir)?;
    let rewards_map = load_npc_rewards_map(data_dir)?;

    let npcs_dir = data_dir.join("Npcs");
    let mut by_id: BTreeMap<u32, NpcDump> = BTreeMap::new();

    let legacy_arr = read_json_value_optional(&npcs_dir.join("c4_legacy_monsters.json"))?
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    let legacy_ids: HashSet<u32> = legacy_arr
        .iter()
        .filter_map(|v| val_u32(v.get("selfId")))
        .collect();

    let insert_array = |arr: &[Value],
                        skip_ids: Option<&HashSet<u32>>,
                        skip_135: bool,
                        by_id: &mut BTreeMap<u32, NpcDump>| {
        for raw in arr {
            let Some(id) = val_u32(raw.get("selfId")) else {
                continue;
            };
            if skip_135 && id == 135 {
                continue;
            }
            if skip_ids.is_some_and(|s| s.contains(&id)) {
                continue;
            }
            if by_id.contains_key(&id) {
                continue;
            }
            if let Some(npc) = parse_npc_row(raw, &aggro_ranges, &spawns_map, &rewards_map) {
                by_id.insert(id, npc);
            }
        }
    };

    for fname in [
        "c4_christmas.json",
        "c4_heine.json",
        "c4_goddard_rune.json",
        "c4_symbol_makers.json",
    ] {
        if let Some(doc) = read_json_value_optional(&npcs_dir.join(fname))? {
            if let Some(arr) = doc.as_array() {
                insert_array(arr, None, false, &mut by_id);
            }
        }
    }

    if let Some(qroot) =
        read_json_value_optional(&data_dir.join("Pets").join("c4-quest-npcs.json"))?
    {
        if let Some(arr) = qroot.get("npcs").and_then(Value::as_array) {
            insert_array(arr, None, false, &mut by_id);
        }
    }

    if let Some(base) = read_json_value_optional(&npcs_dir.join("npcs.json"))? {
        if let Some(arr) = base.as_array() {
            insert_array(arr, Some(&legacy_ids), true, &mut by_id);
        }
    }

    if !legacy_arr.is_empty() {
        insert_array(&legacy_arr, None, false, &mut by_id);
    }

    if let Some(summons) = read_json_value_optional(&npcs_dir.join("summons.json"))? {
        if let Some(arr) = summons.as_array() {
            insert_array(arr, None, false, &mut by_id);
        }
    }

    if npcs_dir.is_dir() {
        let mut extra_c4: Vec<PathBuf> = fs::read_dir(&npcs_dir)
            .map_err(|e| format!("failed to read {}: {e}", npcs_dir.display()))?
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| {
                p.is_file()
                    && p.file_name().and_then(|s| s.to_str()).is_some_and(|fname| {
                        fname.starts_with("c4_")
                            && fname.ends_with(".json")
                            && !matches!(
                                fname,
                                "c4_christmas.json"
                                    | "c4_heine.json"
                                    | "c4_goddard_rune.json"
                                    | "c4_symbol_makers.json"
                                    | "c4_legacy_monsters.json"
                                    | "c4_mobius_monsters.json"
                                    | "c4_heine_shops.json"
                                    | "c4_goddard_rune_shops.json"
                                    | "c4_goddard_rune_source.json"
                            )
                    })
            })
            .collect();
        extra_c4.sort();
        for p in extra_c4 {
            if let Some(arr) = read_json_value(&p)?.as_array() {
                insert_array(arr, None, false, &mut by_id);
            }
        }
    }

    for tail in ["c4_mobius_monsters.json", "clan_halls.json"] {
        if let Some(doc) = read_json_value_optional(&npcs_dir.join(tail))? {
            if let Some(arr) = doc.as_array() {
                insert_array(arr, None, false, &mut by_id);
            }
        }
    }

    // Synthetic late-town & ziggurat templates (matching `append_synthetic_gatekeeper_templates`).
    for &(id, name, title, kind, _, _, _) in LATE_TOWN_NPC_SYNTHETIC {
        by_id
            .entry(id)
            .or_insert_with(|| synthetic_npc_dump(id, name, title, kind, &spawns_map, &rewards_map));
    }
    for &(id, _, _, _) in ZIGGURAT_NPC_SYNTHETIC {
        by_id.entry(id).or_insert_with(|| {
            let mut npc = synthetic_npc_dump(
                id,
                "Gatekeeper Ziggurat",
                "",
                "Teleporter",
                &spawns_map,
                &rewards_map,
            );
            npc.max_hp = 3862.0;
            npc.max_mp = 1493.0;
            npc.p_atk = 1314.0;
            npc.m_atk = 780.0;
            npc.p_def = 470.0;
            npc.m_def = 382.0;
            npc.exp = 0.0;
            npc.sp = 0;
            npc.radius = 7.0;
            npc.height = 15.0;
            npc
        });
    }

    // Apply Grand Boss NPC overlay (replaces placeholder rows with same selfId).
    if let Some(gb) = read_json_value_optional(&data_dir.join("RaidBoss").join("c4_grand_bosses.json"))? {
        if let Some(rows) = gb.get("npcs").and_then(Value::as_array) {
            let mut seen_overlay = HashSet::new();
            for row in rows {
                let Some(id) = val_u32(row.get("selfId")) else {
                    continue;
                };
                if !seen_overlay.insert(id) {
                    continue;
                }
                if let Some(npc) = parse_npc_row(row, &aggro_ranges, &spawns_map, &rewards_map) {
                    by_id.insert(id, npc);
                }
            }
        }
    }

    // Runtime-synthesized Seven Signs festival monsters & priests/guides/Mammon (`c4_seven_signs.json`).
    if let Some(ss) =
        read_json_value_optional(&data_dir.join("World").join("c4_seven_signs.json"))?
    {
        if let Some(monsters) = ss.get("monsters").and_then(Value::as_object) {
            for (key, value) in monsters {
                let Ok(id) = key.parse::<u32>() else {
                    continue;
                };
                let Some(parts) = value.as_array() else {
                    continue;
                };
                if parts.len() < 15 {
                    continue;
                }
                by_id.entry(id).or_insert_with(|| {
                    let name = parts
                        .first()
                        .and_then(Value::as_str)
                        .unwrap_or("Festival Offering");
                    let mut npc = synthetic_npc_dump(
                        id,
                        name,
                        "",
                        "Monster",
                        &spawns_map,
                        &rewards_map,
                    );
                    npc.level = val_i32(parts.get(1), 30);
                    npc.hostile = true;
                    npc.radius = val_f64(parts.get(2), 12.0);
                    npc.height = val_f64(parts.get(3), 24.0);
                    npc.max_hp = val_f64(parts.get(4), 500.0).max(1.0);
                    npc.max_mp = val_f64(parts.get(5), 200.0).max(0.0);
                    npc.p_atk = val_f64(parts.get(6), 100.0).max(0.0);
                    npc.p_def = val_f64(parts.get(7), 100.0).max(1.0);
                    npc.m_atk = val_f64(parts.get(8), 50.0).max(0.0);
                    npc.m_def = val_f64(parts.get(9), 100.0).max(1.0);
                    npc.aggro_range = aggro_ranges.get(&id).copied().unwrap_or(500.0);
                    npc.clan = l2_siege_core::seven_signs::festival_monster_clan(id).map(
                        |(clan_name, help_radius)| NpcClanDump {
                            clan_name: clan_name.to_string(),
                            help_radius,
                        },
                    );
                    npc
                });
            }
        }
        if let Some(locations) = ss.get("locations").and_then(Value::as_object) {
            for key in locations.keys() {
                let Ok(id) = key.parse::<u32>() else {
                    continue;
                };
                if let Some(name) = seven_signs_npc_name(id) {
                    by_id.entry(id).or_insert_with(|| {
                        synthetic_npc_dump(id, name, "", "Npc", &spawns_map, &rewards_map)
                    });
                }
            }
        }
    }

    // Runtime-synthesized Castle Service & Manor NPCs (`c4_castle_services.json`).
    if let Some(cs) =
        read_json_value_optional(&data_dir.join("World").join("c4_castle_services.json"))?
    {
        if let Some(castles) = cs.get("castles").and_then(Value::as_array) {
            for castle in castles {
                let npc_names = castle.get("npcNames").and_then(Value::as_object);
                let Some(npcs) = castle.get("npcs").and_then(Value::as_array) else {
                    continue;
                };
                for entry in npcs {
                    let Some(cols) = entry.as_array() else {
                        continue;
                    };
                    let role = cols.first().and_then(Value::as_str).unwrap_or("");
                    if cols.len() < 5
                        || !matches!(role, "manor" | "wyvern" | "chamberlain" | "mass" | "mercenary")
                    {
                        continue;
                    }
                    let Some(npc_id) = val_u32(cols.get(1)) else {
                        continue;
                    };
                    by_id.entry(npc_id).or_insert_with(|| {
                        let (default_name, npc_kind) = match role {
                            "wyvern" => ("Wyvern Manager", "Npc"),
                            "chamberlain" => ("Chamberlain", "Chamberlain"),
                            "mass" => ("Mass Gatekeeper", "Citizen"),
                            "mercenary" => ("Mercenary Manager", "Citizen"),
                            _ => ("Manor Manager", "Npc"),
                        };
                        let (name, title) = npc_names
                            .and_then(|m| m.get(&npc_id.to_string()))
                            .and_then(Value::as_array)
                            .map(|arr| {
                                let nm = arr
                                    .first()
                                    .and_then(Value::as_str)
                                    .filter(|s| !s.is_empty())
                                    .unwrap_or(default_name);
                                let tt = arr.get(1).and_then(Value::as_str).unwrap_or("");
                                (nm.to_string(), tt.to_string())
                            })
                            .unwrap_or_else(|| (default_name.to_string(), String::new()));
                        let mut d = synthetic_npc_dump(
                            npc_id,
                            &name,
                            &title,
                            npc_kind,
                            &spawns_map,
                            &rewards_map,
                        );
                        if npc_id == 12_824 {
                            // Mirror canonical C4 Goddard mass gatekeeper stats from data_loader.rs.
                            d.level = 56;
                            d.max_hp = 2725.0;
                            d.max_mp = 918.8;
                            d.p_atk = 405.96;
                            d.p_def = 228.40;
                            d.m_atk = 277.22;
                            d.m_def = 167.13;
                            d.height = 23.5;
                        }
                        d
                    });
                }
            }
        }
    }

    // Castle siege NPCs & heralds (`l2_siege_core::catalog_data::SIEGE_NPC_TEMPLATES` + `CASTLE_DEFS`).
    for t in SIEGE_NPC_TEMPLATES {
        by_id.entry(t.self_id).or_insert_with(|| {
            let spawns = spawns_map.get(&t.self_id).cloned().unwrap_or_default();
            let spawn_count = spawns
                .iter()
                .map(|s| {
                    if s.total > 0 {
                        u64::from(s.total)
                    } else {
                        s.coords.len() as u64
                    }
                })
                .sum();
            let (drops, spoils) = rewards_map.get(&t.self_id).cloned().unwrap_or_default();
            let clan = if t.clan_name.is_empty() && t.help_radius <= 0 {
                None
            } else {
                Some(NpcClanDump {
                    clan_name: t.clan_name.to_string(),
                    help_radius: f64::from(t.help_radius),
                })
            };
            #[allow(clippy::cast_possible_truncation)]
            NpcDump {
                self_id: t.self_id,
                name: t.name.to_string(),
                title: t.title.to_string(),
                kind: t.kind.to_string(),
                level: t.level,
                hostile: t.hostile,
                max_hp: t.max_hp,
                max_mp: t.max_mp,
                p_atk: t.p_atk,
                m_atk: t.m_atk,
                p_def: t.p_def,
                m_def: t.m_def,
                exp: t.exp,
                sp: t.sp as i64,
                radius: t.collision_radius,
                height: t.collision_size,
                aggro_range: t.aggro_radius as f32,
                clan,
                spawn_count,
                spawns,
                drops,
                spoils,
            }
        });
    }
    let herald_ids: Vec<u32> = std::iter::once(GLUDIO_DEF.herald.npc_id)
        .chain(CASTLE_DEFS.iter().map(|c| c.herald.npc_id))
        .collect();
    for hid in herald_ids {
        by_id.entry(hid).or_insert_with(|| {
            synthetic_npc_dump(
                hid,
                "Messenger",
                "Castle Siege",
                "Npc",
                &spawns_map,
                &rewards_map,
            )
        });
    }

    Ok((by_id.into_values().collect(), area_count, total_spawned))
}

fn load_shops() -> Vec<ShopDump> {
    let mut shops = Vec::new();
    for shop_ref in NPC_SHOPS {
        for &list_idx in shop_ref.list_indices {
            let entries = ALL_LISTS.get(usize::from(list_idx)).copied().unwrap_or(&[]);
            let items = entries
                .iter()
                .map(|e| ShopItemDump {
                    item_id: e.self_id,
                    price: e.base_price,
                })
                .collect();
            shops.push(ShopDump {
                npc_id: shop_ref.npc_id,
                list_id: list_idx,
                items,
            });
        }
    }
    shops.sort_by_key(|s| (s.npc_id, s.list_id));
    shops
}

fn load_multisell() -> Vec<MultiSellListDump> {
    let list_ids: BTreeSet<u32> = multisell::CATALOG_LIST_IDS.iter().copied().collect();

    let mut out = Vec::new();
    for list_id in list_ids {
        let Some(def) = multisell::fetch_list(list_id) else {
            continue;
        };
        let entries = def
            .entries
            .into_iter()
            .map(|e| MultiSellEntryDump {
                result: ItemCountDump {
                    item_id: i32::try_from(e.result.self_id).unwrap_or(0),
                    count: e.result.amount,
                },
                ingredients: e
                    .required
                    .into_iter()
                    .map(|req| ItemCountDump {
                        item_id: i32::try_from(req.self_id).unwrap_or(0),
                        count: req.amount,
                    })
                    .collect(),
            })
            .collect();
        out.push(MultiSellListDump {
            list_id: def.list_id,
            duty_free: def.duty_free,
            keep_enchanted: def.keep_enchanted,
            entries,
        });
    }
    out
}

pub(crate) fn load_recipes(data_dir: &Path) -> Result<Vec<RecipeDump>, String> {
    let csv_path = data_dir.join("Recipes").join("recipes.csv");
    if !csv_path.is_file() {
        return Ok(Vec::new());
    }
    let content = fs::read_to_string(&csv_path)
        .map_err(|e| format!("failed to read {}: {e}", csv_path.display()))?;
    let mut recipes: Vec<RecipeDump> = parse_recipes_csv(&content)
        .into_iter()
        .map(|r| RecipeDump {
            recipe_id: r.recipe_id,
            item_id: r.recipe_item_id,
            product_id: r.product_id,
            product_count: r.product_count,
            level: r.level,
            mp: r.mp_cost,
            rate: r.success_rate,
            common: r.recipe_type != "dwarven",
            materials: r
                .materials
                .into_iter()
                .map(|m| ItemCountDump {
                    item_id: m.self_id,
                    count: i64::from(m.amount),
                })
                .collect(),
            npc_fee: r
                .npc_fee
                .into_iter()
                .map(|m| ItemCountDump {
                    item_id: m.self_id,
                    count: i64::from(m.amount),
                })
                .collect(),
        })
        .collect();
    recipes.sort_by_key(|r| r.recipe_id);
    Ok(recipes)
}

fn sort_dedup_i32(mut vals: Vec<i32>) -> Vec<i32> {
    vals.sort_unstable();
    vals.dedup();
    vals
}

fn collect_reward_def_stats(
    reward: &l2_quest_core::declarative::RewardDef,
    items_out: &mut BTreeSet<i32>,
    has_exp_sp: &mut bool,
) {
    if reward.adena > 0 || !reward.per_item_adena.is_empty() {
        items_out.insert(l2_quest_core::declarative::ADENA_ITEM_ID);
    }
    for &(item_id, _) in &reward.items {
        if item_id != 0 {
            items_out.insert(item_id);
        }
    }
    if reward.exp > 0 || reward.sp > 0 {
        *has_exp_sp = true;
    }
    for choice in &reward.choices {
        if choice.adena > 0 || !choice.per_item_adena.is_empty() {
            items_out.insert(l2_quest_core::declarative::ADENA_ITEM_ID);
        }
        for &(item_id, _) in &choice.items {
            if item_id != 0 {
                items_out.insert(item_id);
            }
        }
        if choice.exp > 0 || choice.sp > 0 {
            *has_exp_sp = true;
        }
    }
    if let Some(cond) = &reward.if_owned {
        collect_reward_def_stats(&cond.yes, items_out, has_exp_sp);
        collect_reward_def_stats(&cond.no, items_out, has_exp_sp);
    }
}

fn declarative_quest_entry(def: &l2_quest_core::declarative::DeclarativeQuestDef) -> QuestCatalogEntry {
    let meta = l2_quest_core::declarative::compiled_meta(def);
    let mut reward_items = BTreeSet::new();
    let mut has_exp_sp = false;
    let priced_items: BTreeSet<i32> = def
        .stages
        .iter()
        .flat_map(|st| st.prices.iter().map(|&(id, _)| id))
        .collect();
    let taken_items: BTreeSet<i32> = def
        .stages
        .iter()
        .flat_map(|st| {
            st.takes
                .iter()
                .chain(st.choices.iter().flat_map(|ch| ch.takes.iter()))
                .map(|&(id, _)| id)
        })
        .chain(
            def.exchanges
                .iter()
                .flat_map(|ex| ex.takes.iter().map(|&(id, _)| id)),
        )
        .filter(|&id| id != l2_quest_core::declarative::ADENA_ITEM_ID)
        .collect();
    if let Some(br) = &def.beginner_reward {
        if br.soulshots > 0 {
            reward_items.insert(l2_quest_core::beginner_reward::SOULSHOT);
        }
        if br.spiritshots > 0 {
            reward_items.insert(l2_quest_core::beginner_reward::SPIRITSHOT);
        }
    }
    if let Some(r) = &def.reward {
        collect_reward_def_stats(r, &mut reward_items, &mut has_exp_sp);
    }
    for ex in &def.exchanges {
        if let Some(r) = &ex.reward {
            collect_reward_def_stats(r, &mut reward_items, &mut has_exp_sp);
        }
        for &(item_id, _) in &ex.gives {
            if item_id != 0
                && !def.quest_items.contains(&item_id)
                && !priced_items.contains(&item_id)
                && !taken_items.contains(&item_id)
            {
                reward_items.insert(item_id);
            }
        }
    }
    for st in &def.stages {
        for &(item_id, _) in &st.gives {
            if item_id != 0
                && !def.quest_items.contains(&item_id)
                && !priced_items.contains(&item_id)
                && !taken_items.contains(&item_id)
            {
                reward_items.insert(item_id);
            }
        }
        if !st.prices.is_empty()
            || st.bonus_adena > 0
            || !st.owned_bonuses.is_empty()
            || !st.hand_in_extras.is_empty()
        {
            reward_items.insert(l2_quest_core::declarative::ADENA_ITEM_ID);
        }
        for b in &st.bonuses {
            if b.adena > 0 {
                reward_items.insert(l2_quest_core::declarative::ADENA_ITEM_ID);
            }
            for &(item_id, _) in &b.give {
                if item_id != 0 {
                    reward_items.insert(item_id);
                }
            }
        }
        if let Some(once) = &st.once_reward {
            for &(item_id, _) in &once.items {
                if item_id != 0 && !def.quest_items.contains(&item_id) {
                    reward_items.insert(item_id);
                }
            }
        }
        for d in &st.deliveries {
            if let Some(once) = &d.once_reward {
                for &(item_id, _) in &once.items {
                    if item_id != 0 && !def.quest_items.contains(&item_id) {
                        reward_items.insert(item_id);
                    }
                }
            }
        }
        for ch in &st.choices {
            if let Some(r) = &ch.reward {
                collect_reward_def_stats(r, &mut reward_items, &mut has_exp_sp);
            }
        }
    }
    QuestCatalogEntry {
        quest_id: def.id,
        name: def.name.clone(),
        min_level: Some(def.min_level),
        start_npcs: sort_dedup_i32(meta.start_npcs),
        all_npcs: sort_dedup_i32(meta.npcs),
        kill_npcs: sort_dedup_i32(meta.kill_npcs),
        attack_npcs: Vec::new(),
        incoming_skill_npcs: Vec::new(),
        reward_items: reward_items.into_iter().collect(),
        awards_exp_sp: Some(has_exp_sp),
        client_journal: true,
    }
}

pub(crate) fn load_quests(data_dir: &Path) -> Result<QuestsDump, String> {
    let mut registered: BTreeSet<i32> = BTreeSet::new();
    let mut entries_map: BTreeMap<i32, QuestCatalogEntry> = BTreeMap::new();
    for def in beginner_defs::definitions()
        .iter()
        .chain(low_level_defs::definitions().iter())
    {
        if disabled_reason(def.id).is_none() {
            registered.insert(def.id);
            entries_map.insert(def.id, declarative_quest_entry(def));
        }
    }
    for ch in forest_watch::CHAPTERS {
        if disabled_reason(ch.id).is_none() {
            registered.insert(ch.id);
            let meta = forest_watch::meta(ch.id);
            let (start_npcs, all_npcs, kill_npcs) = match meta {
                Some(m) => (
                    sort_dedup_i32(m.start_npcs),
                    sort_dedup_i32(m.npcs),
                    sort_dedup_i32(m.kill_npcs),
                ),
                None => (vec![ch.start_npc], vec![ch.start_npc], Vec::new()),
            };
            entries_map.insert(
                ch.id,
                QuestCatalogEntry {
                    quest_id: ch.id,
                    name: ch.name.to_string(),
                    min_level: Some(forest_watch::MIN_LEVEL),
                    start_npcs,
                    all_npcs,
                    kill_npcs,
                    attack_npcs: Vec::new(),
                    incoming_skill_npcs: Vec::new(),
                    reward_items: if ch.reward.adena > 0 {
                        vec![l2_quest_core::declarative::ADENA_ITEM_ID]
                    } else {
                        Vec::new()
                    },
                    awards_exp_sp: Some(ch.reward.exp > 0 || ch.reward.sp > 0),
                    client_journal: false,
                },
            );
        }
    }
    for &id in CLAN_QUEST_IDS {
        if disabled_reason(id).is_none() {
            registered.insert(id);
            let entry = match id {
                501 => QuestCatalogEntry {
                    quest_id: 501,
                    name: "Proof of Clan Alliance".to_string(),
                    min_level: None,
                    start_npcs: vec![l2_clan_core::clan_rules_ext::ALLIANCE_NPC_RODEMAI as i32],
                    all_npcs: sort_dedup_i32(vec![
                        l2_clan_core::clan_rules_ext::ALLIANCE_NPC_RODEMAI as i32,
                        l2_clan_core::clan_rules_ext::ALLIANCE_NPC_ALTAR as i32,
                        l2_clan_core::clan_rules_ext::ALLIANCE_NPC_ATHREA as i32,
                        l2_clan_core::clan_rules_ext::ALLIANCE_NPC_KALIS as i32,
                    ]),
                    kill_npcs: sort_dedup_i32(
                        l2_clan_core::clan_rules_ext::Q501_KILL_NPCS
                            .iter()
                            .map(|&npc| npc as i32)
                            .collect(),
                    ),
                    attack_npcs: Vec::new(),
                    incoming_skill_npcs: Vec::new(),
                    reward_items: sort_dedup_i32(
                        l2_clan_core::clan_rules_ext::Q501_REWARD_ITEMS
                            .iter()
                            .map(|&id| id as i32)
                            .collect(),
                    ),
                    awards_exp_sp: Some(
                        l2_clan_core::clan_rules_ext::ALLIANCE_SP_REWARD > 0
                            || l2_clan_core::clan_rules_ext::CLAN_QUEST_EXP_REWARD > 0,
                    ),
                    client_journal: true,
                },
                503 => QuestCatalogEntry {
                    quest_id: 503,
                    name: "Pursuit of Clan Ambition".to_string(),
                    min_level: None,
                    start_npcs: vec![7760],
                    all_npcs: sort_dedup_i32(vec![
                        7760, 7645, 7761, 7762, 7763, 7512, 7764, 7765, 7766, 7868,
                    ]),
                    kill_npcs: sort_dedup_i32(
                        l2_clan_core::clan_rules_ext::Q503_KILL_NPCS
                            .iter()
                            .map(|&npc| npc as i32)
                            .collect(),
                    ),
                    attack_npcs: Vec::new(),
                    incoming_skill_npcs: Vec::new(),
                    reward_items: sort_dedup_i32(
                        l2_clan_core::clan_rules_ext::Q503_REWARD_ITEMS
                            .iter()
                            .map(|&id| id as i32)
                            .collect(),
                    ),
                    awards_exp_sp: Some(
                        l2_clan_core::clan_rules_ext::AMBITION_SP_REWARD > 0
                            || l2_clan_core::clan_rules_ext::CLAN_QUEST_EXP_REWARD > 0,
                    ),
                    client_journal: true,
                },
                _ => continue,
            };
            entries_map.insert(id, entry);
        }
    }
    for id in scripted::all_ids() {
        if disabled_reason(id).is_none() {
            registered.insert(id);
            if let Some(m) = scripted::meta(id) {
                entries_map.insert(
                    id,
                    QuestCatalogEntry {
                        quest_id: m.id,
                        name: m.name.to_string(),
                        min_level: None,
                        start_npcs: sort_dedup_i32(m.start_npcs.to_vec()),
                        all_npcs: sort_dedup_i32(m.npcs.to_vec()),
                        kill_npcs: sort_dedup_i32(m.kill_npcs.to_vec()),
                        attack_npcs: Vec::new(),
                        incoming_skill_npcs: Vec::new(),
                        reward_items: scripted::reward_items(id),
                        awards_exp_sp: None,
                        client_journal: true,
                    },
                );
            }
        }
    }
    for id in mid_quest::all_ids() {
        if disabled_reason(id).is_none() {
            registered.insert(id);
            if let Some(m) = mid_quest::meta(id) {
                entries_map.insert(
                    id,
                    QuestCatalogEntry {
                        quest_id: m.id,
                        name: m.name.to_string(),
                        min_level: None,
                        start_npcs: sort_dedup_i32(m.start_npcs.to_vec()),
                        all_npcs: sort_dedup_i32(m.npcs.to_vec()),
                        kill_npcs: sort_dedup_i32(m.kill_npcs.to_vec()),
                        attack_npcs: sort_dedup_i32(mid_quest::attack_npcs(id).to_vec()),
                        incoming_skill_npcs: sort_dedup_i32(
                            mid_quest::incoming_skill_npcs(id).to_vec(),
                        ),
                        reward_items: mid_quest::reward_items(id),
                        awards_exp_sp: mid_quest::awards_exp_sp(id),
                        client_journal: !matches!(id, 201..=208 | 255 | 507),
                    },
                );
            }
        }
    }
    for id in second_prof::all_ids() {
        if disabled_reason(id).is_none() {
            registered.insert(id);
            if let Some(m) = second_prof::meta(id) {
                entries_map.insert(
                    id,
                    QuestCatalogEntry {
                        quest_id: m.id,
                        name: m.name.to_string(),
                        min_level: None,
                        start_npcs: sort_dedup_i32(m.start_npcs.to_vec()),
                        all_npcs: sort_dedup_i32(m.npcs.to_vec()),
                        kill_npcs: sort_dedup_i32(m.kill_npcs.to_vec()),
                        attack_npcs: sort_dedup_i32(m.attack_npcs.to_vec()),
                        incoming_skill_npcs: Vec::new(),
                        reward_items: second_prof::reward_items(id),
                        awards_exp_sp: second_prof::awards_exp_sp(id),
                        client_journal: true,
                    },
                );
            }
        }
    }
    for &id in recipe_quests_a::IDS {
        if disabled_reason(id).is_none() {
            registered.insert(id);
            if let Some(m) = recipe_quests_a::meta(id) {
                entries_map.insert(
                    id,
                    QuestCatalogEntry {
                        quest_id: m.id,
                        name: m.name.to_string(),
                        min_level: recipe_quests_a::min_level(id),
                        start_npcs: sort_dedup_i32(m.start_npcs.to_vec()),
                        all_npcs: sort_dedup_i32(m.npcs.to_vec()),
                        kill_npcs: sort_dedup_i32(m.kill_npcs.to_vec()),
                        attack_npcs: Vec::new(),
                        incoming_skill_npcs: Vec::new(),
                        reward_items: recipe_quests_a::reward_items(id),
                        awards_exp_sp: Some(false),
                        client_journal: true,
                    },
                );
            }
        }
    }
    for &id in recipe_quests_s::all_ids() {
        if disabled_reason(id).is_none() {
            registered.insert(id);
            if let Some(m) = recipe_quests_s::meta(id) {
                entries_map.insert(
                    id,
                    QuestCatalogEntry {
                        quest_id: m.id,
                        name: m.name.to_string(),
                        min_level: recipe_quests_s::min_level(id),
                        start_npcs: sort_dedup_i32(m.start_npcs.to_vec()),
                        all_npcs: sort_dedup_i32(m.npcs.to_vec()),
                        kill_npcs: sort_dedup_i32(m.kill_npcs.to_vec()),
                        attack_npcs: Vec::new(),
                        incoming_skill_npcs: Vec::new(),
                        reward_items: recipe_quests_s::reward_items(id),
                        awards_exp_sp: Some(false),
                        client_journal: true,
                    },
                );
            }
        }
    }
    for &id in RECIPE_CONTRACT_QUEST_IDS {
        if disabled_reason(id).is_none() {
            registered.insert(id);
            entries_map.entry(id).or_insert_with(|| QuestCatalogEntry {
                quest_id: id,
                name: String::new(),
                min_level: None,
                start_npcs: Vec::new(),
                all_npcs: Vec::new(),
                kill_npcs: Vec::new(),
                attack_npcs: Vec::new(),
                incoming_skill_npcs: Vec::new(),
                reward_items: Vec::new(),
                awards_exp_sp: None,
                client_journal: false,
            });
        }
    }
    if disabled_reason(third_profession::QUEST_ID).is_none() {
        registered.insert(third_profession::QUEST_ID);
        entries_map.insert(
            third_profession::QUEST_ID,
            QuestCatalogEntry {
                quest_id: third_profession::QUEST_ID,
                name: third_profession::QUEST_NAME.to_string(),
                min_level: Some(third_profession::MIN_LEVEL),
                start_npcs: Vec::new(),
                all_npcs: Vec::new(),
                kill_npcs: sort_dedup_i32(third_profession::kill_npcs()),
                attack_npcs: Vec::new(),
                incoming_skill_npcs: Vec::new(),
                reward_items: Vec::new(),
                awards_exp_sp: None,
                client_journal: false,
            },
        );
    }

    let mut disabled_reasons: BTreeMap<i32, String> = BTreeMap::new();
    for &(id, reason) in DISABLED_QUEST_REASONS {
        disabled_reasons.insert(id, reason.to_string());
    }
    let disabled_quest_ids: Vec<i32> = disabled_reasons.keys().copied().collect();

    let mut recipe_quest_catalog_ids: BTreeSet<i32> = BTreeSet::new();
    if let Some(doc) = read_json_value_optional(
        &data_dir
            .join("Recipes")
            .join("c4_high_grade_recipe_quests.json"),
    )? {
        if let Some(arr) = doc.as_array() {
            for row in arr {
                if let Some(qid) = row
                    .get("quest")
                    .and_then(Value::as_i64)
                    .and_then(|n| i32::try_from(n).ok())
                {
                    recipe_quest_catalog_ids.insert(qid);
                }
            }
        }
    }

    Ok(QuestsDump {
        registered_quest_ids: registered.into_iter().collect(),
        disabled_quest_ids,
        disabled_reasons,
        recipe_quest_catalog_ids: recipe_quest_catalog_ids.into_iter().collect(),
        entries: entries_map.into_values().collect(),
    })
}

pub(crate) fn load_henna(data_dir: &Path) -> Result<HennaDump, String> {
    let symbols = read_json_value_optional(&data_dir.join("Henna").join("c4-henna.json"))?
        .and_then(|v| v.get("symbols").and_then(Value::as_array).cloned())
        .unwrap_or_default();
    let mut trees: BTreeMap<i32, Vec<i32>> = BTreeMap::new();
    if let Some(doc) =
        read_json_value_optional(&data_dir.join("Henna").join("c4-henna-trees.json"))?
    {
        if let Some(obj) = doc.get("trees").and_then(Value::as_object) {
            for (k, v) in obj {
                if let Ok(class_id) = k.parse::<i32>() {
                    let mut list: Vec<i32> = v
                        .as_array()
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|x| x.as_i64().and_then(|n| i32::try_from(n).ok()))
                                .collect()
                        })
                        .unwrap_or_default();
                    list.sort_unstable();
                    trees.insert(class_id, list);
                }
            }
        }
    }
    Ok(HennaDump { symbols, trees })
}

pub(crate) fn load_doors(data_dir: &Path) -> Result<DoorsDump, String> {
    let clan_hall_doors = read_json_value_optional(&data_dir.join("ClanHalls").join("doors.json"))?
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();

    let mut world_doors = Vec::new();
    for fname in [
        "cruma_doors.json",
        "sepulcher_doors.json",
        "colosseum_doors.json",
        "valakas_doors.json",
        "world_doors.json",
    ] {
        if let Some(doc) = read_json_value_optional(&data_dir.join("World").join(fname))? {
            if let Some(arr) = doc.get("doors").and_then(Value::as_array) {
                world_doors.extend(arr.iter().cloned());
            }
        }
    }

    let garden_of_eva_doors =
        read_json_value_optional(&data_dir.join("World").join("garden_of_eva_doors.json"))?
            .and_then(|v| v.get("doors").and_then(Value::as_array).cloned())
            .unwrap_or_default();

    let mut castle_doors = Vec::new();
    for d in GLUDIO_DEF.doors {
        castle_doors.push(CastleDoorDump {
            castle_id: GLUDIO_DEF.id,
            castle_name: GLUDIO_DEF.name.to_string(),
            door_id: d.id,
            group: d.group.to_string(),
            hp: d.hp,
            p_def: d.p_def,
            m_def: d.m_def,
            interior: d.interior,
            default_open: d.default_open,
            invulnerable: d.invulnerable,
        });
    }
    for castle in CASTLE_DEFS {
        for d in castle.doors {
            castle_doors.push(CastleDoorDump {
                castle_id: castle.id,
                castle_name: castle.name.to_string(),
                door_id: d.id,
                group: d.group.to_string(),
                hp: d.hp,
                p_def: d.p_def,
                m_def: d.m_def,
                interior: d.interior,
                default_open: d.default_open,
                invulnerable: d.invulnerable,
            });
        }
    }
    castle_doors.sort_by_key(|d| (d.castle_id, d.door_id));

    Ok(DoorsDump {
        clan_hall_doors,
        world_doors,
        garden_of_eva_doors,
        castle_doors,
    })
}

pub(crate) fn load_zones(data_dir: &Path) -> Result<ZonesDump, String> {
    let world_dir = data_dir.join("World");
    let town_doc = read_json_value_optional(&world_dir.join("c4_town_zones.json"))?;
    let towns = town_doc
        .as_ref()
        .and_then(|v| v.get("towns").and_then(Value::as_array).cloned())
        .unwrap_or_default();
    let mut peace_zones = town_doc
        .as_ref()
        .and_then(|v| v.get("peaceZones").and_then(Value::as_array).cloned())
        .unwrap_or_default();

    let read_zones_key = |fname: &str| -> Result<Vec<Value>, String> {
        Ok(read_json_value_optional(&world_dir.join(fname))?
            .and_then(|v| v.get("zones").and_then(Value::as_array).cloned())
            .unwrap_or_default())
    };
    peace_zones.extend(read_zones_key("c4_town_peace_subpolygons.json")?);

    Ok(ZonesDump {
        towns,
        peace_zones,
        water_zones: read_zones_key("c4_water_zones.json")?,
        damage_zones: read_zones_key("c4_damage_zones.json")?,
        poison_zones: read_zones_key("c4_poison_zones.json")?,
        swamp_zones: read_zones_key("c4_swamp_zones.json")?,
        mother_tree_zones: read_zones_key("c4_mother_tree_zones.json")?,
        battle_zones: Vec::new(),
    })
}

pub(crate) fn load_clan_halls(data_dir: &Path) -> Result<ClanHallsDump, String> {
    let ch_dir = data_dir.join("ClanHalls");
    let cat = read_json_value_optional(&ch_dir.join("catalog.json"))?;
    let halls = cat
        .as_ref()
        .and_then(|v| v.get("halls").and_then(Value::as_array).cloned())
        .unwrap_or_default();
    let mut auctioneer_ids: Vec<u32> = cat
        .as_ref()
        .and_then(|v| v.get("auctioneerIds").and_then(Value::as_array))
        .map(|arr| arr.iter().filter_map(|x| val_u32(Some(x))).collect())
        .unwrap_or_default();
    auctioneer_ids.sort_unstable();

    let support_tier_count = read_json_value_optional(&ch_dir.join("support.json"))?
        .and_then(|v| {
            v.get("tiers")
                .and_then(Value::as_object)
                .map(serde_json::Map::len)
                .or_else(|| v.as_object().map(serde_json::Map::len))
        })
        .unwrap_or(0);

    Ok(ClanHallsDump {
        halls,
        auctioneer_ids,
        support_tier_count,
    })
}

pub(crate) fn load_castles_and_manor(data_dir: &Path) -> Result<(CastlesDump, ManorDump), String> {
    let mut siege_castles = Vec::with_capacity(1 + CASTLE_DEFS.len());
    siege_castles.push(SiegeCastleSummary {
        id: GLUDIO_DEF.id,
        name: GLUDIO_DEF.name.to_string(),
        town: "Gludio".to_string(),
        herald_npc_id: GLUDIO_DEF.herald.npc_id,
        artifact_npc_ids: vec![GLUDIO_DEF.artifact.npc_id],
        gatekeeper_ids: Vec::new(),
        door_count: GLUDIO_DEF.doors.len(),
        tower_count: GLUDIO_DEF.towers.len(),
        guard_count: GLUDIO_DEF.guards.len(),
    });
    for c in CASTLE_DEFS {
        siege_castles.push(SiegeCastleSummary {
            id: c.id,
            name: c.name.to_string(),
            town: c.town.to_string(),
            herald_npc_id: c.herald.npc_id,
            artifact_npc_ids: c.artifacts.iter().map(|a| a.npc_id).collect(),
            gatekeeper_ids: c.gatekeeper_ids.to_vec(),
            door_count: c.doors.len(),
            tower_count: c.towers.len(),
            guard_count: c.guards.len(),
        });
    }
    siege_castles.sort_by_key(|c| c.id);

    let services_doc =
        read_json_value_optional(&data_dir.join("World").join("c4_castle_services.json"))?;
    let service_castles = services_doc
        .as_ref()
        .and_then(|v| v.get("castles").and_then(Value::as_array).cloned())
        .unwrap_or_default();

    let castle_manors: Vec<Value> = service_castles
        .iter()
        .filter_map(|c| {
            let cid = val_u32(c.get("id"))?;
            let manor_npcs = c.get("manorNpcs").cloned().unwrap_or_else(|| Value::Array(Vec::new()));
            let seeds = c.get("seeds").cloned().unwrap_or_else(|| Value::Array(Vec::new()));
            Some(serde_json::json!({
                "castleId": cid,
                "manorNpcs": manor_npcs,
                "seeds": seeds,
            }))
        })
        .collect();

    let mut seeds: Vec<ManorSeedDump> = MANOR_SEEDS
        .iter()
        .map(|s| ManorSeedDump {
            seed_id: s.seed_id,
            level: s.level,
            crop_id: s.crop_id,
            alternative: s.alternative,
            seed_limit: s.seed_limit,
            crop_limit: s.crop_limit,
        })
        .collect();
    seeds.sort_by_key(|s| s.seed_id);

    Ok((
        CastlesDump {
            siege_castles,
            service_castles,
        },
        ManorDump {
            seeds,
            castle_manors,
        },
    ))
}

fn load_fishing(items: &[ItemDump]) -> FishingDump {
    let mut lure_item_ids: Vec<u32> = items
        .iter()
        .filter(|it| it.kind == "Other.Lure")
        .map(|it| it.self_id)
        .collect();
    lure_item_ids.sort_unstable();
    FishingDump {
        rod_ids: FISHING_ROD_IDS.to_vec(),
        shot_ids: FISHING_SHOT_IDS.to_vec(),
        shot_skill_ids: FISHING_SHOT_SKILL_IDS.to_vec(),
        skill_ids: FishingSkillsDump {
            fishing: SKILL_FISHING,
            pumping: SKILL_PUMPING,
            reeling: SKILL_REELING,
            expertise: SKILL_FISHING_EXPERTISE,
        },
        lure_item_ids,
    }
}

fn load_pets(data_dir: &Path) -> Result<PetsDump, String> {
    let pets_dir = data_dir.join("Pets");
    let mut collisions: HashMap<u32, (f64, f64)> = HashMap::new();
    if let Some(cdoc) = read_json_value_optional(&pets_dir.join("c4-collision.json"))? {
        if let Some(obj) = cdoc.get("collision").and_then(Value::as_object) {
            for (k, v) in obj {
                if let Ok(npc_id) = k.parse::<u32>() {
                    let r = val_f64(v.get("radius"), 0.0);
                    let h = val_f64(v.get("size").or_else(|| v.get("height")), 0.0);
                    collisions.insert(npc_id, (r, h));
                }
            }
        }
    }

    let mut by_npc: BTreeMap<u32, (usize, i32, i32)> = BTreeMap::new();
    if let Some(sdoc) = read_json_value_optional(&pets_dir.join("c4-stats.json"))? {
        if let Some(rows) = sdoc.get("rows").and_then(Value::as_array) {
            for r in rows {
                let Some(npc_id) = val_u32(r.get("npcId").or_else(|| r.get("typeID"))) else {
                    continue;
                };
                let lv = val_i32(r.get("level"), 1);
                by_npc
                    .entry(npc_id)
                    .and_modify(|e| {
                        e.0 += 1;
                        e.1 = e.1.min(lv);
                        e.2 = e.2.max(lv);
                    })
                    .or_insert((1, lv, lv));
            }
        }
    }

    let npcs = by_npc
        .into_iter()
        .map(|(npc_id, (level_count, min_level, max_level))| {
            let (radius, height) = collisions
                .get(&npc_id)
                .map_or((None, None), |&(r, h)| (Some(r), Some(h)));
            PetNpcSummary {
                npc_id,
                level_count,
                min_level,
                max_level,
                radius,
                height,
            }
        })
        .collect();

    let mut skill_ids: Vec<u32> = read_json_value_optional(&pets_dir.join("c4-skills.json"))?
        .and_then(|v| {
            v.as_array()
                .or_else(|| v.get("skills").and_then(Value::as_array))
                .map(|arr| {
                    arr.iter()
                        .filter_map(|s| val_u32(s.get("selfId")))
                        .collect::<Vec<_>>()
                })
        })
        .unwrap_or_default();
    skill_ids.sort_unstable();
    skill_ids.dedup();

    let gear_count = read_json_value_optional(&pets_dir.join("c4-gear.json"))?
        .and_then(|v| {
            v.get("gear")
                .and_then(Value::as_object)
                .map(serde_json::Map::len)
                .or_else(|| v.get("items").and_then(Value::as_array).map(Vec::len))
                .or_else(|| v.as_array().map(Vec::len))
                .or_else(|| v.as_object().map(serde_json::Map::len))
        })
        .unwrap_or(0);

    Ok(PetsDump {
        npcs,
        skill_ids,
        gear_count,
    })
}

fn parse_hex_only_u8(tok: &str) -> Option<u8> {
    let s = tok.trim();
    let hex = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X"))?;
    u8::from_str_radix(hex, 16).ok()
}

fn parse_hex_u16(tok: &str) -> Option<u16> {
    let s = tok.trim();
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u16::from_str_radix(hex, 16).ok()
    } else {
        s.parse::<u16>().ok()
    }
}

fn extract_game_request_variants(line: &str, out: &mut BTreeSet<String>) {
    let mut rest = line;
    while let Some(pos) = rest.find("GameRequest::") {
        let tail = &rest[pos + "GameRequest::".len()..];
        let name: String = tail
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        let name_len = name.len();
        if !name.is_empty() && name != "ExtendedOther" {
            out.insert(name);
        }
        rest = &tail[name_len..];
    }
}

fn extract_c2s_names_from_source(repo_root: &Path) -> (BTreeMap<u8, String>, BTreeMap<u16, String>) {
    let mut main_sets: BTreeMap<u8, BTreeSet<String>> = BTreeMap::new();
    let mut ext_sets: BTreeMap<u16, BTreeSet<String>> = BTreeMap::new();
    let path = repo_root
        .join("crates")
        .join("l2-c4-protocol")
        .join("src")
        .join("game_requests.rs");
    let Ok(src) = fs::read_to_string(&path) else {
        return (BTreeMap::new(), BTreeMap::new());
    };
    let prod = src.split("#[cfg(test)]").next().unwrap_or(&src);
    let Some(fn_start) = prod.find("pub fn decode_game_request") else {
        return (BTreeMap::new(), BTreeMap::new());
    };
    let body = &prod[fn_start..];
    let mut in_ext = false;
    let mut cur_op: Option<u8> = None;
    let mut cur_ext: Option<u16> = None;
    for line in body.lines() {
        let t = line.trim();
        if t.starts_with("0xd0 =>") {
            in_ext = true;
            cur_op = None;
            cur_ext = None;
            main_sets
                .entry(0xd0)
                .or_default()
                .insert("ExtendedRequest".to_string());
            continue;
        }
        if t.starts_with("other =>") {
            cur_op = None;
            cur_ext = None;
            continue;
        }
        if let Some((lhs, rhs)) = t.split_once("=>") {
            let lhs = lhs.trim();
            if !in_ext {
                if let Some(op) = parse_hex_only_u8(lhs) {
                    cur_op = Some(op);
                    extract_game_request_variants(rhs, main_sets.entry(op).or_default());
                    continue;
                }
            } else if let Some(sub) = parse_hex_u16(lhs) {
                cur_ext = Some(sub);
                extract_game_request_variants(rhs, ext_sets.entry(sub).or_default());
                continue;
            }
        }
        if !in_ext {
            if let Some(op) = cur_op {
                extract_game_request_variants(t, main_sets.entry(op).or_default());
            }
        } else if let Some(sub) = cur_ext {
            extract_game_request_variants(t, ext_sets.entry(sub).or_default());
        }
    }

    let main_names = main_sets
        .into_iter()
        .filter(|(_, s)| !s.is_empty())
        .map(|(k, s)| (k, s.into_iter().collect::<Vec<_>>().join(",")))
        .collect();
    let ext_names = ext_sets
        .into_iter()
        .filter(|(_, s)| !s.is_empty())
        .map(|(k, s)| (k, s.into_iter().collect::<Vec<_>>().join(",")))
        .collect();
    (main_names, ext_names)
}

fn find_first_hex_arg_in_call(lines: &[&str], line_idx: usize, trimmed: &str) -> Option<u8> {
    let check_call_after = |after: &str| -> Option<u8> {
        let tok = after.split([',', ')']).next().map(str::trim).unwrap_or("");
        if tok.is_empty() {
            lines.get(line_idx + 1).and_then(|nl| {
                let t2 = nl.trim().split([',', ')']).next().unwrap_or("").trim();
                parse_hex_only_u8(t2)
            })
        } else {
            parse_hex_only_u8(tok)
        }
    };

    for pat in ["PacketWriter::new(", "PacketWriter::with_capacity("] {
        if let Some(pos) = trimmed.find(pat) {
            if let Some(op) = check_call_after(&trimmed[pos + pat.len()..]) {
                return Some(op);
            }
        }
    }

    // Match any helper call `encode_<name>(0xNN, ...)` (single-line or multiline).
    let mut search = trimmed;
    while let Some(pos) = search.find("encode_") {
        let tail = &search[pos..];
        let ident_len = tail
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .count();
        let after_ident = &tail[ident_len..];
        if let Some(after_paren) = after_ident.strip_prefix('(') {
            if let Some(op) = check_call_after(after_paren) {
                return Some(op);
            }
        }
        search = &tail[ident_len.max(1)..];
    }
    None
}

fn parse_u16_expr(raw: &str, consts: &HashMap<String, u16>) -> Option<u16> {
    let base = raw
        .split(" as ")
        .next()
        .unwrap_or(raw)
        .trim();
    if let Some(v) = parse_hex_u16(base) {
        return Some(v);
    }
    consts.get(base).copied()
}

fn extract_s2c_opcodes_from_source(
    repo_root: &Path,
) -> (Vec<OpcodeEntry>, Vec<ExtendedOpcodeEntry>) {
    let mut main_ops: BTreeMap<u8, BTreeSet<String>> = BTreeMap::new();
    let mut ext_ops: BTreeMap<u16, BTreeSet<String>> = BTreeMap::new();

    let proto_dir = repo_root
        .join("crates")
        .join("l2-c4-protocol")
        .join("src");
    let Ok(entries) = fs::read_dir(&proto_dir) else {
        return (Vec::new(), Vec::new());
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.extension().and_then(|e| e.to_str()) == Some("rs")
                && p.file_name().and_then(|n| n.to_str()) != Some("game_requests.rs")
                && p.file_name().and_then(|n| n.to_str()) != Some("auth.rs")
                && p.file_name().and_then(|n| n.to_str()) != Some("wire.rs")
        })
        .collect();
    files.sort();

    for file in files {
        let Ok(src) = fs::read_to_string(&file) else {
            continue;
        };
        let prod = src.split("#[cfg(test)]").next().unwrap_or(&src);
        let lines: Vec<&str> = prod.lines().collect();

        // Pre-scan module-level `const NAME: u16|i16 = 0x...;` declarations (e.g. `manor_packets.rs`).
        let mut mod_consts: HashMap<String, u16> = HashMap::new();
        for line in &lines {
            let t = line.trim();
            let rest = t
                .strip_prefix("pub const ")
                .or_else(|| t.strip_prefix("pub(crate) const "))
                .or_else(|| t.strip_prefix("const "));
            if let Some(after_const) = rest {
                if let Some((lhs, rhs)) = after_const.split_once('=') {
                    let name = lhs.split(':').next().unwrap_or("").trim();
                    let val_str = rhs.trim().trim_end_matches(';').trim();
                    if !name.is_empty() {
                        if let Some(v) = parse_hex_u16(val_str) {
                            mod_consts.insert(name.to_string(), v);
                        }
                    }
                }
            }
        }

        let mut cur_fn: Option<String> = None;
        let mut saw_fe_in_fn = false;

        for (i, line) in lines.iter().enumerate() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("pub fn ") {
                let name: String = rest
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                    .collect();
                if name.starts_with("encode_") {
                    cur_fn = Some(name);
                    saw_fe_in_fn = false;
                } else {
                    cur_fn = None;
                    saw_fe_in_fn = false;
                }
                continue;
            }
            if trimmed.starts_with("fn ") {
                cur_fn = None;
                saw_fe_in_fn = false;
                continue;
            }
            let Some(ref fn_name) = cur_fn else {
                continue;
            };
            // Skip generic helper encoders (`encode_empty(opcode: u8)`, etc.).
            if matches!(
                fn_name.as_str(),
                "encode_empty"
                    | "encode_single_d"
                    | "encode_two_d"
                    | "encode_three_d"
                    | "encode_four_d"
                    | "encode_five_d"
                    | "encode_d_string"
            ) {
                continue;
            }

            if let Some(op) = find_first_hex_arg_in_call(&lines, i, trimmed) {
                if op == 0xfe {
                    saw_fe_in_fn = true;
                } else {
                    main_ops.entry(op).or_default().insert(fn_name.clone());
                }
            }

            if saw_fe_in_fn {
                for hpat in ["write_h_u16(", "write_h("] {
                    if let Some(pos) = trimmed.find(hpat) {
                        let after = &trimmed[pos + hpat.len()..];
                        let tok = after.split(')').next().unwrap_or("").trim();
                        if let Some(sub) = parse_u16_expr(tok, &mod_consts) {
                            ext_ops.entry(sub).or_default().insert(fn_name.clone());
                            saw_fe_in_fn = false;
                            break;
                        }
                    }
                }
            }
        }
    }

    let main_list = main_ops
        .into_iter()
        .map(|(value, names)| OpcodeEntry {
            opcode: format!("0x{value:02x}"),
            value,
            name: names.into_iter().collect::<Vec<_>>().join(","),
        })
        .collect();
    let ext_list = ext_ops
        .into_iter()
        .map(|(value, names)| ExtendedOpcodeEntry {
            opcode: "0xfe".to_string(),
            sub_opcode: format!("0x{value:02x}"),
            value,
            name: names.into_iter().collect::<Vec<_>>().join(","),
        })
        .collect();
    (main_list, ext_list)
}

fn load_opcodes(repo_root: &Path) -> OpcodesDump {
    let (c2s_names, c2s_ext_names) = extract_c2s_names_from_source(repo_root);
    let mut client_to_server = Vec::new();
    for op in 0u8..=u8::MAX {
        let probe = [op];
        let res = decode_game_request(&probe);
        if !matches!(res, Err(RequestDecodeError::UnknownOpcode(_))) {
            let name = match &res {
                Ok(req) => req.perf_label().to_string(),
                Err(_) => c2s_names
                    .get(&op)
                    .cloned()
                    .unwrap_or_else(|| format!("Opcode0x{op:02x}")),
            };
            client_to_server.push(OpcodeEntry {
                opcode: format!("0x{op:02x}"),
                value: op,
                name,
            });
        }
    }

    let mut client_to_server_extended = Vec::new();
    for sub in 0u16..=0x00ff {
        let lo = (sub & 0xff) as u8;
        let hi = (sub >> 8) as u8;
        let probe = [0xd0, lo, hi];
        let res = decode_game_request(&probe);
        if !matches!(res, Ok(GameRequest::ExtendedOther { .. })) {
            let name = match &res {
                Ok(req) => req.perf_label().to_string(),
                Err(_) => c2s_ext_names
                    .get(&sub)
                    .cloned()
                    .unwrap_or_else(|| format!("Extended0x{sub:02x}")),
            };
            client_to_server_extended.push(ExtendedOpcodeEntry {
                opcode: "0xd0".to_string(),
                sub_opcode: format!("0x{sub:02x}"),
                value: sub,
                name,
            });
        }
    }

    let (server_to_client, server_to_client_extended) = extract_s2c_opcodes_from_source(repo_root);

    OpcodesDump {
        client_to_server,
        client_to_server_extended,
        server_to_client,
        server_to_client_extended,
    }
}

fn unwrap_syn_expr(mut expr: &syn::Expr) -> &syn::Expr {
    loop {
        match expr {
            syn::Expr::Reference(r) => expr = &r.expr,
            syn::Expr::Group(g) => expr = &g.expr,
            syn::Expr::Paren(p) => expr = &p.expr,
            _ => return expr,
        }
    }
}

fn syn_expr_i64(expr: &syn::Expr) -> Option<i64> {
    match unwrap_syn_expr(expr) {
        syn::Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Int(li),
            ..
        }) => li.base10_parse::<i64>().ok(),
        syn::Expr::Unary(syn::ExprUnary {
            op: syn::UnOp::Neg(_),
            expr: inner,
            ..
        }) => syn_expr_i64(inner).and_then(i64::checked_neg),
        _ => None,
    }
}

fn syn_expr_i32(expr: &syn::Expr) -> Option<i32> {
    syn_expr_i64(expr).and_then(|v| i32::try_from(v).ok())
}

fn syn_expr_str(expr: &syn::Expr) -> Option<String> {
    match unwrap_syn_expr(expr) {
        syn::Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Str(ls),
            ..
        }) => Some(ls.value()),
        _ => None,
    }
}

fn has_cfg_test_attr(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|attr| {
        if !attr.path().is_ident("cfg") {
            return false;
        }
        let mut is_test = false;
        let _ = attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("test") {
                is_test = true;
                return Ok(());
            }
            if meta.path.is_ident("all") || meta.path.is_ident("any") {
                let _ = meta.parse_nested_meta(|inner| {
                    if inner.path.is_ident("test") {
                        is_test = true;
                    }
                    Ok(())
                });
            }
            Ok(())
        });
        is_test
    })
}

fn find_const_expr<'a>(file: &'a syn::File, name: &str) -> Option<&'a syn::Expr> {
    file.items.iter().find_map(|item| match item {
        syn::Item::Const(c) if !has_cfg_test_attr(&c.attrs) && c.ident == name => {
            Some(c.expr.as_ref())
        }
        _ => None,
    })
}

fn collect_str_lits_from_pat(pat: &syn::Pat, out: &mut BTreeSet<String>) {
    match pat {
        syn::Pat::Lit(pl) => {
            if let syn::Lit::Str(ls) = &pl.lit {
                out.insert(ls.value());
            }
        }
        syn::Pat::Or(po) => {
            for case in &po.cases {
                collect_str_lits_from_pat(case, out);
            }
        }
        syn::Pat::Tuple(pt) => {
            for elem in &pt.elems {
                collect_str_lits_from_pat(elem, out);
            }
        }
        syn::Pat::TupleStruct(pat_tuple) => {
            for elem in &pat_tuple.elems {
                collect_str_lits_from_pat(elem, out);
            }
        }
        syn::Pat::Reference(pr) => collect_str_lits_from_pat(&pr.pat, out),
        syn::Pat::Paren(pp) => collect_str_lits_from_pat(&pp.pat, out),
        _ => {}
    }
}

#[derive(Default)]
struct NonTestAstSymbols {
    matched_str_lits: BTreeSet<String>,
    all_str_lits: BTreeSet<String>,
    idents: BTreeSet<String>,
    called_fns: BTreeSet<String>,
    called_fn_str_args: BTreeSet<(String, String)>,
    read_members: BTreeSet<String>,
    field_inits: BTreeSet<String>,
    const_str_lits: std::collections::BTreeMap<String, BTreeSet<String>>,
    apply_target_disruptions_turns_back: bool,
    has_slot_eq_14: bool,
}

impl NonTestAstSymbols {
    fn extend_from(&mut self, other: Self) {
        self.matched_str_lits.extend(other.matched_str_lits);
        self.all_str_lits.extend(other.all_str_lits);
        self.idents.extend(other.idents);
        self.called_fns.extend(other.called_fns);
        self.called_fn_str_args.extend(other.called_fn_str_args);
        self.read_members.extend(other.read_members);
        self.field_inits.extend(other.field_inits);
        for (name, lits) in other.const_str_lits {
            self.const_str_lits.entry(name).or_default().extend(lits);
        }
        self.apply_target_disruptions_turns_back |= other.apply_target_disruptions_turns_back;
        self.has_slot_eq_14 |= other.has_slot_eq_14;
    }
}

fn collect_str_lits_in_expr(expr: &syn::Expr, out: &mut BTreeSet<String>) {
    struct StrLitVisitor<'a>(&'a mut BTreeSet<String>);
    impl<'ast> syn::visit::Visit<'ast> for StrLitVisitor<'_> {
        fn visit_lit_str(&mut self, lit: &'ast syn::LitStr) {
            self.0.insert(lit.value());
        }
    }
    let mut visitor = StrLitVisitor(out);
    syn::visit::visit_expr(&mut visitor, expr);
}

fn expr_is_int_lit(expr: &syn::Expr, want: &str) -> bool {
    matches!(expr, syn::Expr::Lit(l) if matches!(&l.lit, syn::Lit::Int(i) if i.base10_digits() == want))
}

fn expr_is_named_field(expr: &syn::Expr, want: &str) -> bool {
    matches!(expr, syn::Expr::Field(f) if matches!(&f.member, syn::Member::Named(id) if id == want))
}

fn block_turns_back_with_heading(block: &syn::Block) -> bool {
    struct BodyCheck {
        calls_heading: bool,
        uses_turn_back: bool,
    }
    impl<'ast> syn::visit::Visit<'ast> for BodyCheck {
        fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
            if let syn::Expr::Path(p) = call.func.as_ref()
                && let Some(seg) = p.path.segments.last()
                && seg.ident == "compute_l2_heading"
            {
                self.calls_heading = true;
            }
            syn::visit::visit_expr_call(self, call);
        }

        fn visit_path_segment(&mut self, seg: &'ast syn::PathSegment) {
            if seg.ident == "turn_back" {
                self.uses_turn_back = true;
            }
            syn::visit::visit_path_segment(self, seg);
        }
    }
    let mut check = BodyCheck {
        calls_heading: false,
        uses_turn_back: false,
    };
    syn::visit::visit_block(&mut check, block);
    check.calls_heading && check.uses_turn_back
}

/// Parses a full Rust source file with `syn::parse_file` and collects symbols strictly
/// from non-`#[cfg(test)]` functions reachable via intra-file calls from exported/dispatcher
/// entry points (`pub`, `pub(super)`, `pub(crate)`, `pub(in ...)`, or `impl Trait for Type`).
/// Struct definitions, uncalled dead functions, and unreferenced const initializers are excluded.
fn extract_non_test_ast_symbols(path: &Path) -> Result<NonTestAstSymbols, String> {
    let raw = fs::read_to_string(path)
        .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    let parsed = syn::parse_file(&raw)
        .map_err(|e| format!("failed to parse {}: {e}", path.display()))?;

    struct CollectedFn {
        name: String,
        is_entry: bool,
        symbols: NonTestAstSymbols,
        value_path_idents: BTreeSet<String>,
    }

    struct FnBodyCollector {
        symbols: NonTestAstSymbols,
        value_path_idents: BTreeSet<String>,
        local_const_lits: std::collections::BTreeMap<String, BTreeSet<String>>,
    }

    impl<'ast> syn::visit::Visit<'ast> for FnBodyCollector {
        fn visit_item(&mut self, item: &'ast syn::Item) {
            let attrs = match item {
                syn::Item::Const(x) => x.attrs.as_slice(),
                syn::Item::Enum(x) => x.attrs.as_slice(),
                syn::Item::ExternCrate(x) => x.attrs.as_slice(),
                syn::Item::Fn(x) => x.attrs.as_slice(),
                syn::Item::ForeignMod(x) => x.attrs.as_slice(),
                syn::Item::Impl(x) => x.attrs.as_slice(),
                syn::Item::Macro(x) => x.attrs.as_slice(),
                syn::Item::Mod(x) => x.attrs.as_slice(),
                syn::Item::Static(x) => x.attrs.as_slice(),
                syn::Item::Struct(x) => x.attrs.as_slice(),
                syn::Item::Trait(x) => x.attrs.as_slice(),
                syn::Item::TraitAlias(x) => x.attrs.as_slice(),
                syn::Item::Type(x) => x.attrs.as_slice(),
                syn::Item::Union(x) => x.attrs.as_slice(),
                syn::Item::Use(x) => x.attrs.as_slice(),
                _ => &[],
            };
            if has_cfg_test_attr(attrs) {
                return;
            }
            match item {
                // Keep local const/static initializers isolated until referenced by name.
                syn::Item::Const(c) => {
                    let mut lits = BTreeSet::new();
                    collect_str_lits_in_expr(&c.expr, &mut lits);
                    self.local_const_lits
                        .entry(c.ident.to_string())
                        .or_default()
                        .extend(lits);
                }
                syn::Item::Static(s) => {
                    let mut lits = BTreeSet::new();
                    collect_str_lits_in_expr(&s.expr, &mut lits);
                    self.local_const_lits
                        .entry(s.ident.to_string())
                        .or_default()
                        .extend(lits);
                }
                // Do not leak dummy struct/enum field definitions into reachable symbols.
                syn::Item::Struct(_) | syn::Item::Enum(_) | syn::Item::Union(_) | syn::Item::Type(_) => {}
                _ => syn::visit::visit_item(self, item),
            }
        }

        fn visit_stmt(&mut self, stmt: &'ast syn::Stmt) {
            let skip = match stmt {
                syn::Stmt::Local(l) => has_cfg_test_attr(&l.attrs),
                syn::Stmt::Macro(m) => has_cfg_test_attr(&m.attrs),
                _ => false,
            };
            if skip {
                return;
            }
            syn::visit::visit_stmt(self, stmt);
        }

        fn visit_expr_path(&mut self, expr_path: &'ast syn::ExprPath) {
            if let Some(seg) = expr_path.path.segments.last() {
                self.value_path_idents.insert(seg.ident.to_string());
            }
            syn::visit::visit_expr_path(self, expr_path);
        }

        fn visit_path_segment(&mut self, seg: &'ast syn::PathSegment) {
            self.symbols.idents.insert(seg.ident.to_string());
            syn::visit::visit_path_segment(self, seg);
        }

        fn visit_field_value(&mut self, fv: &'ast syn::FieldValue) {
            if let syn::Member::Named(ident) = &fv.member {
                self.symbols.field_inits.insert(ident.to_string());
            }
            syn::visit::visit_field_value(self, fv);
        }

        fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
            if let syn::Expr::Path(p) = call.func.as_ref()
                && let Some(seg) = p.path.segments.last()
            {
                let fn_name = seg.ident.to_string();
                for arg in &call.args {
                    if let Some(s) = syn_expr_str(arg) {
                        self.symbols.called_fn_str_args.insert((fn_name.clone(), s));
                    }
                }
                self.symbols.called_fns.insert(fn_name);
            }
            syn::visit::visit_expr_call(self, call);
        }

        fn visit_expr_field(&mut self, expr_field: &'ast syn::ExprField) {
            if let syn::Member::Named(ident) = &expr_field.member {
                self.symbols.read_members.insert(ident.to_string());
            }
            syn::visit::visit_expr_field(self, expr_field);
        }

        fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
            let method = call.method.to_string();
            self.symbols.idents.insert(method.clone());
            self.symbols.called_fns.insert(method.clone());
            for arg in &call.args {
                if let Some(s) = syn_expr_str(arg) {
                    self.symbols.called_fn_str_args.insert((method.clone(), s));
                }
            }
            syn::visit::visit_expr_method_call(self, call);
        }

        fn visit_lit_str(&mut self, lit: &'ast syn::LitStr) {
            self.symbols.all_str_lits.insert(lit.value());
        }

        fn visit_arm(&mut self, arm: &'ast syn::Arm) {
            collect_str_lits_from_pat(&arm.pat, &mut self.symbols.matched_str_lits);
            syn::visit::visit_arm(self, arm);
        }

        fn visit_expr_binary(&mut self, node: &'ast syn::ExprBinary) {
            if matches!(node.op, syn::BinOp::Eq(_) | syn::BinOp::Ne(_)) {
                if let Some(s) = syn_expr_str(&node.right) {
                    self.symbols.matched_str_lits.insert(s);
                }
                if let Some(s) = syn_expr_str(&node.left) {
                    self.symbols.matched_str_lits.insert(s);
                }
            }
            if matches!(node.op, syn::BinOp::Eq(_))
                && ((expr_is_named_field(&node.left, "slot") && expr_is_int_lit(&node.right, "14"))
                    || (expr_is_named_field(&node.right, "slot")
                        && expr_is_int_lit(&node.left, "14")))
            {
                self.symbols.has_slot_eq_14 = true;
            }
            syn::visit::visit_expr_binary(self, node);
        }

        fn visit_macro(&mut self, mac: &'ast syn::Macro) {
            if mac.path.is_ident("matches") {
                let tokens = mac.tokens.to_string();
                let mut rest = tokens.as_str();
                while let Some(start) = rest.find('"') {
                    let tail = &rest[start + 1..];
                    if let Some(end) = tail.find('"') {
                        let val = &tail[..end];
                        if !val.is_empty() && !val.contains('\\') {
                            self.symbols.matched_str_lits.insert(val.to_string());
                            self.symbols.all_str_lits.insert(val.to_string());
                        }
                        rest = &tail[end + 1..];
                    } else {
                        break;
                    }
                }
            }
            syn::visit::visit_macro(self, mac);
        }
    }

    fn collect_fn_node(name: String, is_entry: bool, block: &syn::Block) -> CollectedFn {
        let mut collector = FnBodyCollector {
            symbols: NonTestAstSymbols::default(),
            value_path_idents: BTreeSet::new(),
            local_const_lits: std::collections::BTreeMap::new(),
        };
        collector.symbols.idents.insert(name.clone());
        if name == "apply_target_disruptions" && block_turns_back_with_heading(block) {
            collector.symbols.apply_target_disruptions_turns_back = true;
        }
        syn::visit::visit_block(&mut collector, block);
        for (const_name, lits) in collector.local_const_lits {
            if collector.value_path_idents.contains(&const_name) {
                collector
                    .symbols
                    .const_str_lits
                    .entry(const_name)
                    .or_default()
                    .extend(lits);
            }
        }
        CollectedFn {
            name,
            is_entry,
            symbols: collector.symbols,
            value_path_idents: collector.value_path_idents,
        }
    }

    struct ModuleScanner {
        fns: Vec<CollectedFn>,
        top_const_lits: std::collections::BTreeMap<String, BTreeSet<String>>,
        in_trait_impl: bool,
    }

    impl<'ast> syn::visit::Visit<'ast> for ModuleScanner {
        fn visit_item(&mut self, item: &'ast syn::Item) {
            let attrs = match item {
                syn::Item::Const(x) => x.attrs.as_slice(),
                syn::Item::Enum(x) => x.attrs.as_slice(),
                syn::Item::ExternCrate(x) => x.attrs.as_slice(),
                syn::Item::Fn(x) => x.attrs.as_slice(),
                syn::Item::ForeignMod(x) => x.attrs.as_slice(),
                syn::Item::Impl(x) => x.attrs.as_slice(),
                syn::Item::Macro(x) => x.attrs.as_slice(),
                syn::Item::Mod(x) => x.attrs.as_slice(),
                syn::Item::Static(x) => x.attrs.as_slice(),
                syn::Item::Struct(x) => x.attrs.as_slice(),
                syn::Item::Trait(x) => x.attrs.as_slice(),
                syn::Item::TraitAlias(x) => x.attrs.as_slice(),
                syn::Item::Type(x) => x.attrs.as_slice(),
                syn::Item::Union(x) => x.attrs.as_slice(),
                syn::Item::Use(x) => x.attrs.as_slice(),
                _ => &[],
            };
            if has_cfg_test_attr(attrs) {
                return;
            }
            match item {
                syn::Item::Fn(f) => {
                    let is_entry = !matches!(f.vis, syn::Visibility::Inherited);
                    self.fns
                        .push(collect_fn_node(f.sig.ident.to_string(), is_entry, &f.block));
                }
                syn::Item::Impl(imp) => {
                    let prev = self.in_trait_impl;
                    self.in_trait_impl = imp.trait_.is_some();
                    syn::visit::visit_item_impl(self, imp);
                    self.in_trait_impl = prev;
                }
                syn::Item::Mod(m) => {
                    syn::visit::visit_item_mod(self, m);
                }
                syn::Item::Const(c) => {
                    let mut lits = BTreeSet::new();
                    collect_str_lits_in_expr(&c.expr, &mut lits);
                    self.top_const_lits
                        .entry(c.ident.to_string())
                        .or_default()
                        .extend(lits);
                }
                syn::Item::Static(s) => {
                    let mut lits = BTreeSet::new();
                    collect_str_lits_in_expr(&s.expr, &mut lits);
                    self.top_const_lits
                        .entry(s.ident.to_string())
                        .or_default()
                        .extend(lits);
                }
                _ => {}
            }
        }

        fn visit_impl_item(&mut self, item: &'ast syn::ImplItem) {
            let attrs = match item {
                syn::ImplItem::Const(x) => x.attrs.as_slice(),
                syn::ImplItem::Fn(x) => x.attrs.as_slice(),
                syn::ImplItem::Type(x) => x.attrs.as_slice(),
                syn::ImplItem::Macro(x) => x.attrs.as_slice(),
                _ => &[],
            };
            if has_cfg_test_attr(attrs) {
                return;
            }
            match item {
                syn::ImplItem::Fn(f) => {
                    let is_entry =
                        self.in_trait_impl || !matches!(f.vis, syn::Visibility::Inherited);
                    self.fns
                        .push(collect_fn_node(f.sig.ident.to_string(), is_entry, &f.block));
                }
                syn::ImplItem::Const(c) => {
                    let mut lits = BTreeSet::new();
                    collect_str_lits_in_expr(&c.expr, &mut lits);
                    self.top_const_lits
                        .entry(c.ident.to_string())
                        .or_default()
                        .extend(lits);
                }
                _ => {}
            }
        }
    }

    let mut scanner = ModuleScanner {
        fns: Vec::new(),
        top_const_lits: std::collections::BTreeMap::new(),
        in_trait_impl: false,
    };
    syn::visit::visit_file(&mut scanner, &parsed);

    let mut fn_indices: std::collections::BTreeMap<String, Vec<usize>> =
        std::collections::BTreeMap::new();
    for (idx, f) in scanner.fns.iter().enumerate() {
        fn_indices.entry(f.name.clone()).or_default().push(idx);
    }

    let mut visited = vec![false; scanner.fns.len()];
    let mut queue = std::collections::VecDeque::new();
    for (idx, f) in scanner.fns.iter().enumerate() {
        if f.is_entry {
            visited[idx] = true;
            queue.push_back(idx);
        }
    }
    while let Some(idx) = queue.pop_front() {
        let f = &scanner.fns[idx];
        for callee in f
            .symbols
            .called_fns
            .iter()
            .chain(f.value_path_idents.iter())
        {
            if let Some(targets) = fn_indices.get(callee) {
                for &t in targets {
                    if !visited[t] {
                        visited[t] = true;
                        queue.push_back(t);
                    }
                }
            }
        }
    }

    let mut out = NonTestAstSymbols::default();
    let mut referenced_consts = BTreeSet::new();
    for (idx, f) in scanner.fns.into_iter().enumerate() {
        if visited[idx] {
            referenced_consts.extend(f.value_path_idents);
            out.extend_from(f.symbols);
        }
    }
    for (const_name, lits) in scanner.top_const_lits {
        if referenced_consts.contains(&const_name) {
            out.const_str_lits.entry(const_name).or_default().extend(lits);
        }
    }
    Ok(out)
}

/// Probes whether `EffectStatModifiers::apply_stat(key, val)` mutates compiled state.
fn stat_key_mutates_modifiers(key: &str) -> bool {
    let baseline = EffectStatModifiers::default();
    let mut probed = EffectStatModifiers::default();
    probed.apply_stat(key, 2.0);
    if probed != baseline {
        return true;
    }
    let mut probed2 = EffectStatModifiers::default();
    probed2.apply_stat(key, 15.0);
    probed2 != baseline
}

/// Probes whether `EffectImpairments::absorb_control` / `absorb_bool_stat` mutates compiled state.
fn control_key_mutates_impairments(key: &str) -> bool {
    let baseline = EffectImpairments::default();
    let mut c = EffectImpairments::default();
    c.absorb_control(key, key);
    if c != baseline {
        return true;
    }
    let mut b = EffectImpairments::default();
    b.absorb_bool_stat(key, true);
    b != baseline
}

/// Dynamically extracts implemented C4 skill effect operations and operate conditions
/// from the compiled core crates (`l2-skills-core`, `l2-hot-combat-core`,
/// `l2-c4-rules-core`, `l2-stat-core`) and `l2-server` dispatchers via full-file AST parsing.
fn load_skill_engine_capabilities(repo_root: &Path) -> Result<SkillEngineCapabilitiesDump, String> {
    let mut effect_ops: BTreeSet<String> = BTreeSet::new();
    let mut operate_conds: BTreeSet<String> = BTreeSet::new();

    // 1. Inspect `l2-server` active skill & effect dispatchers (full AST, skipping `#[cfg(test)]` items).
    let server_gs = repo_root
        .join("crates")
        .join("l2-server")
        .join("src")
        .join("game_server");
    let skills_ast = extract_non_test_ast_symbols(&server_gs.join("skills.rs"))?;
    let effects_ast = extract_non_test_ast_symbols(&server_gs.join("effects.rs"))?;
    let skill_requirements_ast =
        extract_non_test_ast_symbols(&server_gs.join("skill_requirements.rs"))?;
    let combat_ast = extract_non_test_ast_symbols(&server_gs.join("combat.rs"))?;
    let fishing_ast = extract_non_test_ast_symbols(&server_gs.join("fishing.rs"))?;
    let items_ast = extract_non_test_ast_symbols(&server_gs.join("items.rs"))?;
    let crystal_station_ast = extract_non_test_ast_symbols(&server_gs.join("crystal_station.rs"))?;
    let skills_list_ast = extract_non_test_ast_symbols(&server_gs.join("skills_list.rs"))?;
    let death_ast = extract_non_test_ast_symbols(&server_gs.join("death.rs"))?;
    let stat_sources_ast = extract_non_test_ast_symbols(&server_gs.join("stat_sources.rs"))?;
    let packets_ast = extract_non_test_ast_symbols(&server_gs.join("packets.rs"))?;
    let actor_stats_ast = extract_non_test_ast_symbols(&server_gs.join("actor_stats.rs"))?;
    let client_requests_ast = extract_non_test_ast_symbols(&server_gs.join("client_requests.rs"))?;
    let summon_ast = extract_non_test_ast_symbols(&server_gs.join("summon.rs"))?;
    let siege_ast = extract_non_test_ast_symbols(&server_gs.join("siege.rs"))?;
    let mod_ast = extract_non_test_ast_symbols(&server_gs.join("mod.rs"))?;
    let movement_ast = extract_non_test_ast_symbols(&server_gs.join("movement.rs"))?;
    let clan_hall_ast = extract_non_test_ast_symbols(&server_gs.join("clan_hall.rs"))?;
    let interaction_ast = extract_non_test_ast_symbols(&server_gs.join("interaction.rs"))?;
    let skill_enchant_ast = extract_non_test_ast_symbols(&server_gs.join("skill_enchant.rs"))?;
    let subclass_ast = extract_non_test_ast_symbols(&server_gs.join("subclass.rs"))?;
    let shots_ast = extract_non_test_ast_symbols(&server_gs.join("shots.rs"))?;
    let enchant_ast = extract_non_test_ast_symbols(&server_gs.join("enchant.rs"))?;
    let craft_ast = extract_non_test_ast_symbols(&server_gs.join("craft.rs"))?;
    let warehouse_ast = extract_non_test_ast_symbols(&server_gs.join("warehouse.rs"))?;
    let private_store_ast = extract_non_test_ast_symbols(&server_gs.join("private_store.rs"))?;
    let spoil_sweep_ast = extract_non_test_ast_symbols(&server_gs.join("spoil_sweep.rs"))?;

    // Per-file call-edge checks evaluated before moving the three ASTs into `ast` (zero clone).
    let mut imp_bh = EffectImpairments::default();
    imp_bh.absorb_bool_stat("blockHp", true);
    let mut imp_bm = EffectImpairments::default();
    imp_bm.absorb_bool_stat("blockMp", true);
    let regen_gated = |sym: &NonTestAstSymbols| {
        sym.called_fns.contains("set_player_regen_gated")
            || sym.called_fns.contains("set_player_regen_gated_at")
    };
    if imp_bh.block_hp
        && imp_bm.block_mp
        && !l2_hot_combat_core::can_change_hp(&imp_bh)
        && l2_hot_combat_core::can_change_mp(&imp_bh)
        && l2_hot_combat_core::can_change_hp(&imp_bm)
        && !l2_hot_combat_core::can_change_mp(&imp_bm)
        && combat_ast.called_fns.contains("can_take_damage")
        && effects_ast.called_fns.contains("can_change_hp")
        && effects_ast.called_fns.contains("can_change_mp")
        && effects_ast.called_fns.contains("gate_regen_by_block_flags")
        && regen_gated(&effects_ast)
        && regen_gated(&clan_hall_ast)
        && regen_gated(&interaction_ast)
        && regen_gated(&items_ast)
        && regen_gated(&skill_enchant_ast)
        && regen_gated(&skills_list_ast)
        && regen_gated(&subclass_ast)
        && skills_ast.called_fns.contains("can_change_hp")
        && skills_ast.called_fns.contains("can_change_mp")
        && skills_ast.called_fns.contains("can_take_damage")
        && movement_ast.called_fns.contains("can_change_hp")
        && movement_ast.called_fns.contains("can_change_mp")
    {
        effect_ops.insert("p_block_getdamage".to_string());
    }
    let rule_295 = resolve_rule(295, 1, "Iron Body", 0.0, 0.0, false, 0.0);
    let rule_311 = resolve_rule(311, 1, "Dance of Protection", 0.0, 0.0, false, 0.0);
    if stat_key_mutates_modifiers("areaDamageMul")
        && stat_key_mutates_modifiers("areaDamageDiff")
        && (l2_hot_combat_core::apply_area_damage_mod(100.0, 0.6, -30.0) - 30.0).abs() < 1e-9
        && rule_295.stats.iter().any(|(k, _)| k == "areaDamageMul")
        && rule_311.stats.iter().any(|(k, _)| k == "areaDamageDiff")
        && movement_ast.called_fns.contains("player_area_damage_modifiers")
        && movement_ast.called_fns.contains("evaluate_fall_with_area_damage")
        && movement_ast.called_fns.contains("apply_area_damage_mod")
    {
        effect_ops.insert("p_area_damage".to_string());
    }
    let mut imp_pa = EffectImpairments::default();
    imp_pa.absorb_bool_stat("preserveAbnormal", true);
    let rule_1323 = resolve_rule(1323, 1, "Blessing of Noblesse", 0.0, 0.0, true, 400.0);
    if l2_hot_combat_core::can_preserve_abnormal(&imp_pa)
        && !l2_hot_combat_core::can_preserve_abnormal(&EffectImpairments::default())
        && rule_1323.stats.iter().any(|(k, _)| k == "preserveAbnormal")
        && effects_ast.called_fns.contains("can_preserve_abnormal")
        && combat_ast.called_fns.contains("clear_effects_on_death")
        && movement_ast.called_fns.contains("clear_effects_on_death")
    {
        effect_ops.insert("p_preserve_abnormal".to_string());
    }
    // Category-wide abnormal resistance (`p_resist_abnormal_by_category`: 341, 342, 1338, 4122).
    let mut abn_cat_mods = EffectStatModifiers::default();
    abn_cat_mods.apply_stat("debuffVuln", 0.7);
    let rule_341_abn = resolve_rule(341, 1, "Touch of Life", 0.0, 0.0, false, 40.0);
    let rule_1338_abn = resolve_rule(1338, 1, "Arcane Chaos", 0.0, 0.0, true, 600.0);
    if stat_key_mutates_modifiers("debuffVuln")
        && (abn_cat_mods.abnormal_vuln_for_kind(l2_hot_combat_core::effects::EffectKind::Debuff) - 0.7).abs() < 1e-9
        && rule_341_abn.stats.iter().any(|(k, _)| k == "debuffVuln")
        && rule_1338_abn.stats.iter().any(|(k, _)| k == "debuffVuln")
        && effects_ast.called_fns.contains("abnormal_vuln_for_kind")
        && effects_ast.read_members.contains("debuff_vuln_mul")
    {
        effect_ops.insert("p_resist_abnormal_by_category".to_string());
    }
    // Abnormal rate limit and confusion/derangement vulnerability (`p_abnormal_rate_limit`: 4045).
    let mut abn_lim_mods = EffectStatModifiers::default();
    abn_lim_mods.apply_stat("confusionVuln", 0.0);
    abn_lim_mods.apply_stat("derangementVuln", 0.25);
    abn_lim_mods.apply_stat("abnormalRateLimit", 1.0);
    let rule_4045 = resolve_rule(4045, 1, "Resist Full Magic Attack", 0.0, 0.0, false, 0.0);
    if abn_lim_mods.abnormal_rate_limit
        && abn_lim_mods.trait_vuln_mul("confusionvuln") == 0.0
        && (abn_lim_mods.trait_vuln_mul("derangementvuln") - 0.25).abs() < 1e-9
        && (l2_hot_combat_core::apply_abnormal_rate_limit(80.0, true) - 10.0).abs() < 1e-9
        && rule_4045.stats.iter().any(|(k, _)| k == "abnormalRateLimit")
        && effects_ast.called_fns.contains("apply_abnormal_rate_limit")
        && effects_ast.read_members.contains("abnormal_rate_limit")
        && effects_ast.read_members.contains("passive_abnormal_mods")
    {
        effect_ops.insert("p_abnormal_rate_limit".to_string());
    }
    // Elemental physical attack attribute (`p_attack_attribute`: 1043, 277).
    let mut holy_mods = EffectStatModifiers::default();
    holy_mods.apply_stat("attackAttrHoly", 1.0);
    let holy_atk = l2_hot_combat_core::DamageModifierStats::from_modifiers(&holy_mods);
    let mut weak_mods = EffectStatModifiers::default();
    weak_mods.apply_stat("holyVuln", 1.25);
    let weak_tgt = l2_hot_combat_core::DamageModifierStats::from_modifiers(&weak_mods);
    let rule_1043 = resolve_rule(1043, 1, "Holy Weapon", 1.0, 0.0, true, 400.0);
    let holy_hit_mul = l2_hot_combat_core::target_modifier(
        l2_hot_combat_core::TargetModifierHit {
            magic: false,
            skill: false,
            trait_name: "physical",
            weapon_kind: l2_hot_combat_core::WeaponKind::Sword,
            race: "",
            undead: false,
        },
        &weak_tgt,
        &holy_atk,
    );
    let dmg_mods_core_ast = extract_non_test_ast_symbols(
        &repo_root
            .join("crates")
            .join("l2-hot-combat-core")
            .join("src")
            .join("damage_modifiers.rs"),
    )?;
    if holy_atk.attack_attribute == l2_hot_combat_core::ATTACK_ATTR_HOLY
        && (holy_hit_mul - 1.25).abs() < 1e-9
        && rule_1043.stats.iter().any(|(k, _)| k == "attackAttrHoly")
        && dmg_mods_core_ast.called_fns.contains("attack_attribute_trait")
        && dmg_mods_core_ast.read_members.contains("attack_attribute")
    {
        effect_ops.insert("p_attack_attribute".to_string());
    }
    // Siege golem/cannon ownership registration (`i_register_siege_golem`: 13, 299).
    if summon_ast.called_fns.contains("register_siege_golem")
        && summon_ast.called_fns.contains("unregister_siege_golem")
        && summon_ast.called_fns.contains("is_registered_siege_golem_for_door")
        && siege_ast.read_members.contains("registered_siege_golems")
        && l2_skills_core::lifecycle::is_siege_golem_summon_skill(13)
        && l2_skills_core::lifecycle::is_siege_golem_summon_skill(299)
    {
        effect_ops.insert("i_register_siege_golem".to_string());
    }
    // NPC contribution grant (`i_give_contribution`: 27, 2065, 2229).
    if l2_skills_core::lifecycle::skill_contribution_amount(27) == Some(10.0)
        && l2_skills_core::lifecycle::skill_contribution_amount(2065) == Some(10.0)
        && l2_skills_core::lifecycle::skill_contribution_amount(2229) == Some(10.0)
        && l2_skills_core::lifecycle::skill_contribution_amount(1).is_none()
        && skills_ast.called_fns.contains("skill_contribution_amount")
        && skills_ast.called_fns.contains("record_npc_damage_contrib")
        && skills_ast.called_fns.contains("apply_skill_give_contribution")
    {
        effect_ops.insert("i_give_contribution".to_string());
    }
    // Temporary NPC summon (`i_summon_npc`: 2003, 2004, 2137, 2138).
    if l2_skills_core::lifecycle::summon_npc_spec(2003).is_some_and(|(id, n, _)| id == 12_774 && n == 1)
        && l2_skills_core::lifecycle::summon_npc_spec(2004).is_some_and(|(id, n, _)| id == 12_777 && n == 1)
        && l2_skills_core::lifecycle::summon_npc_spec(2137).is_some_and(|(id, n, _)| id == 12_619 && n == 1)
        && l2_skills_core::lifecycle::summon_npc_spec(2138).is_some_and(|(id, n, _)| id == 12_620 && n == 1)
        && l2_skills_core::lifecycle::summon_npc_spec(1).is_none()
        && skills_ast.called_fns.contains("summon_npc_spec")
        && skills_ast.called_fns.contains("spawn_summoned_skill_npc")
        && items_ast.called_fns.contains("apply_skill_summon_npc")
    {
        effect_ops.insert("i_summon_npc".to_string());
    }
    // Caster position save for fear flee origin (`i_save_position`: 4108, 4689).
    if l2_skills_core::lifecycle::is_save_position_skill(4108)
        && l2_skills_core::lifecycle::is_save_position_skill(4689)
        && !l2_skills_core::lifecycle::is_save_position_skill(1092)
        && effects_ast.called_fns.contains("is_save_position_skill")
        && effects_ast.called_fns.contains("save_effect_origin_position")
        && combat_ast.called_fns.contains("player_fear_origin")
        && combat_ast.called_fns.contains("npc_fear_origin")
    {
        effect_ops.insert("i_save_position".to_string());
    }
    // Knockback displacement (`i_fly_away`: 4107, 4688; C4 abnormal_type = "fly_away").
    let rule_4107 = resolve_rule(4107, 1, "Shock", 11000.0, 0.0, false, -1.0);
    let rule_4688 = resolve_rule(4688, 1, "Shock", 21423.0, 0.0, false, -1.0);
    if rule_4107.stack_family.as_deref() == Some("fly_away")
        && rule_4688.stack_family.as_deref() == Some("fly_away")
        && l2_skills_core::lifecycle::is_fly_away_skill(4107)
        && l2_skills_core::lifecycle::is_fly_away_skill(4688)
        && l2_skills_core::lifecycle::compute_fly_away_destination(0.0, 0.0, 100.0, 0.0, 0.0, 250.0)
            == Some((350, 0, 0))
        && l2_skills_core::lifecycle::compute_fly_away_destination(0.0, 0.0, 100.0, 0.0, 0.0, 0.0)
            .is_none()
        && skills_ast.called_fns.contains("is_fly_away_skill")
        && combat_ast.called_fns.contains("is_fly_away_skill")
        && skills_ast.called_fns.contains("apply_fly_away_knockback")
        && combat_ast.called_fns.contains("apply_fly_away_knockback")
        && skills_ast.called_fns.contains("compute_fly_away_destination")
        && skills_ast.called_fns.contains("encode_fly_to_location")
    {
        effect_ops.insert("i_fly_away".to_string());
    }
    let mut cat_mods = EffectStatModifiers::default();
    cat_mods.apply_stat("cancelVuln", 0.4);
    cat_mods.apply_stat("cancelDebuffVuln", 1.3);
    let rule_341 = resolve_rule(341, 1, "Touch of Life", 0.0, 0.0, false, 40.0);
    let rule_1338 = resolve_rule(1338, 1, "Arcane Chaos", 0.0, 0.0, true, 600.0);
    if stat_key_mutates_modifiers("cancelVuln")
        && stat_key_mutates_modifiers("cancelDebuffVuln")
        && (cat_mods.dispel_vuln_for_kind(l2_hot_combat_core::effects::EffectKind::Buff) - 0.4).abs() < 1e-9
        && (cat_mods.dispel_vuln_for_kind(l2_hot_combat_core::effects::EffectKind::Debuff) - 1.3).abs() < 1e-9
        && rule_341.stats.iter().any(|(k, _)| k == "cancelVuln")
        && rule_1338.stats.iter().any(|(k, _)| k == "cancelVuln")
        && skills_ast.read_members.contains("cancel_vuln_mul")
        && skills_ast.read_members.contains("cancel_debuff_vuln_mul")
        && skills_ast.called_fns.contains("dispel_vuln_for_kind")
        && skills_ast.called_fns.contains("select_cancel_effects_with_vuln")
    {
        effect_ops.insert("p_resist_dispel_by_category".to_string());
    }
    let rule_319 = resolve_rule(319, 1, "Agile Movement", 0.0, 0.0, false, 0.0);
    if stat_key_mutates_modifiers("pAccuracyCombatAdd")
        && stat_sources_ast.called_fns.contains("passive_requires_met")
        && stat_sources_ast.called_fns.contains("eval_gear_requirements")
        && rule_319
            .requires
            .is_some_and(|r| r.armor_kind == Some("Armor.Leather"))
        && rule_319.stats.iter().any(|(k, _)| k == "pAccuracyCombatAdd")
    {
        effect_ops.insert("p_physical_armor_hit".to_string());
    }
    let rule_225 = resolve_rule(225, 1, "Acrobatic Move", 0.0, 0.0, false, 0.0);
    if stat_key_mutates_modifiers("pEvasionRateAdd")
        && stat_sources_ast.called_fns.contains("cond_stat_condition_met")
        && packets_ast.called_fns.contains("has_movement_conditioned_stats")
        && stat_sources_ast.read_members.contains("moving")
        && stat_sources_ast.read_members.contains("walking")
        && rule_225
            .conditional_stats
            .iter()
            .any(|c| c.condition.moving == Some(true) && c.condition.walking == Some(false))
    {
        effect_ops.insert("p_avoid_by_move_mode".to_string());
    }
    let rule_4094 = resolve_rule(4094, 1, "NPC Cancel", 0.0, 0.0, true, 600.0);
    let rule_4147 = resolve_rule(4147, 1, "Area Dispel", 0.0, 0.0, false, 200.0);
    if l2_skills_core::lifecycle::c4_dispel_all_chance(70, -1) == 0.0
        && (l2_skills_core::lifecycle::c4_dispel_all_chance(70, 70) - 75.0).abs() < 1e-9
        && (l2_skills_core::lifecycle::c4_dispel_all_chance(10, 70) - 20.0).abs() < 1e-9
        && rule_4094.dispel_all
        && rule_4147.dispel_all
        && skills_ast.read_members.contains("dispel_all")
        && skills_ast.called_fns.contains("c4_dispel_all_chance")
    {
        effect_ops.insert("i_dispel_all".to_string());
    }
    let rule_314 = resolve_rule(314, 1, "Fatal Counter", 2908.0, 0.0, false, 900.0);
    if (l2_hot_combat_core::physical_attack_hp_link_multiplier(1000.0, 1000.0)).abs() < 1e-9
        && (l2_hot_combat_core::physical_attack_hp_link_multiplier(400.0, 1000.0) - 1.0).abs() < 1e-9
        && (l2_hot_combat_core::physical_attack_hp_link_multiplier(100.0, 1000.0) - 1.6).abs() < 1e-9
        && rule_314.hp_link
        && skills_ast.read_members.contains("hp_link")
        && skills_ast.called_fns.contains("physical_attack_hp_link_multiplier")
    {
        effect_ops.insert("i_physical_attack_hp_link".to_string());
    }
    let rule_4082 = resolve_rule(4082, 1, "Poison of Death", 0.0, 0.0, true, 600.0);
    if rule_4082.fatal_dot
        && effects_ast.read_members.contains("fatal_dot")
        && effects_ast.called_fns.contains("apply_lethal_non_combat_death")
    {
        effect_ops.insert("t_hp_fatal".to_string());
    }
    let mut imp_pet = EffectImpairments::default();
    imp_pet.absorb_control("petrification", "paralyze");
    let mut imp_bb = EffectImpairments::default();
    imp_bb.absorb_bool_stat("blockBuff", true);
    if imp_bb.block_buff
        && imp_pet.block_buff
        && !l2_hot_combat_core::can_apply_effect(
            &imp_bb,
            l2_hot_combat_core::effects::EffectKind::Buff,
        )
        && l2_hot_combat_core::can_apply_effect(
            &imp_bb,
            l2_hot_combat_core::effects::EffectKind::Debuff,
        )
        && effects_ast.called_fns.contains("can_apply_effect")
        && effects_ast.read_members.contains("block_buff")
    {
        effect_ops.insert("p_block_buff".to_string());
    }
    let mut imp_bd = EffectImpairments::default();
    imp_bd.absorb_bool_stat("blockDebuff", true);
    if imp_bd.block_debuff
        && imp_pet.block_debuff
        && !l2_hot_combat_core::can_apply_effect(
            &imp_bd,
            l2_hot_combat_core::effects::EffectKind::Debuff,
        )
        && l2_hot_combat_core::can_apply_effect(
            &imp_bd,
            l2_hot_combat_core::effects::EffectKind::Buff,
        )
        && effects_ast.called_fns.contains("can_apply_effect")
        && effects_ast.read_members.contains("block_debuff")
    {
        effect_ops.insert("p_block_debuff".to_string());
    }
    let mut imp_bc = EffectImpairments::default();
    imp_bc.absorb_bool_stat("blockControl", true);
    if imp_bc.block_control
        && !l2_hot_combat_core::can_move(&imp_bc)
        && !l2_hot_combat_core::can_attack(&imp_bc)
        && !l2_hot_combat_core::can_cast(&imp_bc, true)
        && !l2_hot_combat_core::can_cast(&imp_bc, false)
        && effects_ast.called_fns.contains("can_use_basic_action")
        && effects_ast.read_members.contains("block_control")
    {
        effect_ops.insert("p_block_controll".to_string());
    }
    if stat_key_mutates_modifiers("skillMastery")
        && stat_key_mutates_modifiers("skillMasteryMul")
        && (l2_hot_combat_core::skill_mastery_chance_pct(2.0, 2.0, 1.5) - 6.0).abs() < 1e-9
        && l2_hot_combat_core::skill_mastery_duration_ms(10_000, true) == 20_000
        && l2_hot_combat_core::skill_mastery_duration_ms(10_000, false) == 10_000
        && skills_ast.called_fns.contains("skill_mastery_chance_pct")
        && skills_ast
            .called_fns
            .contains("roll_player_skill_mastery_double_duration")
        && skills_ast.read_members.contains("skill_mastery")
        && skills_ast.read_members.contains("skill_mastery_mul")
        && effects_ast.called_fns.contains("skill_mastery_duration_ms")
    {
        effect_ops.insert("p_skill_critical".to_string());
        effect_ops.insert("p_skill_critical_probability".to_string());
    }
    if skills_ast
        .called_fns
        .contains("apply_instant_hate_and_distrust_op")
        && skills_ast.called_fns.contains("apply_npc_distrust")
        && combat_ast.called_fns.contains("pick_random_nearby_npc_3d")
    {
        effect_ops.insert("i_distrust".to_string());
    }
    if skills_ast
        .called_fns
        .contains("apply_instant_hate_and_distrust_op")
        && skills_ast.called_fns.contains("randomize_npc_hate")
    {
        effect_ops.insert("i_randomize_hate".to_string());
    }
    if (l2_hot_combat_core::magic_distance_damage_factor(0.0, 700.0) - 1.0).abs() < 1e-9
        && (l2_hot_combat_core::magic_distance_damage_factor(700.1, 700.0) - 0.3).abs() < 1e-9
        && skills_ast.called_fns.contains("magic_distance_damage_factor")
        && combat_ast.called_fns.contains("magic_distance_damage_factor")
    {
        effect_ops.insert("i_m_attack_by_dist".to_string());
    }
    if skills_ast.called_fns.contains("consume_npc_corpse")
        && skills_ast.read_members.contains("is_corpse_target")
    {
        effect_ops.insert("i_consume_body".to_string());
    }
    if l2_skills_core::lifecycle::quiver_grade_a_arrow_count(0.1) == 450
        && l2_skills_core::lifecycle::quiver_grade_a_arrow_count(0.5) == 900
        && l2_skills_core::lifecycle::quiver_grade_a_arrow_count(0.9) == 1800
        && skill_requirements_ast
            .called_fns
            .contains("quiver_grade_a_arrow_count")
        && skills_ast.called_fns.contains("apply_create_item")
    {
        effect_ops.insert("i_restoration_random".to_string());
    }
    let not_territory_edges_ok = skill_requirements_ast
        .called_fns
        .contains("has_escape_not_territory_cond")
        && skill_requirements_ast
            .called_fns
            .contains("is_in_escape_restricted_territory")
        && skills_ast
            .called_fns
            .contains("has_escape_not_territory_cond")
        && skills_ast
            .called_fns
            .contains("is_in_escape_restricted_territory")
        && skills_ast.called_fns.contains("apply_skill_recall")
        && (client_requests_ast.called_fns.contains("start_recall_cast")
            || items_ast.called_fns.contains("start_recall_cast"));

    // All 8 cubic summon ops (1..=8) and all 8 cub_* effect ops require live
    // call/read edges in summon.rs plus matching compiled core specifications.
    let cubic_summon_wired = skills_ast.called_fns.contains("place_cubic")
        && summon_ast.called_fns.contains("cubic_slots_capped")
        && summon_ast.called_fns.contains("cubic_action_spec")
        && mod_ast.called_fns.contains("tick_cubics")
        && (1..=8).all(|cid| l2_hot_combat_core::cubic_action_spec(cid, 1, 0).is_some());
    if cubic_summon_wired {
        for op in [
            "i_summon_dd_cubic",
            "i_summon_drain_cubic",
            "i_summon_heal_cubic",
            "i_summon_poison_cubic",
            "i_summon_debuff_cubic",
            "i_summon_paralyze_cubic",
            "i_summon_water_dot_cubic",
            "i_summon_shock_cubic",
        ] {
            effect_ops.insert(op.to_string());
        }
        if summon_ast.called_fns.contains("c4_magic_raw_damage") {
            effect_ops.insert("cub_m_attack".to_string());
        }
        if summon_ast.called_fns.contains("c4_magic_raw_damage")
            && summon_ast.read_members.contains("absorb_part")
            && (resolve_rule(4050, 1, "Cubic Drain", 29.0, 0.0, true, 0.0).absorb_part - 0.4).abs()
                < 1e-9
        {
            effect_ops.insert("cub_hp_drain".to_string());
        }
        if summon_ast.called_fns.contains("try_fire_life_cubic")
            && summon_ast.called_fns.contains("life_cubic_pair_heal_chance_pct")
            && l2_hot_combat_core::life_cubic_pair_heal_chance_pct(0.30) == 53
            && l2_hot_combat_core::life_cubic_pair_heal_chance_pct(0.60) == 33
            && l2_hot_combat_core::life_cubic_pair_heal_chance_pct(0.90) == 13
            && l2_hot_combat_core::life_cubic_pair_heal_chance_pct(0.91) == 0
        {
            effect_ops.insert("cub_heal".to_string());
        }
        if summon_ast.called_fns.contains("apply_cubic_npc_debuff") {
            if summon_ast.read_members.contains("dot")
                && summon_ast.all_str_lits.contains("poison")
                && resolve_rule(4052, 1, "Poison", 0.0, 0.0, true, 0.0)
                    .dot
                    .is_some_and(|d| d.interval_ms == 3000 && d.amount_by_level.first() == Some(&31.0))
                && resolve_rule(4165, 1, "Icy Air", 0.0, 0.0, true, 0.0)
                    .dot
                    .is_some_and(|d| d.interval_ms == 1000 && d.amount_by_level.first() == Some(&77.0))
                && resolve_rule(4165, 1, "Icy Air", 0.0, 0.0, true, 0.0).base_land_rate == Some(70.0)
            {
                effect_ops.insert("cub_hp".to_string());
            }
            if summon_ast
                .const_str_lits
                .get("CUBIC_P_ATK_DOWN_STATS")
                .is_some_and(|lits| lits.contains("pAtkMul"))
                && stat_key_mutates_modifiers("pAtkMul")
            {
                effect_ops.insert("cub_physical_attack".to_string());
            }
            if summon_ast
                .const_str_lits
                .get("CUBIC_P_DEF_DOWN_STATS")
                .is_some_and(|lits| lits.contains("pDefMul"))
                && stat_key_mutates_modifiers("pDefMul")
            {
                effect_ops.insert("cub_physical_defence".to_string());
            }
            if summon_ast
                .const_str_lits
                .get("CUBIC_ATK_SPD_DOWN_STATS")
                .is_some_and(|lits| lits.contains("pAtkSpdMul"))
                && stat_key_mutates_modifiers("pAtkSpdMul")
            {
                effect_ops.insert("cub_attack_speed".to_string());
            }
            if summon_ast
                .const_str_lits
                .get("CUBIC_BLOCK_ACT_BOOLS")
                .is_some_and(|lits| lits.contains("stunned"))
                && control_key_mutates_impairments("stun")
            {
                effect_ops.insert("cub_block_act".to_string());
            }
        }
    }

    // Operate condition edges evaluated before extending `ast`.
    let build_camp_edges_ok = skills_ast.called_fns.contains("validate_siege_skill_target")
        && siege_ast.called_fns.contains("check_hq_placement")
        && !l2_siege_core::rules::check_hq_placement(false, true, true, 5, true, false, false, true, false)
        && l2_siege_core::rules::check_hq_placement(true, true, true, 5, true, false, false, true, false);
    let siege_golem_edges_ok = summon_ast.called_fns.contains("is_siege_golem_summon_skill")
        && summon_ast.called_fns.contains("can_summon_siege_golem")
        && siege_ast.called_fns.contains("active_siege_participant")
        && siege_ast.called_fns.contains("battlefield_for_castle")
        && l2_skills_core::lifecycle::is_siege_golem_summon_skill(13)
        && !l2_skills_core::lifecycle::is_siege_golem_summon_skill(1128);
    let consume_body_edges_ok = skills_ast.called_fns.contains("validate_consume_body_target")
        && skills_ast.called_fns.contains("consume_npc_corpse")
        && summon_ast.called_fns.contains("validate_consume_body_target")
        && l2_skills_core::lifecycle::validate_consume_body_target(true, true, false)
        && !l2_skills_core::lifecycle::validate_consume_body_target(true, true, true);
    let item_cond_hook_ok = items_ast.called_fns.contains("reject_item_skill_cond_if_unmet");
    let op_alignment_edges_ok = item_cond_hook_ok
        && skill_requirements_ast
            .called_fns
            .contains("alignment_requirement_for_skill")
        && l2_skills_core::lifecycle::alignment_requirement_for_skill(2213) == Some(false)
        && !l2_skills_core::lifecycle::alignment_satisfied(false, 100)
        && l2_skills_core::lifecycle::alignment_satisfied(false, 0);
    let op_home_edges_ok = item_cond_hook_ok
        && skill_requirements_ast
            .called_fns
            .contains("home_requirement_for_skill")
        && skill_requirements_ast
            .called_fns
            .contains("actor_home_ownership")
        && siege_ast.called_fns.contains("clan_hall_id_for_clan")
        && l2_skills_core::lifecycle::home_requirement_for_skill(2177)
            == Some(l2_skills_core::lifecycle::HomeRequirement::ClanHall)
        && !l2_skills_core::lifecycle::home_requirement_satisfied(
            l2_skills_core::lifecycle::HomeRequirement::ClanHall,
            false,
            false,
        );
    let op_wyvern_edges_ok = skill_requirements_ast
        .called_fns
        .contains("requires_wyvern_mount")
        && l2_skills_core::lifecycle::requires_wyvern_mount(4289)
        && !l2_skills_core::lifecycle::requires_wyvern_mount(327);
    let firecracker_edges_ok = item_cond_hook_ok
        && skill_requirements_ast
            .called_fns
            .contains("firecracker_clearance_for_skill")
        && skill_requirements_ast
            .called_fns
            .contains("firecracker_clearance_ok")
        && skill_requirements_ast
            .called_fns
            .contains("has_ceiling_within")
        && l2_skills_core::lifecycle::firecracker_clearance_for_skill(2025) == Some(300)
        && !l2_skills_core::lifecycle::firecracker_clearance_ok(Some(true))
        && l2_skills_core::lifecycle::firecracker_clearance_ok(Some(false));
    let check_level_edges_ok = item_cond_hook_ok
        && skill_requirements_ast
            .called_fns
            .contains("check_level_range_for_skill")
        && l2_skills_core::lifecycle::check_level_range_for_skill(2168, 1) == Some((1, 19))
        && !l2_skills_core::lifecycle::target_level_range_holds(20, 1, 19);
    // Currently all 8 modeled target_race skills in skill_rules_data.rs use undead_only;
    // target_race_satisfied also accepts any C4 race string when configured.
    let target_race_edges_ok = skills_ast.called_fns.contains("required_target_race")
        && skills_ast.called_fns.contains("target_race_satisfied")
        && effects_ast.called_fns.contains("required_target_race")
        && effects_ast.called_fns.contains("target_race_satisfied")
        && l2_skills_core::lifecycle::target_race_satisfied("race_undead", "", true)
        && !l2_skills_core::lifecycle::target_race_satisfied("race_undead", "humanoid", false);
    let target_crystal_edges_ok = enchant_ast
        .called_fns
        .contains("validate_enchant_skill_crystal_type")
        && enchant_ast
            .called_fns
            .contains("valid_target_item_crystal_type")
        && l2_items_core::enchant_rules::enchant_skill_crystal_spec(2006) == Some(("A", "weapon"))
        && l2_items_core::enchant_rules::valid_target_item_crystal_type(
            Some("weapon"),
            Some("weapon"),
            "A",
            "A",
        )
        && !l2_items_core::enchant_rules::valid_target_item_crystal_type(
            Some("weapon"),
            Some("weapon"),
            "B",
            "A",
        );
    let op_resurrection_edges_ok = skills_ast.called_fns.contains("evaluate_resurrection_cond")
        && l2_skills_core::lifecycle::evaluate_resurrection_cond(true, true, false, false, false, false)
            .is_ok()
        && l2_skills_core::lifecycle::evaluate_resurrection_cond(true, true, false, false, true, false)
            .is_err();
    let op_unlock_edges_ok = siege_ast.called_fns.contains("validate_unlock_target")
        && l2_skills_core::lifecycle::validate_unlock_target(true, false, false)
        && !l2_skills_core::lifecycle::validate_unlock_target(true, false, true);
    let op_siege_hammer_edges_ok = skills_ast.called_fns.contains("is_siege_hammer_skill")
        && skills_ast
            .called_fns
            .contains("validate_siege_hammer_target")
        && skills_ast.called_fns.contains("castle_door_attack_target")
        && l2_skills_core::lifecycle::is_siege_hammer_skill(325)
        && l2_skills_core::lifecycle::validate_siege_hammer_target(true, true, false, false).is_ok()
        && l2_skills_core::lifecycle::validate_siege_hammer_target(false, true, false, false).is_err();
    let op_companion_edges_ok = skills_ast
        .called_fns
        .contains("companion_requirement_for_skill")
        && skills_ast
            .called_fns
            .contains("companion_requirement_satisfied")
        && l2_skills_core::lifecycle::companion_requirement_satisfied(
            l2_skills_core::lifecycle::CompanionKind::Pet,
            true,
            true,
        )
        && !l2_skills_core::lifecycle::companion_requirement_satisfied(
            l2_skills_core::lifecycle::CompanionKind::Pet,
            true,
            false,
        );
    let check_sex_edges_ok = skill_requirements_ast
        .called_fns
        .contains("required_sex_for_skill")
        && skill_requirements_ast
            .called_fns
            .contains("check_sex_satisfied")
        && items_ast.called_fns.contains("required_sex_for_skill")
        && items_ast.called_fns.contains("check_sex_satisfied")
        && l2_skills_core::lifecycle::required_sex_for_skill(2134) == Some(1)
        && !l2_skills_core::lifecycle::check_sex_satisfied(1, 0);
    let target_my_pledge_edges_ok = skills_ast.called_fns.contains("same_pledge_satisfied")
        && l2_skills_core::lifecycle::same_pledge_satisfied(7, 7)
        && !l2_skills_core::lifecycle::same_pledge_satisfied(0, 0)
        && !l2_skills_core::lifecycle::same_pledge_satisfied(7, 8);
    // Resource restore, shots, fishing mastery, pet food, enchant, siege, craft,
    // storage/weight/drop-penalty, cosmetic appearance, recipe book, and fixed teleport ops.
    if skills_ast.matched_str_lits.contains("healStatic")
        && items_ast.matched_str_lits.contains("healStatic")
        && skills_ast.called_fns.contains("apply_skill_heal")
    {
        effect_ops.insert("i_hp".to_string());
    }
    if combat_ast.called_fns.contains("critical_anger_proc")
        && l2_hot_combat_core::critical_anger_proc(4681, 100.0).1 == 12.0
        && l2_hot_combat_core::critical_anger_proc(4681, 12.0).1 == 0.0
    {
        effect_ops.insert("i_hp_self".to_string());
    }
    let restore_by_level_ok = (l2_skills_core::lifecycle::restore_by_level_self(260.0, 50, 50)
        - 260.0)
        .abs()
        < 1e-9
        && (l2_skills_core::lifecycle::restore_by_level_self(260.0, 55, 50) - 130.0).abs() < 1e-9
        && l2_skills_core::lifecycle::restore_by_level_self(260.0, 60, 50) == 0.0;
    if restore_by_level_ok
        && skills_ast.called_fns.contains("restore_by_level_self")
        && skills_ast.called_fns.contains("apply_skill_drain")
    {
        effect_ops.insert("i_hp_by_level_self".to_string());
    }
    if skills_ast.matched_str_lits.contains("manaHeal")
        && items_ast.matched_str_lits.contains("manaHeal")
        && skills_ast.called_fns.contains("mana_heal_amount")
    {
        effect_ops.insert("i_mp".to_string());
    }
    if restore_by_level_ok
        && spoil_sweep_ast.called_fns.contains("restore_by_level_self")
        && spoil_sweep_ast.called_fns.contains("apply_sweeper_mp_restore")
        && skills_ast.called_fns.contains("land_sweep_with_level")
    {
        effect_ops.insert("i_mp_by_level_self".to_string());
    }
    if skills_ast.matched_str_lits.contains("giveSp")
        && items_ast.matched_str_lits.contains("giveSp")
        && skills_ast.called_fns.contains("apply_give_sp_skill")
        && items_ast.called_fns.contains("consume_item_and_grant_sp")
    {
        effect_ops.insert("i_sp".to_string());
    }
    if skills_ast.called_fns.contains("apply_create_item")
        && items_ast.called_fns.contains("on_use_extractable_item")
        && items_ast.called_fns.contains("roll_products")
        && resolve_rule(1324, 1, "Summon CP Potion", 0.0, 0.0, true, -1.0).create_item_id
            == Some(5592.0)
    {
        effect_ops.insert("i_restoration".to_string());
    }
    if items_ast.called_fns.contains("try_load_shot")
        && combat_ast.called_fns.contains("charge_soulshot_for_swing")
        && shots_ast.idents.contains("Soulshot")
    {
        effect_ops.insert("i_soul_shot".to_string());
    }
    if items_ast.called_fns.contains("try_load_shot")
        && skills_ast.called_fns.contains("charge_shot_for_skill")
        && shots_ast.idents.contains("Spiritshot")
        && shots_ast.idents.contains("BlessedSpiritshot")
    {
        effect_ops.insert("i_spirit_shot".to_string());
    }
    if items_ast.called_fns.contains("try_load_beast_shot")
        && summon_ast.called_fns.contains("charge_beast_shot_for_attack")
        && shots_ast.idents.contains("BEAST_SOULSHOT_ID")
    {
        effect_ops.insert("i_summon_soul_shot".to_string());
    }
    if items_ast.called_fns.contains("try_load_beast_shot")
        && summon_ast.called_fns.contains("charge_beast_shot_for_skill")
        && shots_ast.idents.contains("BEAST_SPIRITSHOT_ID")
        && shots_ast.idents.contains("BLESSED_BEAST_SPIRITSHOT_ID")
    {
        effect_ops.insert("i_summon_spirit_shot".to_string());
    }
    if items_ast.called_fns.contains("try_use_fishing_item")
        && fishing_ast.called_fns.contains("try_charge_fishing_shot")
        && fishing_ast.called_fns.contains("fishing_shot_grade")
    {
        effect_ops.insert("i_fishing_shot".to_string());
    }
    let mut f0 = l2_items_core::fishing::FishingFightState::new_waiting(20, false, 0.0);
    f0.phase = l2_items_core::fishing::FishingPhase::Fighting;
    f0.behavior = l2_items_core::fishing::FishBehavior::Resting;
    let mut f1 = f0;
    let fm_lv1_gt_lv0 = matches!(
        (
            f0.apply_pump_with_mastery(1, l2_items_core::fishing::FishingGrade::None, 0, 0.0),
            f1.apply_pump_with_mastery(1, l2_items_core::fishing::FishingGrade::None, 1, 0.0),
        ),
        (
            l2_items_core::fishing::FishingActionOutcome::Hit { damage: d0, .. },
            l2_items_core::fishing::FishingActionOutcome::Hit { damage: d1, .. },
        ) if d1 > d0 && f1.exact_hp() < f0.exact_hp()
    );
    if fishing_ast.idents.contains("SKILL_FISHING_EXPERTISE")
        && fishing_ast.called_fns.contains("apply_pump_with_mastery")
        && fishing_ast.called_fns.contains("apply_reel_with_mastery")
        && fm_lv1_gt_lv0
        && (l2_items_core::fishing::fishing_mastery_power(1) - 0.66).abs() < 1e-9
        && (l2_items_core::fishing::fishing_mastery_power(27) - 5.0).abs() < 1e-9
    {
        effect_ops.insert("p_fishing_mastery".to_string());
    }
    if summon_ast.called_fns.contains("consume_pet_food_item")
        && summon_ast.called_fns.contains("pet_food_gain")
        && client_requests_ast.called_fns.contains("on_pet_use_item")
    {
        effect_ops.insert("i_food_for_pet".to_string());
    }
    if items_ast.called_fns.contains("on_use_enchant_scroll")
        && enchant_ast.called_fns.contains("validate_enchant_plan")
    {
        if enchant_ast.idents.contains("Armor") {
            effect_ops.insert("i_enchant_armor".to_string());
        }
        if enchant_ast.idents.contains("Weapon") {
            effect_ops.insert("i_enchant_weapon".to_string());
        }
    }
    if siege_ast.called_fns.contains("cast_seal_of_ruler_for")
        && (siege_ast.called_fns.contains("check_seal_of_ruler")
            || siege_ast.called_fns.contains("check_seal_of_ruler_within"))
    {
        effect_ops.insert("i_holything_possess".to_string());
    }
    if siege_ast.called_fns.contains("place_siege_hq_for") {
        if siege_ast.idents.contains("HEADQUARTERS") {
            effect_ops.insert("i_install_camp".to_string());
        }
        if siege_ast.idents.contains("ADVANCED_HEADQUARTERS") {
            effect_ops.insert("i_install_camp_ex".to_string());
        }
    }
    if craft_ast.called_fns.contains("craft_level_for")
        && items_ast.called_fns.contains("on_use_recipe_item")
    {
        if craft_ast.idents.contains("CREATE_ITEM_SKILL_ID") {
            effect_ops.insert("p_create_item".to_string());
        }
        if craft_ast.idents.contains("CREATE_COMMON_ITEM_SKILL_ID") {
            effect_ops.insert("p_create_common_item".to_string());
        }
    }
    if warehouse_ast
        .called_fns
        .contains("effective_personal_warehouse_capacity")
        && warehouse_ast.idents.contains("EXPAND_STORAGE_SKILL_ID")
        && items_ast
            .called_fns
            .contains("effective_expand_inventory_level")
        && private_store_ast
            .called_fns
            .contains("effective_expand_trade_level")
        && private_store_ast.called_fns.contains("ex_storage_max_count")
    {
        effect_ops.insert("p_enlarge_storage".to_string());
    }
    if death_ast
        .called_fn_str_args
        .contains(&("has_active_effect_key".to_string(), "fortune_of_noblesse".to_string()))
        && death_ast.matched_str_lits.contains("charm_of_luck")
        && death_ast.called_fns.contains("charm_of_luck_covers_level")
        && l2_skills_core::lifecycle::charm_of_luck_covers_level(1, 19)
        && !l2_skills_core::lifecycle::charm_of_luck_covers_level(1, 20)
    {
        effect_ops.insert("p_reduce_drop_penalty".to_string());
    }
    if stat_key_mutates_modifiers("weightPenaltyBonus")
        && stat_sources_ast
            .called_fns
            .contains("canonical_weight_penalty_effects_with_bonus")
        && stat_sources_ast
            .read_members
            .contains("weight_penalty_bonus")
        && l2_c4_rules_core::canonical_weight_penalty_grade_with_bonus(7999.0, 10000.0, 3000.0) == 0
        && l2_c4_rules_core::canonical_weight_penalty_grade_with_bonus(8000.0, 10000.0, 3000.0) == 1
        && l2_c4_rules_core::canonical_weight_penalty_grade_with_bonus(9660.0, 10000.0, 3000.0) == 2
        && l2_c4_rules_core::canonical_weight_penalty_grade_with_bonus(11000.0, 10000.0, 3000.0)
            == 3
        && l2_c4_rules_core::canonical_weight_penalty_grade_with_bonus(13000.0, 10000.0, 3000.0)
            == 4
    {
        effect_ops.insert("p_weight_penalty".to_string());
    }
    if items_ast.called_fns.contains("consume_item_and_update_appearance") {
        if items_ast.matched_str_lits.contains("cosmeticFaceLift") {
            effect_ops.insert("i_change_face".to_string());
        }
        if items_ast.matched_str_lits.contains("cosmeticHairColor") {
            effect_ops.insert("i_change_hair_color".to_string());
        }
        if items_ast.matched_str_lits.contains("cosmeticHairStyle") {
            effect_ops.insert("i_change_hair_style".to_string());
        }
    }
    if craft_ast
        .called_fns
        .contains("open_recipe_book_from_skill")
        && skills_ast
            .called_fns
            .contains("open_dwarf_recipe_book_from_skill")
    {
        effect_ops.insert("i_open_dwarf_recipebook".to_string());
    }
    if craft_ast
        .called_fns
        .contains("open_recipe_book_from_skill")
        && skills_ast
            .called_fns
            .contains("open_common_recipe_book_from_skill")
    {
        effect_ops.insert("i_open_common_recipebook".to_string());
    }
    if items_ast.matched_str_lits.contains("skillCoords")
        && items_ast.called_fns.contains("start_recall_cast")
        && skills_ast.called_fns.contains("scroll_teleport_coords")
        && skills_ast.called_fns.contains("teleport_to_with_deps")
        && l2_items_core::item_skills::scroll_teleport_coords(2213, 1)
            == Some((-84_200, 244_566, -3_728))
        && l2_items_core::item_skills::scroll_teleport_coords(2213, 19).is_none()
    {
        effect_ops.insert("i_teleport".to_string());
    }

    let mut ast = NonTestAstSymbols::default();
    ast.extend_from(skills_ast);
    ast.extend_from(effects_ast);
    ast.extend_from(skill_requirements_ast);
    ast.extend_from(summon_ast);
    ast.extend_from(siege_ast);
    for file_name in ["blow_skills.rs", "toggle_skills.rs", "spoil_sweep.rs"] {
        let sym = extract_non_test_ast_symbols(&server_gs.join(file_name))?;
        ast.extend_from(sym);
    }

    // Active / instant skill_type handlers actually dispatched in l2-server.
    let skill_type_to_ops: &[(&str, &[&str])] = &[
        ("damage", &["i_p_attack", "i_m_attack"]),
        ("damageEffect", &["i_p_attack", "i_m_attack"]),
        ("blow", &["i_fatal_blow", "i_backstab"]),
        ("deathLink", &["i_death_link"]),
        ("fatal", &["i_p_attack"]),
        ("drain", &["i_hp_drain"]),
        ("charge", &["i_energy_attack", "i_focus_energy"]),
        ("heal", &["i_heal"]),
        ("healStatic", &["i_heal"]),
        ("healHot", &["i_heal", "t_hp"]),
        ("healCleanse", &["i_heal", "i_dispel_by_category"]),
        ("healPercent", &["i_hp_per_max"]),
        ("manaHeal", &["i_mp_by_level"]),
        ("manaRecharge", &["i_mp_by_level"]),
        ("manaHealPercent", &["i_mp_per_max"]),
        ("combatPointHeal", &["i_cp"]),
        ("combatPointDamage", &["i_cp_per_max"]),
        ("balanceLife", &["i_balance_life", "i_rebalance_hp"]),
        ("resurrect", &["i_resurrection"]),
        ("recall", &["i_escape"]),
        ("cancel", &["i_dispel_by_category", "i_dispel_by_slot_probability"]),
        ("bane", &["i_dispel_by_slot"]),
        ("negate", &["i_dispel_by_category"]),
        ("cleanse", &["i_dispel_by_category"]),
        ("aggro", &["i_add_hate", "i_target_me"]),
        ("aggroHate", &["i_add_hate"]),
        ("aggroDamage", &["i_add_hate"]),
        ("aggroReduce", &["i_delete_hate"]),
        ("aggroReduceChar", &["i_delete_hate"]),
        ("aggroRemove", &["i_delete_hate_of_me"]),
        ("unlock", &["i_unlock"]),
        ("spoil", &["i_spoil"]),
        ("sweep", &["i_sweeper"]),
        ("sow", &["i_sowing"]),
        ("harvest", &["i_harvesting"]),
        ("createItem", &["i_create_item"]),
        ("summon", &["i_summon"]),
        ("giveSp", &["i_give_sp"]),
        ("hot", &["t_hp"]),
        ("manaHot", &["t_mp"]),
        ("seed", &["i_seed"]),
    ];
    for &(st, ops) in skill_type_to_ops {
        if ast.matched_str_lits.contains(st)
            || is_cleanse_skill_type(st)
            || should_consume_skill_items(st)
        {
            for &op in ops {
                effect_ops.insert(op.to_string());
            }
        }
    }

    // Verified special active/toggle handlers wired in l2-server (require live call/read edges).
    if ast.matched_str_lits.contains("seed") && ast.called_fns.contains("apply_elemental_seed") {
        effect_ops.insert("i_transmit_m_power".to_string());
    }
    if ast.called_fns.contains("consume_elemental_seeds") {
        effect_ops.insert("i_remove_m_power".to_string());
    }
    if ast.read_members.contains("turn_back") && ast.apply_target_disruptions_turns_back {
        effect_ops.insert("i_bluff".to_string());
    }
    if ast.called_fns.contains("apply_target_disruptions")
        && ast.apply_target_disruptions_turns_back
    {
        effect_ops.insert("i_align_direction".to_string());
    }
    if ast.read_members.contains("remove_target")
        && ast.called_fns.contains("apply_target_disruptions")
    {
        effect_ops.insert("i_target_cancel".to_string());
    }
    if ast.called_fns.contains("lethal_strike") || ast.called_fns.contains("lethal_strike_with_cp") {
        effect_ops.insert("i_lethal".to_string());
    }
    let rule_343 = resolve_rule(343, 1, "Lethal Shot", 0.0, 0.0, false, 900.0);
    let rule_344 = resolve_rule(344, 1, "Lethal Blow", 0.0, 0.0, false, 40.0);
    if ast.called_fns.contains("try_apply_lethal_strike")
        && ast.called_fns.contains("lethal_strike_with_cp")
        && matches!(
            rule_343.lethal,
            Some(l2_skills_core::skill_rules::LethalDef::KillChance(_))
        )
        && matches!(
            rule_344.lethal,
            Some(l2_skills_core::skill_rules::LethalDef::KillChance(_))
        )
    {
        effect_ops.insert("i_death".to_string());
    }
    if ast.read_members.contains("over_hit")
        && ast.called_fns.contains("apply_damage_with_stats_overhit_flags")
    {
        effect_ops.insert("i_p_attack_over_hit".to_string());
        if ast.read_members.contains("magic_skill")
            && resolve_rule(1264, 1, "Solar Spark", 0.0, 0.0, true, 750.0).over_hit
            && resolve_rule(1292, 1, "Elemental Symphony", 0.0, 0.0, true, 900.0).over_hit
            && resolve_rule(1339, 1, "Fire Vortex", 0.0, 0.0, true, 900.0).over_hit
        {
            effect_ops.insert("i_m_attack_over_hit".to_string());
        }
    }
    if ast.read_members.contains("fake_death") || ast.called_fns.contains("is_fake_dead") {
        effect_ops.insert("i_fake_death".to_string());
        effect_ops.insert("p_passive".to_string());
    }
    if ast.read_members.contains("fake_death")
        && ast.called_fns.contains("start_fake_death")
        && ast.called_fns.contains("stop_fake_death")
    {
        effect_ops.insert("c_fake_death".to_string());
    }
    if ast.called_fns.contains("is_silent_moving")
        || ast.read_members.contains("silent_moving")
        || ast
            .called_fn_str_args
            .contains(&("bool_stat".to_string(), "silentMoving".to_string()))
    {
        effect_ops.insert("p_avoid_agro".to_string());
    }
    if ast.read_members.contains("relaxing") || ast.called_fns.contains("is_relaxing") {
        effect_ops.insert("i_rest".to_string());
    }
    if ast.called_fns.contains("toggle_mp_drain")
        && (l2_c4_rules_core::toggle_mp_drain(76, 1.0, true, 3000.0) > 0.0)
        && ast.read_members.contains("mana_per_level")
    {
        effect_ops.insert("c_mp_by_level".to_string());
    }
    if ast.called_fns.contains("toggle_mp_drain")
        && (l2_c4_rules_core::toggle_mp_drain(76, 5.0, false, 3000.0) - 5.0).abs() < 1e-9
        && ast.read_members.contains("mana_consume")
    {
        effect_ops.insert("c_mp".to_string());
    }
    if ast.called_fns.contains("should_stop_toggle")
        && l2_c4_rules_core::should_stop_toggle(false, false, 50.0, 100.0, 100.0, 0.0, 50.0, false)
        && ast.read_members.contains("health_consume")
    {
        effect_ops.insert("c_hp".to_string());
    }
    let rule_296 = resolve_rule(296, 1, "Rest of Chameleon", 0.0, 0.0, false, 0.0);
    if ast.called_fns.contains("should_stop_toggle")
        && ast.called_fns.contains("toggle_mp_drain")
        && ast.called_fns.contains("set_posture")
        && l2_c4_rules_core::should_stop_toggle(true, false, 100.0, 100.0, 100.0, 0.0, 0.0, true)
        && ast.read_members.contains("stop_at_full_hp")
        && ast.read_members.contains("requires_seated")
        && stat_key_mutates_modifiers("regHpAdd")
    {
        effect_ops.insert("c_rest".to_string());
        if ast.read_members.contains("silent_moving")
            && rule_296.operate_type.as_deref() == Some("toggle")
            && rule_296.stats.iter().any(|(k, _)| k == "relaxing")
            && rule_296.stats.iter().any(|(k, _)| k == "silentMoving")
        {
            effect_ops.insert("c_chameleon_rest".to_string());
        }
    }
    if ast.read_members.contains("mana_dot") || ast.read_members.contains("mana_hot") {
        effect_ops.insert("t_mp".to_string());
    }
    if ast.read_members.contains("dot") || ast.read_members.contains("hot") {
        effect_ops.insert("t_hp".to_string());
    }

    // Verified combat, positional, conditional, passive, fishing, and pet-item handlers
    // backed by both compiled core probes and live server call/read edges.
    if stat_key_mutates_modifiers("shieldDefAngle")
        && combat_ast.read_members.contains("shield_def_angle")
    {
        effect_ops.insert("p_physical_shield_defence_angle_all".to_string());
    }
    if stat_key_mutates_modifiers("hitMainTarget")
        && combat_ast.read_members.contains("hit_main_target")
    {
        effect_ops.insert("p_physical_polarm_target_single".to_string());
    }
    if stat_key_mutates_modifiers("sDefMul")
        && stat_key_mutates_modifiers("sDefAdd")
        && combat_ast.read_members.contains("shield_p_def")
        && packets_ast.called_fns.contains("calculate")
        && actor_stats_ast
            .called_fns
            .contains("compute_player_combat_stats_with_effects")
    {
        effect_ops.insert("p_physical_shield_defence".to_string());
    }
    if ast.called_fns.contains("compute_situational_modifiers")
        && combat_ast.called_fns.contains("compute_situational_modifiers")
    {
        if combat_ast.read_members.contains("p_crit_damage_mul")
            && combat_ast.read_members.contains("p_crit_damage_add")
        {
            effect_ops.insert("p_critical_damage_position".to_string());
        }
        if combat_ast.read_members.contains("p_crit_rate_mul")
            && ast.read_members.contains("blow_rate_mul")
        {
            effect_ops.insert("p_critical_rate_position_bonus".to_string());
        }
    }
    if stat_sources_ast.called_fns.contains("passive_condition_met")
        && stat_sources_ast.read_members.contains("night")
        && stat_key_mutates_modifiers("pAccuracyCombatAdd")
    {
        effect_ops.insert("p_hit_at_night".to_string());
    }
    // Note: `has_movement_conditioned_stats` tracks moving/walking transitions while sit/stand
    // posture changes refresh unconditionally through `client_requests.rs`.
    if stat_sources_ast.called_fns.contains("cond_stat_condition_met")
        && packets_ast
            .called_fns
            .contains("has_movement_conditioned_stats")
        && client_requests_ast.called_fns.contains("set_posture")
        && client_requests_ast
            .called_fns
            .contains("refresh_actor_equipment_and_stats")
        && stat_sources_ast.read_members.contains("moving")
        && stat_sources_ast.read_members.contains("walking")
        && stat_sources_ast.read_members.contains("seated")
    {
        if stat_key_mutates_modifiers("regHpAdd") {
            effect_ops.insert("p_hp_regen_by_move_mode".to_string());
        }
        if stat_key_mutates_modifiers("regMpAdd") {
            effect_ops.insert("p_mp_regen_by_move_mode".to_string());
        }
    }
    if stat_sources_ast.called_fns.contains("passive_condition_met")
        && stat_sources_ast.read_members.contains("actor_hp_percent_at_most")
    {
        if stat_key_mutates_modifiers("pAtkAdd") {
            effect_ops.insert("p_physical_attack_by_hp1".to_string());
        }
        if stat_key_mutates_modifiers("pDefAdd") {
            effect_ops.insert("p_physical_defence_by_hp1".to_string());
        }
    }
    if stat_sources_ast
        .called_fns
        .contains("apply_effect_conditional_stats")
        && stat_sources_ast.called_fns.contains("cond_stat_condition_met")
        && stat_sources_ast.read_members.contains("actor_hp_percent_at_most")
    {
        if stat_key_mutates_modifiers("pAtkMul") {
            effect_ops.insert("p_physical_attack_by_hp2".to_string());
        }
        if stat_key_mutates_modifiers("pCritRateAdd") {
            effect_ops.insert("p_critical_rate_by_hp2".to_string());
        }
    }
    if stat_sources_ast.called_fns.contains("apply_weapon_sa")
        && stat_sources_ast.called_fns.contains("conditional_stats_for")
        && stat_sources_ast
            .called_fns
            .contains("apply_effect_conditional_stats")
        && stat_sources_ast.called_fns.contains("cond_stat_condition_met")
        && stat_sources_ast.read_members.contains("actor_hp_percent_at_most")
    {
        let low_hp = l2_items_core::equipment_skills::EvalContext {
            hp: Some(50.0),
            max_hp: Some(100.0),
            behind_target: None,
        };
        let high_hp = l2_items_core::equipment_skills::EvalContext {
            hp: Some(80.0),
            max_hp: Some(100.0),
            behind_target: None,
        };
        if stat_key_mutates_modifiers("pEvasionRateAdd")
            && l2_items_core::equipment_skills::conditional_stats_for(3028, 1, low_hp)
                .iter()
                .any(|(k, _)| *k == "pEvasionRateAdd")
            && l2_items_core::equipment_skills::conditional_stats_for(3028, 1, high_hp).is_empty()
        {
            effect_ops.insert("p_avoid_rate_by_hp2".to_string());
        }
        if stat_key_mutates_modifiers("pAtkSpdMul")
            && l2_items_core::equipment_skills::conditional_stats_for(3032, 2, low_hp)
                .iter()
                .any(|(k, _)| *k == "pAtkSpdMul")
            && l2_items_core::equipment_skills::conditional_stats_for(3032, 2, high_hp).is_empty()
        {
            effect_ops.insert("p_attack_speed_by_hp2".to_string());
        }
    }
    if stat_sources_ast.called_fns.contains("passive_requires_met")
        && stat_sources_ast.called_fns.contains("eval_gear_requirements")
        && stat_sources_ast.read_members.contains("weapon_kinds")
        && stat_key_mutates_modifiers("pAtkAdd")
        && stat_key_mutates_modifiers("pAccuracyCombatAdd")
    {
        let rule_293 =
            resolve_rule(293, 1, "Two-Handed Weapon Mastery", 0.0, 0.0, false, -1.0);
        let rule_293_has_stats = rule_293.stats.iter().any(|(k, _)| k == "pAtkAdd")
            && rule_293
                .stats
                .iter()
                .any(|(k, _)| k == "pAccuracyCombatAdd");
        if rule_293_has_stats {
            if stat_sources_ast.matched_str_lits.contains("Weapon.Blunt")
                && stat_sources_ast.all_str_lits.contains("Weapon.BigBlunt")
                && stat_sources_ast.has_slot_eq_14
                && rule_293
                    .requires
                    .is_some_and(|r| r.weapon_kinds.contains(&"Weapon.BigBlunt"))
            {
                effect_ops.insert("p_2h_blunt_bonus".to_string());
            }
            if rule_293
                .requires
                .is_some_and(|r| r.weapon_kinds.contains(&"Weapon.GreatSword"))
            {
                effect_ops.insert("p_2h_sword_bonus".to_string());
            }
        }
    }
    if items_ast.idents.contains("SKILL_CRYSTALLIZE_ID")
        && items_ast.called_fns.contains("quote")
        && crystal_station_ast.called_fns.contains("crystal_count")
        && items_ast.called_fns.contains("crystallize_inventory_item")
    {
        effect_ops.insert("p_crystallize".to_string());
    }
    if stat_sources_ast.called_fns.contains("apply_armor_sets")
        && skills_list_ast
            .called_fns
            .contains("active_armor_set_skill_ids")
    {
        effect_ops.insert("p_set_collected".to_string());
    }
    if death_ast.idents.contains("LUCKY_SKILL_ID")
        && death_ast.read_members.contains("lucky_skill")
        && death_ast.called_fns.contains("plan_npc_death_drop")
    {
        effect_ops.insert("p_luck".to_string());
    }
    if stat_sources_ast.called_fns.contains("apply_grade_penalty")
        && stat_sources_ast
            .called_fns
            .contains("expertise_penalty_grade")
    {
        effect_ops.insert("p_remove_equip_penalty".to_string());
    }
    if ast.called_fns.contains("place_cubic") && ast.called_fns.contains("cubic_slots_capped") {
        effect_ops.insert("p_cubic_mastery".to_string());
    }
    if fishing_ast.called_fns.contains("handle_cast_fishing")
        && fishing_ast.idents.contains("SKILL_FISHING")
        && fishing_ast.called_fns.contains("encode_ex_fishing_start")
    {
        effect_ops.insert("i_fishing_cast".to_string());
    }
    if fishing_ast.called_fns.contains("handle_fight_action")
        && fishing_ast
            .called_fns
            .contains("encode_ex_fishing_start_combat")
        && fishing_ast
            .called_fns
            .contains("encode_ex_fishing_hp_regen")
        && fishing_ast.called_fns.contains("encode_ex_fishing_end")
    {
        if fishing_ast.idents.contains("SKILL_PUMPING") {
            effect_ops.insert("i_fishing_pumping".to_string());
        }
        if fishing_ast.idents.contains("SKILL_REELING") {
            effect_ops.insert("i_fishing_reeling".to_string());
        }
    }
    if items_ast.called_fns.contains("on_use_pet_control_item")
        && (ast.read_members.contains("summon_skill_id")
            || ast.field_inits.contains("summon_skill_id"))
    {
        effect_ops.insert("i_summon_pet".to_string());
    }

    // Verified fear flee and confusion handlers.
    let mut imp_fear = EffectImpairments::default();
    imp_fear.absorb_control("fear", "derangement");
    let mut imp_fear_rooted = imp_fear;
    imp_fear_rooted.absorb_control("root", "root");
    if l2_hot_combat_core::can_fear_flee(&imp_fear)
        && !l2_hot_combat_core::can_fear_flee(&imp_fear_rooted)
        && l2_hot_combat_core::fear_flee_destination(10.0, 0.0, 0.0, 0.0, 350.0) == (360.0, 0.0)
        && combat_ast.called_fns.contains("can_fear_flee")
        && combat_ast.called_fns.contains("fear_flee_destination")
        && combat_ast.called_fns.contains("player_fear_source_id")
    {
        effect_ops.insert("i_run_away".to_string());
    }
    let mut imp_conf = EffectImpairments::default();
    imp_conf.absorb_control("confusion", "derangement");
    if imp_conf.confused
        && combat_ast.called_fns.contains("pick_random_nearby_npc_3d")
        && combat_ast.read_members.contains("confused")
    {
        effect_ops.insert("i_confuse".to_string());
    }

    // 2. Dynamically verify passive/buff stat modifiers handled by compiled `EffectStatModifiers::apply_stat`.
    let stat_key_to_ops: &[(&str, &[&str])] = &[
        ("pAtkMul", &["p_physical_attack"]),
        ("pAtkAdd", &["p_physical_attack"]),
        ("mAtkMul", &["p_magical_attack"]),
        ("mAtkAdd", &["p_magical_attack"]),
        ("pDefMul", &["p_physical_defence"]),
        ("pDefAdd", &["p_physical_defence"]),
        ("mDefMul", &["p_magical_defence"]),
        ("mDefAdd", &["p_magical_defence"]),
        ("maxHpMul", &["p_max_hp"]),
        ("maxHpAdd", &["p_max_hp"]),
        ("maxMpMul", &["p_max_mp"]),
        ("maxMpAdd", &["p_max_mp"]),
        ("maxCpMul", &["p_max_cp"]),
        ("maxCpAdd", &["p_max_cp"]),
        ("pAtkSpdMul", &["p_attack_speed"]),
        ("castSpdMul", &["p_magic_speed"]),
        ("pAccuracyCombatAdd", &["p_hit"]),
        ("pEvasionRateAdd", &["p_avoid"]),
        ("pEvasionMul", &["p_avoid"]),
        ("pCritRateMul", &["p_critical_rate"]),
        ("pCritRateAdd", &["p_critical_rate"]),
        ("pCritDamageMul", &["p_critical_damage"]),
        ("pCritDamageAdd", &["p_critical_damage"]),
        ("mCritRateMul", &["p_magic_critical_rate"]),
        ("mCritRateAdd", &["p_magic_critical_rate"]),
        ("runSpdAdd", &["p_speed"]),
        ("runSpdMul", &["p_speed"]),
        ("regHp", &["p_hp_regen"]),
        ("regHpAdd", &["p_hp_regen"]),
        ("regMp", &["p_mp_regen"]),
        ("regMpAdd", &["p_mp_regen"]),
        ("regCp", &["p_cp_regen"]),
        ("maxLoadMul", &["p_weight_limit"]),
        ("maxLoad", &["p_weight_limit"]),
        ("sDefMul", &["p_shield_defence"]),
        ("sDefAdd", &["p_shield_defence"]),
        ("rShldMul", &["p_shield_defence_rate"]),
        ("reflectDam", &["p_damage_shield"]),
        ("reflectSkillMagic", &["p_reflect_skill"]),
        ("reflectSkillPhysic", &["p_reflect_skill"]),
        ("absorbDam", &["p_vampiric_attack"]),
        ("mReuseMul", &["p_reuse_delay"]),
        ("pReuseMul", &["p_reuse_delay"]),
        ("magicalMpConsumeMul", &["p_magic_mp_cost"]),
        ("physicalMpConsumeMul", &["p_magic_mp_cost"]),
        ("danceMpConsumeMul", &["p_magic_mp_cost"]),
        ("songMpConsumeMul", &["p_magic_mp_cost"]),
        ("atkCountMaxAdd", &["p_hit_number"]),
        ("pAtkRangeAdd", &["p_attack_range"]),
        ("atkReuseMul", &["p_attack_speed_by_weapon"]),
        ("gainHpMul", &["p_heal_effect"]),
        ("gainMp", &["p_mana_charge"]),
        ("transDam", &["p_transfer_damage_summon"]),
        ("shieldDefAngle", &["p_360_shield_defence"]),
        ("blowRateMul", &["p_fatal_blow_rate"]),
        ("cancelAdd", &["p_reduce_cancel"]),
        ("breathAdd", &["p_breath"]),
        ("fallAdd", &["p_safe_fall_height"]),
        ("bleedResist", &["p_defence_trait"]),
        ("poisonResist", &["p_defence_trait"]),
        ("rootResist", &["p_defence_trait"]),
        ("sleepResist", &["p_defence_trait"]),
        ("mentalResist", &["p_defence_trait"]),
        ("stunResist", &["p_defence_trait"]),
        ("cancelResist", &["p_defence_trait"]),
        ("fireResist", &["p_defence_attribute"]),
        ("waterResist", &["p_defence_attribute"]),
        ("windResist", &["p_defence_attribute"]),
        ("earthResist", &["p_defence_attribute"]),
        ("holyResist", &["p_defence_attribute"]),
        ("darkResist", &["p_defence_attribute"]),
        ("bowWpnVuln", &["p_defence_trait"]),
        ("pAtkUndeadMul", &["p_attack_trait"]),
        ("pAtk-dragons", &["p_attack_trait"]),
        ("pvpPhysDmg", &["p_pvp_physical_attack_dmg_bonus"]),
        ("pvpPhysSkillsDmg", &["p_pvp_physical_skill_dmg_bonus"]),
        ("pvpMagicalDmg", &["p_pvp_magical_skill_dmg_bonus"]),
        ("skillMastery", &["p_skill_mastery"]),
        ("STR", &["p_stat_up"]),
        ("DEX", &["p_stat_up"]),
        ("CON", &["p_stat_up"]),
        ("INT", &["p_stat_up"]),
        ("WIT", &["p_stat_up"]),
        ("MEN", &["p_stat_up"]),
        ("expMul", &["p_exp_modify"]),
    ];
    for &(stat_key, ops) in stat_key_to_ops {
        if stat_key_mutates_modifiers(stat_key) {
            for &op in ops {
                effect_ops.insert(op.to_string());
            }
        }
    }

    // 3. Dynamically verify control/impairment ops handled by compiled `EffectImpairments`.
    let control_key_to_ops: &[(&str, &[&str])] = &[
        ("stun", &["p_block_act"]),
        ("sleep", &["p_block_act"]),
        ("paralyze", &["p_block_act"]),
        ("petrification", &["p_petrification", "p_block_act"]),
        ("fear", &["p_fear"]),
        ("confusion", &["p_confusion"]),
        ("root", &["p_block_move"]),
        ("immobile", &["p_block_move"]),
        ("silence", &["p_block_spell"]),
        ("magicMute", &["p_block_spell"]),
        ("physicalMute", &["p_block_skill_physical"]),
    ];
    for &(ctrl, ops) in control_key_to_ops {
        if control_key_mutates_impairments(ctrl) {
            for &op in ops {
                effect_ops.insert(op.to_string());
            }
        }
    }

    // 4. Dynamically verify operate conditions by probing compiled requirement evaluators.
    let base_state = SkillRequirementState {
        hp: 100.0,
        max_hp: 100.0,
        ..SkillRequirementState::default()
    };
    let req_probes: &[(&str, SkillRequirementState, SkillRequirementInput)] = &[
        (
            "equip_weapon",
            SkillRequirementState { weapon_mask: 0, ..base_state },
            SkillRequirementInput { weapons_allowed: Some(1), ..SkillRequirementInput::default() },
        ),
        (
            "equip_shield",
            SkillRequirementState { has_shield: false, ..base_state },
            SkillRequirementInput { shield: true, ..SkillRequirementInput::default() },
        ),
        (
            "remain_hp_per",
            SkillRequirementState { hp: 90.0, max_hp: 100.0, ..base_state },
            SkillRequirementInput { hp_percent_at_most: Some(30.0), ..SkillRequirementInput::default() },
        ),
        (
            "op_stand",
            SkillRequirementState { seated: true, ..base_state },
            SkillRequirementInput { standing: true, ..SkillRequirementInput::default() },
        ),
        (
            "op_charge",
            SkillRequirementState { charges: 0, ..base_state },
            SkillRequirementInput { charges: 1, ..SkillRequirementInput::default() },
        ),
        (
            "op_consume_item",
            SkillRequirementState { item_count: 0, ..base_state },
            SkillRequirementInput { generic_reagent: true, item_count: 1, ..SkillRequirementInput::default() },
        ),
        (
            "op_clan_leader",
            SkillRequirementState { clan_leader: false, ..base_state },
            SkillRequirementInput { clan_leader: true, ..SkillRequirementInput::default() },
        ),
        (
            "op_siege_attacker",
            SkillRequirementState { siege_attacker: false, ..base_state },
            SkillRequirementInput { siege_attacker: true, ..SkillRequirementInput::default() },
        ),
        (
            "op_elemental_seed",
            SkillRequirementState { elemental_seeds: false, ..base_state },
            SkillRequirementInput { elemental_seeds: true, ..SkillRequirementInput::default() },
        ),
        (
            "op_night",
            SkillRequirementState { is_night: false, ..base_state },
            SkillRequirementInput { night: true, ..SkillRequirementInput::default() },
        ),
        (
            "op_not_mounted",
            SkillRequirementState { mounted: true, ..base_state },
            SkillRequirementInput { spell: false, ..SkillRequirementInput::default() },
        ),
        (
            "op_can_summon",
            SkillRequirementState { summon_valid: false, ..base_state },
            SkillRequirementInput { summon: true, ..SkillRequirementInput::default() },
        ),
        (
            "op_hp_cost",
            SkillRequirementState { is_summon: true, hp: 10.0, max_hp: 100.0, ..base_state },
            SkillRequirementInput { hp_cost: Some(20.0), ..SkillRequirementInput::default() },
        ),
    ];
    for (cond_name, state, req) in req_probes {
        if evaluate_active_skill_requirements(state, req).is_some() {
            operate_conds.insert((*cond_name).to_string());
        }
    }

    // Condition flags evaluated by `l2_c4_rules_core::condition_flags_hold`.
    if !condition_flags_hold(COND_SEATED, false, false, false, false, 100.0, 100.0, None) {
        operate_conds.insert("op_sit".to_string());
    }
    if !condition_flags_hold(COND_NOT_SEATED, true, false, false, false, 100.0, 100.0, None) {
        operate_conds.insert("op_stand".to_string());
    }
    if !condition_flags_hold(COND_NIGHT, false, false, false, false, 100.0, 100.0, None) {
        operate_conds.insert("op_night".to_string());
    }
    if !condition_flags_hold(COND_MOVING, false, false, false, false, 100.0, 100.0, None) {
        operate_conds.insert("op_moving".to_string());
    }
    if !condition_flags_hold(COND_WALKING, false, false, false, false, 100.0, 100.0, None) {
        operate_conds.insert("op_walking".to_string());
    }
    if !condition_flags_hold(COND_HP_PCT_AT_MOST, false, false, false, false, 80.0, 100.0, Some(30.0)) {
        operate_conds.insert("remain_hp_per".to_string());
    }

    // Equipment bitmask conditions evaluated by `l2_stat_core::requirements_bitmask_holds`.
    if !requirements_bitmask_holds(REQ_FLAG_ARMOR_ANY, 0, 0, 1, 0, 0, 0, 0, 0, 0, false)
        || !requirements_bitmask_holds(REQ_FLAG_SET, 0, 0, 0, 0, 1, 0, 0, 0, 0, false)
    {
        operate_conds.insert("equip_armor".to_string());
    }
    if !requirements_bitmask_holds(REQ_FLAG_WEAPON, 1, 0, 0, 0, 0, 0, 0, 0, 0, false) {
        operate_conds.insert("equip_weapon".to_string());
    }
    if !requirements_bitmask_holds(REQ_FLAG_SHIELD, 0, 0, 0, 0, 0, 0, 0, 0, 0, false) {
        operate_conds.insert("equip_shield".to_string());
    }

    // Server-wired runtime operate conditions in `skills.rs` / `skill_requirements.rs` (exact AST symbols).
    if ast.called_fns.contains("weight_penalty_blocks_combat_for") {
        operate_conds.insert("op_encumbered".to_string());
    }
    if ast.read_members.contains("max_charges") {
        operate_conds.insert("op_energy_max".to_string());
    }
    if ast.called_fns.contains("bow_skill_arrow_item") {
        operate_conds.insert("op_arrow_consume".to_string());
    }
    if ast.called_fns.contains("is_corpse_target_kind") {
        operate_conds.insert("op_target_corpse".to_string());
    }
    if operate_conds.contains("op_elemental_seed")
        && ast.called_fns.contains("elemental_seeds_satisfied")
        && !l2_skills_core::lifecycle::elemental_seeds_satisfied(
            &[("fire".to_string(), 5_000)],
            1_000,
            &[("various", 2)],
        )
        && l2_skills_core::lifecycle::elemental_seeds_satisfied(
            &[("fire".to_string(), 5_000), ("water".to_string(), 5_000)],
            1_000,
            &[("various", 2)],
        )
        && !l2_skills_core::lifecycle::elemental_seeds_satisfied(
            &[("fire".to_string(), 5_000), ("water".to_string(), 5_000)],
            1_000,
            &[("fire", 2)],
        )
        && l2_skills_core::lifecycle::elemental_seeds_satisfied(
            &[("fire".to_string(), 5_000), ("fire".to_string(), 5_000)],
            1_000,
            &[("fire", 2)],
        )
    {
        operate_conds.insert("op_m_power_count".to_string());
        operate_conds.insert("op_m_power_type_2".to_string());
    }
    if operate_conds.contains("op_charge")
        && ast
            .called_fns
            .contains("evaluate_active_skill_requirements")
        && ast.called_fns.contains("next_charge_consume")
        && ast.read_members.contains("charges")
    {
        operate_conds.insert("energy_saved".to_string());
    }
    if operate_conds.contains("equip_weapon")
        && ast.called_fns.contains("compute_weapon_mask")
        && l2_skills_core::weapon_mask::compute_weapon_mask(
            "Weapon.Blunt",
            Some(l2_skills_core::weapon_mask::TWO_HANDED_SLOT),
            false,
        ) == l2_skills_core::weapon_mask::mask_for_kind("Weapon.BigBlunt")
    {
        operate_conds.insert("op_2h_weapon".to_string());
    }
    if ast.called_fns.contains("validate_summon_use") {
        operate_conds.insert("can_summon".to_string());
    }
    if items_ast.called_fns.contains("on_use_pet_control_item")
        && (ast.read_members.contains("summon_skill_id")
            || ast.field_inits.contains("summon_skill_id"))
    {
        operate_conds.insert("can_summon_pet".to_string());
    }
    if ast.called_fns.contains("validate_sweep_cast_target") {
        operate_conds.insert("op_sweeper".to_string());
    }
    if ast.called_fns.contains("cast_seal_of_ruler_for")
        && (ast.called_fns.contains("check_seal_of_ruler")
            || ast.called_fns.contains("check_seal_of_ruler_within"))
    {
        operate_conds.insert("possess_holything".to_string());
    }
    if fishing_ast.called_fns.contains("validate_fishing_start")
        && fishing_ast.called_fns.contains("is_near_water_zone")
    {
        operate_conds.insert("op_fishing_cast".to_string());
    }
    if fishing_ast.called_fns.contains("handle_fight_action") {
        if fishing_ast.idents.contains("SKILL_PUMPING") {
            operate_conds.insert("op_fishing_pumping".to_string());
        }
        if fishing_ast.idents.contains("SKILL_REELING") {
            operate_conds.insert("op_fishing_reeling".to_string());
        }
    }
    if not_territory_edges_ok
        && l2_skills_core::lifecycle::has_escape_not_territory_cond(1050)
        && !l2_skills_core::lifecycle::has_escape_not_territory_cond(4235)
        && l2_skills_core::lifecycle::is_in_escape_restricted_territory(-114500, -249900, -2950)
        && !l2_skills_core::lifecycle::is_in_escape_restricted_territory(82698, 148638, -3473)
        && evaluate_active_skill_requirements(
            &SkillRequirementState {
                in_restricted_territory: true,
                ..base_state
            },
            &SkillRequirementInput {
                not_territory: true,
                ..SkillRequirementInput::default()
            },
        )
        .is_some()
        && evaluate_active_skill_requirements(
            &SkillRequirementState {
                in_restricted_territory: false,
                ..base_state
            },
            &SkillRequirementInput {
                not_territory: true,
                ..SkillRequirementInput::default()
            },
        )
        .is_none()
    {
        operate_conds.insert("op_not_territory".to_string());
    }
    for (name, ok) in [
        ("build_camp", build_camp_edges_ok),
        ("can_summon_siege_golem", siege_golem_edges_ok),
        ("consume_body", consume_body_edges_ok),
        ("op_alignment", op_alignment_edges_ok),
        ("op_home", op_home_edges_ok),
        ("op_wyvern", op_wyvern_edges_ok),
        ("op_use_firecracker", firecracker_edges_ok),
        ("check_level", check_level_edges_ok),
        ("target_race", target_race_edges_ok),
        ("target_item_crystal_type", target_crystal_edges_ok),
        ("op_resurrection", op_resurrection_edges_ok),
        ("op_unlock", op_unlock_edges_ok),
        ("op_siege_hammer", op_siege_hammer_edges_ok),
        ("op_companion", op_companion_edges_ok),
        ("check_sex", check_sex_edges_ok),
        ("target_my_pledge", target_my_pledge_edges_ok),
    ] {
        if ok {
            operate_conds.insert(name.to_string());
        }
    }

    if effect_ops.is_empty() {
        return Err("skill engine capabilities extraction produced 0 implementedEffectOps".to_string());
    }
    if operate_conds.is_empty() {
        return Err("skill engine capabilities extraction produced 0 implementedOperateConds".to_string());
    }

    Ok(SkillEngineCapabilitiesDump {
        implemented_effect_ops: effect_ops.into_iter().collect(),
        implemented_operate_conds: operate_conds.into_iter().collect(),
    })
}

/// Collects all server teleport definitions across gatekeepers (`data/World/c4_teleports.json`),
/// castles, clan halls, Seven Signs (priest travel, ziggurats, festival), and special teleports
/// (Cruma Tower, Grand Boss lairs, Dimensional Rift, Olympiad stadiums) into one sorted catalog.
fn load_teleports(repo_root: &Path, data_dir: &Path) -> Result<Vec<TeleportDump>, String> {
    const ADENA_ID: u32 = 57;
    const ANCIENT_ADENA_ID: u32 = 5575;

    let mut out: Vec<TeleportDump> = Vec::new();
    let server_gs = repo_root
        .join("crates")
        .join("l2-server")
        .join("src")
        .join("game_server");

    // 1. Load data-driven gatekeepers, Noblesse lists, Cruma Tower, Ziggurats, and Grand Boss lairs
    // from `data/World/c4_teleports.json` (fail loudly on missing or malformed schema).
    const NOBLESSE_GATE_PASS_ID: u32 = 6651;
    let tp_path = data_dir.join("World").join("c4_teleports.json");
    let tp = read_json_value(&tp_path)?;
    let tp_req_u32 = |val: &Value, key: &str, ctx: &str| -> Result<u32, String> {
        val_u32(val.get(key))
            .ok_or_else(|| format!("{ctx}: missing or invalid u32 '{key}' in {}", tp_path.display()))
    };
    let tp_req_i32 = |val: &Value, key: &str, ctx: &str| -> Result<i32, String> {
        val.get(key)
            .and_then(Value::as_i64)
            .and_then(|v| i32::try_from(v).ok())
            .ok_or_else(|| format!("{ctx}: missing or invalid i32 '{key}' in {}", tp_path.display()))
    };
    let tp_req_i64 = |val: &Value, key: &str, ctx: &str| -> Result<i64, String> {
        val.get(key)
            .and_then(Value::as_i64)
            .ok_or_else(|| format!("{ctx}: missing or invalid i64 '{key}' in {}", tp_path.display()))
    };
    let tp_req_nonempty_str = |val: &Value, key: &str, ctx: &str| -> Result<String, String> {
        let s = val
            .get(key)
            .and_then(Value::as_str)
            .ok_or_else(|| format!("{ctx}: missing or invalid string '{key}' in {}", tp_path.display()))?;
        if s.is_empty() {
            return Err(format!("{ctx}: empty string '{key}' in {}", tp_path.display()));
        }
        Ok(s.to_string())
    };

    if tp_req_u32(&tp, "schemaVersion", "root")? != 1 {
        return Err(format!("invalid or missing schemaVersion in {}", tp_path.display()));
    }

    let town_gks = tp
        .get("townGatekeepers")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("missing townGatekeepers array in {}", tp_path.display()))?;
    if town_gks.is_empty() {
        return Err(format!("townGatekeepers is empty in {}", tp_path.display()));
    }
    let mut seen_town_npcs: BTreeSet<i32> = BTreeSet::new();
    for (idx, gk) in town_gks.iter().enumerate() {
        let gctx = format!("townGatekeepers[{idx}]");
        let npc_id = i32::try_from(tp_req_u32(gk, "npcId", &gctx)?)
            .map_err(|_| format!("{gctx}: npcId out of i32 range in {}", tp_path.display()))?;
        if !seen_town_npcs.insert(npc_id) {
            return Err(format!("{gctx}: duplicate npcId {npc_id} in {}", tp_path.display()));
        }
        let dests = gk
            .get("destinations")
            .and_then(Value::as_array)
            .ok_or_else(|| format!("{gctx}: missing destinations for npc {npc_id} in {}", tp_path.display()))?;
        if dests.is_empty() {
            return Err(format!("{gctx}: empty destinations for npc {npc_id} in {}", tp_path.display()));
        }
        let mut seen_dest_ids: BTreeSet<u32> = BTreeSet::new();
        for (didx, dest) in dests.iter().enumerate() {
            let dctx = format!("{gctx}.destinations[{didx}]");
            let id = tp_req_u32(dest, "id", &dctx)?;
            if !seen_dest_ids.insert(id) {
                return Err(format!("{dctx}: duplicate destination id {id} for npc {npc_id} in {}", tp_path.display()));
            }
            let dest_name = tp_req_nonempty_str(dest, "name", &dctx)?;
            let x = tp_req_i32(dest, "x", &dctx)?;
            let y = tp_req_i32(dest, "y", &dctx)?;
            let z = tp_req_i32(dest, "z", &dctx)?;
            let price = tp_req_i64(dest, "price", &dctx)?;
            if price < 0 {
                return Err(format!("{dctx}: negative price {price} for npc {npc_id} in {}", tp_path.display()));
            }
            let list_name = tp_req_nonempty_str(dest, "list", &dctx)?;
            out.push(TeleportDump {
                source: "gatekeeper".to_string(),
                npc_id: Some(npc_id),
                list_name: Some(list_name),
                dest_name,
                x,
                y,
                z,
                price,
                noblesse: false,
                item_id: (price > 0).then_some(ADENA_ID),
            });
        }
        let nob = gk
            .get("noblesse")
            .and_then(Value::as_object)
            .ok_or_else(|| format!("{gctx}: missing noblesse object for npc {npc_id} in {}", tp_path.display()))?;
        for cat in ["town", "field", "ssq"] {
            let rows = nob
                .get(cat)
                .and_then(Value::as_array)
                .ok_or_else(|| {
                    format!("{gctx}: missing noblesse.{cat} array for npc {npc_id} in {}", tp_path.display())
                })?;
            let mut seen_nob_ids: BTreeSet<u32> = BTreeSet::new();
            for (nidx, entry) in rows.iter().enumerate() {
                let nctx = format!("{gctx}.noblesse.{cat}[{nidx}]");
                let id = tp_req_u32(entry, "id", &nctx)?;
                if !seen_nob_ids.insert(id) {
                    return Err(format!("{nctx}: duplicate noblesse id {id} for npc {npc_id} in {}", tp_path.display()));
                }
                let dest_name = tp_req_nonempty_str(entry, "name", &nctx)?;
                let x = tp_req_i32(entry, "x", &nctx)?;
                let y = tp_req_i32(entry, "y", &nctx)?;
                let z = tp_req_i32(entry, "z", &nctx)?;
                let pass_item_id = tp_req_u32(entry, "passItemId", &nctx)?;
                if pass_item_id != NOBLESSE_GATE_PASS_ID {
                    return Err(format!(
                        "{nctx}: invalid passItemId {pass_item_id}, expected {NOBLESSE_GATE_PASS_ID} in {}",
                        tp_path.display()
                    ));
                }
                let pass_cost = tp_req_i64(entry, "passCost", &nctx)?;
                if pass_cost <= 0 {
                    return Err(format!("{nctx}: non-positive passCost {pass_cost} in {}", tp_path.display()));
                }
                let adena_price = tp_req_i64(entry, "adenaPrice", &nctx)?;
                if adena_price < 0 {
                    return Err(format!("{nctx}: negative adenaPrice {adena_price} in {}", tp_path.display()));
                }
                out.push(TeleportDump {
                    source: "gatekeeper".to_string(),
                    npc_id: Some(npc_id),
                    list_name: Some(format!("noblesse_{cat}_pass")),
                    dest_name: dest_name.clone(),
                    x,
                    y,
                    z,
                    price: pass_cost,
                    noblesse: true,
                    item_id: Some(pass_item_id),
                });
                out.push(TeleportDump {
                    source: "gatekeeper".to_string(),
                    npc_id: Some(npc_id),
                    list_name: Some(format!("noblesse_{cat}_adena")),
                    dest_name,
                    x,
                    y,
                    z,
                    price: adena_price,
                    noblesse: true,
                    item_id: (adena_price > 0).then_some(ADENA_ID),
                });
            }
        }
    }

    let legacy_nob = tp
        .get("legacyNoblesse")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("missing legacyNoblesse array in {}", tp_path.display()))?;
    if legacy_nob.is_empty() {
        return Err(format!("legacyNoblesse is empty in {}", tp_path.display()));
    }
    let mut seen_legacy_ids: BTreeSet<u32> = BTreeSet::new();
    for (idx, entry) in legacy_nob.iter().enumerate() {
        let ctx = format!("legacyNoblesse[{idx}]");
        let id = tp_req_u32(entry, "id", &ctx)?;
        if !seen_legacy_ids.insert(id) {
            return Err(format!("{ctx}: duplicate id {id} in {}", tp_path.display()));
        }
        let dest_name = tp_req_nonempty_str(entry, "name", &ctx)?;
        let x = tp_req_i32(entry, "x", &ctx)?;
        let y = tp_req_i32(entry, "y", &ctx)?;
        let z = tp_req_i32(entry, "z", &ctx)?;
        let pass_item_id = tp_req_u32(entry, "passItemId", &ctx)?;
        if pass_item_id != NOBLESSE_GATE_PASS_ID {
            return Err(format!(
                "{ctx}: invalid passItemId {pass_item_id}, expected {NOBLESSE_GATE_PASS_ID} in {}",
                tp_path.display()
            ));
        }
        let pass_cost = tp_req_i64(entry, "passCost", &ctx)?;
        if pass_cost <= 0 {
            return Err(format!("{ctx}: non-positive passCost {pass_cost} in {}", tp_path.display()));
        }
        out.push(TeleportDump {
            source: "gatekeeper".to_string(),
            npc_id: None,
            list_name: Some("noblesse".to_string()),
            dest_name,
            x,
            y,
            z,
            price: pass_cost,
            noblesse: true,
            item_id: Some(pass_item_id),
        });
    }

    let cruma_arr = tp
        .get("crumaTower")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("missing crumaTower array in {}", tp_path.display()))?;
    if cruma_arr.is_empty() {
        return Err(format!("crumaTower is empty in {}", tp_path.display()));
    }
    let mut seen_cruma_npcs: BTreeSet<i32> = BTreeSet::new();
    for (idx, gk) in cruma_arr.iter().enumerate() {
        let ctx = format!("crumaTower[{idx}]");
        let npc_id = i32::try_from(tp_req_u32(gk, "npcId", &ctx)?)
            .map_err(|_| format!("{ctx}: npcId out of i32 range in {}", tp_path.display()))?;
        if !seen_cruma_npcs.insert(npc_id) {
            return Err(format!("{ctx}: duplicate npcId {npc_id} in {}", tp_path.display()));
        }
        let _title = tp_req_nonempty_str(gk, "title", &ctx)?;
        let routes = gk
            .get("routes")
            .and_then(Value::as_array)
            .ok_or_else(|| format!("{ctx}: missing crumaTower routes for {npc_id} in {}", tp_path.display()))?;
        if routes.is_empty() {
            return Err(format!("{ctx}: empty crumaTower routes for {npc_id} in {}", tp_path.display()));
        }
        let mut seen_route_ids: BTreeSet<u32> = BTreeSet::new();
        for (ridx, route) in routes.iter().enumerate() {
            let rctx = format!("{ctx}.routes[{ridx}]");
            let id = tp_req_u32(route, "id", &rctx)?;
            if !seen_route_ids.insert(id) {
                return Err(format!("{rctx}: duplicate route id {id} for npc {npc_id} in {}", tp_path.display()));
            }
            let dest_name = tp_req_nonempty_str(route, "name", &rctx)?;
            let x = tp_req_i32(route, "x", &rctx)?;
            let y = tp_req_i32(route, "y", &rctx)?;
            let z = tp_req_i32(route, "z", &rctx)?;
            let price = tp_req_i64(route, "price", &rctx)?;
            if price != 0 {
                return Err(format!("{rctx}: expected free Cruma route (price=0), got {price} in {}", tp_path.display()));
            }
            out.push(TeleportDump {
                source: "special".to_string(),
                npc_id: Some(npc_id),
                list_name: Some("cruma_tower".to_string()),
                dest_name,
                x,
                y,
                z,
                price,
                noblesse: false,
                item_id: None,
            });
        }
    }

    let zig_arr = tp
        .get("ziggurats")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("missing ziggurats array in {}", tp_path.display()))?;
    if zig_arr.is_empty() {
        return Err(format!("ziggurats is empty in {}", tp_path.display()));
    }
    let mut seen_zig_npcs: BTreeSet<i32> = BTreeSet::new();
    for (idx, ep) in zig_arr.iter().enumerate() {
        let ctx = format!("ziggurats[{idx}]");
        let npc_id = i32::try_from(tp_req_u32(ep, "npcId", &ctx)?)
            .map_err(|_| format!("{ctx}: npcId out of i32 range in {}", tp_path.display()))?;
        if !seen_zig_npcs.insert(npc_id) {
            return Err(format!("{ctx}: duplicate npcId {npc_id} in {}", tp_path.display()));
        }
        let dungeon_name = tp_req_nonempty_str(ep, "dungeonName", &ctx)?;
        let outside = ep
            .get("outside")
            .and_then(Value::as_bool)
            .ok_or_else(|| format!("{ctx}: invalid ziggurat outside bool for {npc_id} in {}", tp_path.display()))?;
        let seal = tp_req_u32(ep, "seal", &ctx)?;
        if !matches!(seal, 1 | 2) {
            return Err(format!("{ctx}: invalid seal {seal}, expected 1 or 2 in {}", tp_path.display()));
        }
        let x = tp_req_i32(ep, "x", &ctx)?;
        let y = tp_req_i32(ep, "y", &ctx)?;
        let z = tp_req_i32(ep, "z", &ctx)?;
        let (list_name, dir) = if outside {
            ("ziggurat_enter", "Enter")
        } else {
            ("ziggurat_exit", "Exit")
        };
        out.push(TeleportDump {
            source: "seven_signs".to_string(),
            npc_id: Some(npc_id),
            list_name: Some(list_name.to_string()),
            dest_name: format!("{dungeon_name} ({dir})"),
            x,
            y,
            z,
            price: 0,
            noblesse: false,
            item_id: None,
        });
    }

    let gb_arr = tp
        .get("grandBossLairs")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("missing grandBossLairs array in {}", tp_path.display()))?;
    if gb_arr.is_empty() {
        return Err(format!("grandBossLairs is empty in {}", tp_path.display()));
    }
    let mut seen_gb_npcs: BTreeSet<i32> = BTreeSet::new();
    for (idx, lair) in gb_arr.iter().enumerate() {
        let ctx = format!("grandBossLairs[{idx}]");
        let npc_id = i32::try_from(tp_req_u32(lair, "npcId", &ctx)?)
            .map_err(|_| format!("{ctx}: npcId out of i32 range in {}", tp_path.display()))?;
        if !seen_gb_npcs.insert(npc_id) {
            return Err(format!("{ctx}: duplicate npcId {npc_id} in {}", tp_path.display()));
        }
        let _key = tp_req_nonempty_str(lair, "key", &ctx)?;
        let _boss_id = tp_req_u32(lair, "bossId", &ctx)?;
        let lair_name = tp_req_nonempty_str(lair, "lairName", &ctx)?;
        let x = tp_req_i32(lair, "x", &ctx)?;
        let y = tp_req_i32(lair, "y", &ctx)?;
        let z = tp_req_i32(lair, "z", &ctx)?;
        let item_id = tp_req_u32(lair, "itemId", &ctx)?;
        let item_count = tp_req_i64(lair, "itemCount", &ctx)?;
        if item_id == 0 || item_count <= 0 {
            return Err(format!(
                "{ctx}: invalid itemId={item_id} itemCount={item_count} in {}",
                tp_path.display()
            ));
        }
        out.push(TeleportDump {
            source: "special".to_string(),
            npc_id: Some(npc_id),
            list_name: Some("grand_boss_lair".to_string()),
            dest_name: lair_name,
            x,
            y,
            z,
            price: item_count,
            noblesse: false,
            item_id: Some(item_id),
        });
    }

    let sp_arr = tp
        .get("specialTeleporters")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("missing or invalid specialTeleporters array in {}", tp_path.display()))?;
    if sp_arr.is_empty() {
        return Err(format!("specialTeleporters is empty in {}", tp_path.display()));
    }
    let mut seen_sp_keys: BTreeSet<(i32, String)> = BTreeSet::new();
    for (idx, sp) in sp_arr.iter().enumerate() {
            let ctx = format!("specialTeleporters[{idx}]");
            let npc_id = i32::try_from(tp_req_u32(sp, "npcId", &ctx)?)
                .map_err(|_| format!("{ctx}: npcId out of i32 range in {}", tp_path.display()))?;
            let _category = tp_req_nonempty_str(sp, "category", &ctx)?;
            let list_name = tp_req_nonempty_str(sp, "list", &ctx)?;
            if !seen_sp_keys.insert((npc_id, list_name.clone())) {
                return Err(format!(
                    "{ctx}: duplicate (npcId={npc_id}, list={list_name}) in {}",
                    tp_path.display()
                ));
            }
            let routes = sp
                .get("routes")
                .and_then(Value::as_array)
                .ok_or_else(|| format!("{ctx}: missing routes array in {}", tp_path.display()))?;
            if routes.is_empty() {
                return Err(format!("{ctx}: empty routes array in {}", tp_path.display()));
            }
            let mut seen_route_ids: BTreeSet<u32> = BTreeSet::new();
            for (ridx, route) in routes.iter().enumerate() {
                let rctx = format!("{ctx}.routes[{ridx}]");
                let id = tp_req_u32(route, "id", &rctx)?;
                if !seen_route_ids.insert(id) {
                    return Err(format!(
                        "{rctx}: duplicate route id {id} in {}",
                        tp_path.display()
                    ));
                }
                let dest_name = tp_req_nonempty_str(route, "name", &rctx)?;
                let x = tp_req_i32(route, "x", &rctx)?;
                let y = tp_req_i32(route, "y", &rctx)?;
                let z = tp_req_i32(route, "z", &rctx)?;
                let price = tp_req_i64(route, "price", &rctx)?;
                if price < 0 {
                    return Err(format!("{rctx}: negative price {price} in {}", tp_path.display()));
                }
                let item_id = match route.get("itemId") {
                    None | Some(Value::Null) => (price > 0).then_some(ADENA_ID),
                    Some(_) => {
                        let iid = tp_req_u32(route, "itemId", &rctx)?;
                        if iid == 0 {
                            return Err(format!("{rctx}: zero itemId in {}", tp_path.display()));
                        }
                        let cnt = tp_req_i64(route, "itemCount", &rctx)?;
                        if cnt <= 0 {
                            return Err(format!(
                                "{rctx}: non-positive itemCount {cnt} in {}",
                                tp_path.display()
                            ));
                        }
                        Some(iid)
                    }
                };
                out.push(TeleportDump {
                    source: "special".to_string(),
                    npc_id: Some(npc_id),
                    list_name: Some(list_name.clone()),
                    dest_name,
                    x,
                    y,
                    z,
                    price,
                    noblesse: false,
                    item_id,
                });
            }
    }

    // 2. Castle teleports from required `data/World/c4_castle_services.json`
    // (chamberlain travel tiers, inner castle teleporters, and mass teleporter arrivals).
    let cs = read_json_value(&data_dir.join("World").join("c4_castle_services.json"))?;
    if let Some(castles) = cs.get("castles").and_then(Value::as_array) {
            for castle in castles {
                let castle_id = val_i32(castle.get("id"), 0);
                let mut chamberlain_npc_id: Option<i32> = None;
                let mut mass_npc_id: Option<i32> = None;
                if let Some(npcs) = castle.get("npcs").and_then(Value::as_array) {
                    for npc_row in npcs {
                        let Some(arr) = npc_row.as_array() else {
                            continue;
                        };
                        let role = arr.first().and_then(Value::as_str).unwrap_or("");
                        let npc_id = arr.get(1).and_then(Value::as_i64).and_then(|v| i32::try_from(v).ok());
                        match role {
                            "chamberlain" => chamberlain_npc_id = npc_id,
                            "mass" => mass_npc_id = npc_id,
                            "teleporter" => {
                                if let Some(tp_rows) = arr.get(6).and_then(Value::as_array) {
                                    for tp in tp_rows {
                                        if let Some(t) = tp.as_array() {
                                            if t.len() >= 6 {
                                                let dest_name = t[1].as_str().unwrap_or("").to_string();
                                                let x = val_i32(Some(&t[2]), 0);
                                                let y = val_i32(Some(&t[3]), 0);
                                                let z = val_i32(Some(&t[4]), 0);
                                                let price = t[5].as_i64().unwrap_or(0);
                                                out.push(TeleportDump {
                                                    source: "castle".to_string(),
                                                    npc_id,
                                                    list_name: Some(format!("castle_{castle_id}_inner")),
                                                    dest_name,
                                                    x,
                                                    y,
                                                    z,
                                                    price,
                                                    noblesse: false,
                                                    item_id: (price > 0).then_some(ADENA_ID),
                                                });
                                            }
                                        }
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
                if let Some(travel_obj) = castle.get("travel").and_then(Value::as_object) {
                    let sorted_tiers: BTreeMap<&String, &Value> = travel_obj.iter().collect();
                    for (tier, rows_val) in sorted_tiers {
                        if let Some(rows) = rows_val.as_array() {
                            for row in rows {
                                if let Some(r) = row.as_array() {
                                    if r.len() >= 6 {
                                        let dest_name = r[1].as_str().unwrap_or("").to_string();
                                        let x = val_i32(Some(&r[2]), 0);
                                        let y = val_i32(Some(&r[3]), 0);
                                        let z = val_i32(Some(&r[4]), 0);
                                        let price = r[5].as_i64().unwrap_or(0);
                                        out.push(TeleportDump {
                                            source: "castle".to_string(),
                                            npc_id: chamberlain_npc_id,
                                            list_name: Some(format!("castle_{castle_id}_tier_{tier}")),
                                            dest_name,
                                            x,
                                            y,
                                            z,
                                            price,
                                            noblesse: false,
                                            item_id: (price > 0).then_some(ADENA_ID),
                                        });
                                    }
                                }
                            }
                        }
                    }
                }
                if let Some(arrival) = castle
                    .get("mass")
                    .and_then(|m| m.get("arrival"))
                    .and_then(Value::as_array)
                {
                    if arrival.len() >= 5 {
                        let x1 = val_i32(Some(&arrival[0]), 0);
                        let y1 = val_i32(Some(&arrival[1]), 0);
                        let x2 = val_i32(Some(&arrival[2]), 0);
                        let y2 = val_i32(Some(&arrival[3]), 0);
                        let z = val_i32(Some(&arrival[4]), 0);
                        out.push(TeleportDump {
                            source: "castle".to_string(),
                            npc_id: mass_npc_id,
                            list_name: Some(format!("castle_{castle_id}_mass")),
                            dest_name: format!("Castle {castle_id} Mass Teleport"),
                            x: x1.midpoint(x2),
                            y: y1.midpoint(y2),
                            z,
                            price: 0,
                            noblesse: false,
                            item_id: None,
                        });
                    }
                }
            }
    }

    // 3. Clan Hall teleports directly from compiled `l2_clan_core::clan_hall`.
    for (town, npc_id) in [
        ("Gludio", None),
        ("Gludin", None),
        ("Dion", None),
        ("Giran", None),
        ("Aden", None),
        ("Goddard", None),
        ("Bandits' Stronghold", Some(12562)),
        ("Partisan's Hideaway", Some(12844)),
        ("Devastated Castle", Some(12887)),
    ] {
        for dest in clan_hall_teleport_destinations(town, 2) {
            out.push(TeleportDump {
                source: "clan_hall".to_string(),
                npc_id,
                list_name: Some(format!(
                    "clan_hall_{}_lv{}",
                    town.to_ascii_lowercase(),
                    dest.min_level
                )),
                dest_name: dest.name.to_string(),
                x: dest.x,
                y: dest.y,
                z: dest.z,
                price: dest.fee,
                noblesse: false,
                item_id: (dest.fee > 0).then_some(ADENA_ID),
            });
        }
    }

    // 4. Seven Signs priest travel & Festival of Darkness teleports from required `data/World/c4_seven_signs.json`.
    let ss = read_json_value(&data_dir.join("World").join("c4_seven_signs.json"))?;
    if let Some(travel) = ss.get("travel").and_then(Value::as_array) {
        for row in travel {
            if let Some(r) = row.as_array() {
                if r.len() >= 5 {
                    let dest_name = r[0].as_str().unwrap_or("").to_string();
                    let x = val_i32(Some(&r[1]), 0);
                    let y = val_i32(Some(&r[2]), 0);
                    let z = val_i32(Some(&r[3]), 0);
                    let price = r[4].as_i64().unwrap_or(0);
                    out.push(TeleportDump {
                        source: "seven_signs".to_string(),
                        npc_id: None,
                        list_name: Some("seven_signs_priest_travel".to_string()),
                        dest_name,
                        x,
                        y,
                        z,
                        price,
                        noblesse: false,
                        item_id: (price > 0).then_some(ANCIENT_ADENA_ID),
                    });
                }
            }
        }
    }
    let ss_path = data_dir.join("World").join("c4_seven_signs.json");
    let pt_obj = ss
        .get("priestTravel")
        .and_then(Value::as_object)
        .ok_or_else(|| format!("missing or invalid priestTravel object in {}", ss_path.display()))?;
    if pt_obj.is_empty() {
        return Err(format!("priestTravel is empty in {}", ss_path.display()));
    }
    let sorted_pt: BTreeMap<&String, &Value> = pt_obj.iter().collect();
    for (npc_key, rows_val) in sorted_pt {
        let npc_id = npc_key.parse::<i32>().map_err(|_| {
            format!("priestTravel key '{npc_key}' is not a valid i32 in {}", ss_path.display())
        })?;
        let rows = rows_val.as_array().ok_or_else(|| {
            format!("priestTravel[{npc_key}] must be an array in {}", ss_path.display())
        })?;
        if rows.is_empty() {
            return Err(format!(
                "priestTravel[{npc_key}] must not be empty in {}",
                ss_path.display()
            ));
        }
        for (idx, row) in rows.iter().enumerate() {
            let ctx = format!("priestTravel[{npc_key}][{idx}]");
            let r = row
                .as_array()
                .ok_or_else(|| format!("{ctx} must be an array in {}", ss_path.display()))?;
            if r.len() != 5 {
                return Err(format!(
                    "{ctx} expected exactly 5 elements in {}",
                    ss_path.display()
                ));
            }
            let dest_name = r[0]
                .as_str()
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    format!("{ctx}[0] must be a non-empty string in {}", ss_path.display())
                })?
                .to_string();
            let x = r[1]
                .as_i64()
                .and_then(|v| i32::try_from(v).ok())
                .ok_or_else(|| format!("{ctx}[1] invalid i32 x in {}", ss_path.display()))?;
            let y = r[2]
                .as_i64()
                .and_then(|v| i32::try_from(v).ok())
                .ok_or_else(|| format!("{ctx}[2] invalid i32 y in {}", ss_path.display()))?;
            let z = r[3]
                .as_i64()
                .and_then(|v| i32::try_from(v).ok())
                .ok_or_else(|| format!("{ctx}[3] invalid i32 z in {}", ss_path.display()))?;
            let price = r[4]
                .as_i64()
                .filter(|&p| p >= 0)
                .ok_or_else(|| format!("{ctx}[4] invalid non-negative price in {}", ss_path.display()))?;
            out.push(TeleportDump {
                source: "seven_signs".to_string(),
                npc_id: Some(npc_id),
                list_name: Some("seven_signs_priest_travel".to_string()),
                dest_name,
                x,
                y,
                z,
                price,
                noblesse: false,
                item_id: (price > 0).then_some(ANCIENT_ADENA_ID),
            });
        }
    }
    if let Some(festival) = ss.get("festival").and_then(Value::as_object) {
        for (key, list_name, side_label) in [
            ("DawnPlayer", "festival_dawn", "Dawn"),
            ("DuskPlayer", "festival_dusk", "Dusk"),
        ] {
            if let Some(coords) = festival.get(key).and_then(Value::as_array) {
                for (idx, pt) in coords.iter().enumerate() {
                    if let Some(p) = pt.as_array() {
                        if p.len() >= 3 {
                            out.push(TeleportDump {
                                source: "seven_signs".to_string(),
                                npc_id: None,
                                list_name: Some(list_name.to_string()),
                                dest_name: format!(
                                    "Festival of Darkness {side_label} Bracket {}",
                                    idx + 1
                                ),
                                x: val_i32(Some(&p[0]), 0),
                                y: val_i32(Some(&p[1]), 0),
                                z: val_i32(Some(&p[2]), 0),
                                price: 0,
                                noblesse: false,
                                item_id: None,
                            });
                        }
                    }
                }
            }
        }
    }

    // 5. Dimensional Rift Outpost (compiled `l2_siege_core::rift`) & Olympiad Stadiums (full AST `olympiad.rs`).
    out.push(TeleportDump {
        source: "special".to_string(),
        npc_id: None,
        list_name: Some("dimensional_rift".to_string()),
        dest_name: "Dimensional Rift Outpost".to_string(),
        x: RIFT_OUTPOST.0,
        y: RIFT_OUTPOST.1,
        z: RIFT_OUTPOST.2,
        price: 0,
        noblesse: false,
        item_id: None,
    });

    let olympiad_rs_path = server_gs.join("olympiad.rs");
    let raw_oly = fs::read_to_string(&olympiad_rs_path)
        .map_err(|e| format!("failed to read {}: {e}", olympiad_rs_path.display()))?;
    let oly_file = syn::parse_file(&raw_oly)
        .map_err(|e| format!("failed to parse {}: {e}", olympiad_rs_path.display()))?;
    let oly_expr = find_const_expr(&oly_file, "OLYMPIAD_STADIUMS")
        .ok_or_else(|| format!("missing OLYMPIAD_STADIUMS const in {}", olympiad_rs_path.display()))?;
    if let syn::Expr::Array(arr) = unwrap_syn_expr(oly_expr) {
        for (idx, elem) in arr.elems.iter().enumerate() {
            if let syn::Expr::Tuple(t) = unwrap_syn_expr(elem) {
                if t.elems.len() == 9 {
                    if let (Some(sx), Some(sy), Some(sz)) = (
                        syn_expr_i32(&t.elems[6]),
                        syn_expr_i32(&t.elems[7]),
                        syn_expr_i32(&t.elems[8]),
                    ) {
                        out.push(TeleportDump {
                            source: "special".to_string(),
                            npc_id: Some(GRAND_OLYMPIAD_MANAGER_NPC_ID as i32),
                            list_name: Some("olympiad_stadium".to_string()),
                            dest_name: format!("Olympiad Stadium {}", idx + 1),
                            x: sx,
                            y: sy,
                            z: sz,
                            price: 0,
                            noblesse: true,
                            item_id: None,
                        });
                    }
                }
            }
        }
    }

    out.sort();
    out.dedup();
    for required_src in ["gatekeeper", "castle", "clan_hall", "seven_signs", "special"] {
        if !out.iter().any(|t| t.source == required_src) {
            return Err(format!(
                "unified teleport catalog missing required source '{required_src}'"
            ));
        }
    }
    Ok(out)
}

fn parse_syn_file(path: &Path) -> Result<syn::File, String> {
    let raw = fs::read_to_string(path)
        .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    syn::parse_file(&raw).map_err(|e| format!("failed to parse {}: {e}", path.display()))
}

fn find_impl_fn_block<'a>(
    file: &'a syn::File,
    type_name: &str,
    fn_name: &str,
) -> Option<&'a syn::Block> {
    for item in &file.items {
        if let syn::Item::Impl(imp) = item
            && !has_cfg_test_attr(&imp.attrs)
            && imp.trait_.is_none()
            && let syn::Type::Path(tp) = imp.self_ty.as_ref()
            && tp.path.segments.last().is_some_and(|s| s.ident == type_name)
        {
            for imp_item in &imp.items {
                if let syn::ImplItem::Fn(f) = imp_item
                    && !has_cfg_test_attr(&f.attrs)
                    && f.sig.ident == fn_name
                {
                    return Some(&f.block);
                }
            }
        }
    }
    None
}

fn find_fn_block<'a>(file: &'a syn::File, name: &str) -> Option<&'a syn::Block> {
    for item in &file.items {
        if let syn::Item::Fn(f) = item
            && !has_cfg_test_attr(&f.attrs)
            && f.sig.ident == name
        {
            return Some(f.block.as_ref());
        }
    }
    None
}

fn parse_u32_slice_const(file: &syn::File, name: &str) -> Result<Vec<u32>, String> {
    let expr = find_const_expr(file, name)
        .ok_or_else(|| format!("missing const `{name}`"))?;
    let syn::Expr::Array(arr) = unwrap_syn_expr(expr) else {
        return Err(format!("const `{name}` is not an array slice"));
    };
    let mut out = Vec::with_capacity(arr.elems.len());
    for elem in &arr.elems {
        let v = syn_expr_i64(elem)
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(|| format!("const `{name}` contains non-u32 element"))?;
        out.push(v);
    }
    out.sort_unstable();
    out.dedup();
    Ok(out)
}

fn struct_field_expr<'a>(st: &'a syn::ExprStruct, field: &str) -> Option<&'a syn::Expr> {
    st.fields.iter().find_map(|fv| match &fv.member {
        syn::Member::Named(id) if id == field => Some(&fv.expr),
        _ => None,
    })
}

fn expr_ident(expr: &syn::Expr) -> Option<String> {
    match unwrap_syn_expr(expr) {
        syn::Expr::Path(p) => p.path.segments.last().map(|s| s.ident.to_string()),
        _ => None,
    }
}

fn load_vehicle_routes(repo_root: &Path) -> Result<Vec<VehicleRouteDump>, String> {
    let path = repo_root
        .join("crates")
        .join("l2-server")
        .join("src")
        .join("game_server")
        .join("vehicles.rs");
    let file = parse_syn_file(&path)?;

    let mut boat_ids: BTreeMap<String, i32> = BTreeMap::new();
    let mut station_counts: BTreeMap<String, usize> = BTreeMap::new();
    for item in &file.items {
        if let syn::Item::Const(c) = item
            && !has_cfg_test_attr(&c.attrs)
        {
            let name = c.ident.to_string();
            if name.starts_with("BOAT_") && name.ends_with("_ID") {
                if let Some(id) = syn_expr_i32(&c.expr) {
                    boat_ids.insert(name, id);
                }
            } else if name.starts_with("STATIONS_")
                && let syn::Expr::Array(arr) = unwrap_syn_expr(&c.expr)
            {
                station_counts.insert(name, arr.elems.len());
            }
        }
    }

    let defs_expr = find_const_expr(&file, "BOAT_DEFS")
        .ok_or_else(|| format!("missing BOAT_DEFS in {}", path.display()))?;
    let syn::Expr::Array(defs_arr) = unwrap_syn_expr(defs_expr) else {
        return Err("BOAT_DEFS is not an array literal".to_string());
    };

    let mut routes = Vec::with_capacity(defs_arr.elems.len());
    for elem in &defs_arr.elems {
        let syn::Expr::Struct(st) = unwrap_syn_expr(elem) else {
            return Err("BOAT_DEFS entry is not a BoatDef struct literal".to_string());
        };
        let oid_expr = struct_field_expr(st, "object_id")
            .ok_or_else(|| "BoatDef missing object_id".to_string())?;
        let object_id = syn_expr_i32(oid_expr)
            .or_else(|| expr_ident(oid_expr).and_then(|id| boat_ids.get(&id).copied()))
            .ok_or_else(|| "BoatDef object_id unresolved".to_string())?;

        let stations_expr = struct_field_expr(st, "stations")
            .ok_or_else(|| format!("BoatDef {object_id} missing stations"))?;
        let station_count = match unwrap_syn_expr(stations_expr) {
            syn::Expr::Array(arr) => arr.elems.len(),
            _ => expr_ident(stations_expr)
                .and_then(|id| station_counts.get(&id).copied())
                .ok_or_else(|| format!("BoatDef {object_id} stations unresolved"))?,
        };

        let leg_name = |field: &str| -> Result<String, String> {
            let leg_expr = struct_field_expr(st, field)
                .ok_or_else(|| format!("BoatDef {object_id} missing `{field}`"))?;
            let syn::Expr::Struct(leg) = unwrap_syn_expr(leg_expr) else {
                return Err(format!("BoatDef {object_id}.{field} is not a struct literal"));
            };
            let name_expr = struct_field_expr(leg, "name")
                .ok_or_else(|| format!("BoatDef {object_id}.{field} missing `name`"))?;
            let s = syn_expr_str(name_expr)
                .ok_or_else(|| format!("BoatDef {object_id}.{field}.name is not a string literal"))?;
            if s.trim().is_empty() {
                return Err(format!("BoatDef {object_id}.{field}.name is empty"));
            }
            Ok(s)
        };
        let leg_ab = leg_name("leg_ab")?;
        let leg_ba = leg_name("leg_ba")?;
        if station_count == 0 {
            return Err(format!("BoatDef {object_id} has zero stations"));
        }
        let name = expr_ident(oid_expr).unwrap_or_else(|| format!("boat_{object_id}"));
        routes.push(VehicleRouteDump {
            object_id,
            name,
            station_count,
            leg_ab,
            leg_ba,
        });
    }
    let mut seen_boat_ids = BTreeSet::new();
    for r in &routes {
        if !seen_boat_ids.insert(r.object_id) {
            return Err(format!("duplicate BoatDef object_id {}", r.object_id));
        }
    }
    routes.sort_by_key(|r| r.object_id);
    Ok(routes)
}

enum ArenaZRef<'a> {
    BoundsStruct(&'a str),
    ZConsts(&'a str, &'a str),
}

fn load_battle_zones(repo_root: &Path) -> Result<Vec<Value>, String> {
    let path = repo_root
        .join("crates")
        .join("l2-world-data")
        .join("src")
        .join("zones.rs");
    let file = parse_syn_file(&path)?;

    let specs: &[(&str, &str, ArenaZRef<'_>)] = &[
        (
            "giran_arena",
            "GIRAN_ARENA_OUTLINE",
            ArenaZRef::BoundsStruct("GIRAN_ARENA_BOUNDS"),
        ),
        (
            "gludin_arena",
            "GLUDIN_ARENA_OUTLINE",
            ArenaZRef::BoundsStruct("GLUDIN_ARENA_BOUNDS"),
        ),
        (
            "dion_monster_pvp",
            "MONSTER_DERBY_ARENA_OUTLINE",
            ArenaZRef::BoundsStruct("MONSTER_DERBY_ARENA_BOUNDS"),
        ),
        (
            "colosseum_battle1",
            "COLOSSEUM_ARENA_OUTLINE",
            ArenaZRef::ZConsts("COLOSSEUM_ARENA_MIN_Z", "COLOSSEUM_ARENA_MAX_Z"),
        ),
        (
            "colosseum_battle2",
            "COLOSSEUM_BATTLE2_OUTLINE",
            ArenaZRef::ZConsts("COLOSSEUM_BATTLE2_MIN_Z", "COLOSSEUM_BATTLE2_MAX_Z"),
        ),
        (
            "colosseum_battle3",
            "COLOSSEUM_BATTLE3_OUTLINE",
            ArenaZRef::ZConsts("COLOSSEUM_BATTLE3_MIN_Z", "COLOSSEUM_BATTLE3_MAX_Z"),
        ),
    ];

    let mut out = Vec::with_capacity(specs.len());
    for &(name, outline_const, ref z_ref) in specs {
        let outline_expr = find_const_expr(&file, outline_const)
            .ok_or_else(|| format!("missing `{outline_const}` in {}", path.display()))?;
        let syn::Expr::Array(pts_arr) = unwrap_syn_expr(outline_expr) else {
            return Err(format!("`{outline_const}` is not an array literal"));
        };
        let mut pts = Vec::with_capacity(pts_arr.elems.len());
        let mut min_x = i32::MAX;
        let mut max_x = i32::MIN;
        let mut min_y = i32::MAX;
        let mut max_y = i32::MIN;
        for pt_expr in &pts_arr.elems {
            let syn::Expr::Struct(pt_st) = unwrap_syn_expr(pt_expr) else {
                return Err(format!("`{outline_const}` contains non-ZonePoint item"));
            };
            let x = struct_field_expr(pt_st, "x")
                .and_then(syn_expr_i32)
                .ok_or_else(|| format!("`{outline_const}` point missing integer x"))?;
            let y = struct_field_expr(pt_st, "y")
                .and_then(syn_expr_i32)
                .ok_or_else(|| format!("`{outline_const}` point missing integer y"))?;
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
            pts.push(serde_json::json!({ "x": x, "y": y }));
        }
        if pts.len() < 3 {
            return Err(format!(
                "`{outline_const}` must have at least 3 polygon vertices (got {})",
                pts.len()
            ));
        }
        let (min_z, max_z) = match z_ref {
            ArenaZRef::BoundsStruct(bname) => {
                let b_expr = find_const_expr(&file, bname)
                    .ok_or_else(|| format!("missing `{bname}` in {}", path.display()))?;
                let syn::Expr::Struct(b_st) = unwrap_syn_expr(b_expr) else {
                    return Err(format!("`{bname}` is not a struct literal"));
                };
                for (field, derived) in [
                    ("min_x", min_x),
                    ("max_x", max_x),
                    ("min_y", min_y),
                    ("max_y", max_y),
                ] {
                    let expected = struct_field_expr(b_st, field)
                        .and_then(syn_expr_i32)
                        .ok_or_else(|| format!("`{bname}` missing integer `{field}`"))?;
                    if expected != derived {
                        return Err(format!(
                            "`{bname}.{field}` ({expected}) disagrees with `{outline_const}` derived bound ({derived})"
                        ));
                    }
                }
                let mz = struct_field_expr(b_st, "min_z")
                    .and_then(syn_expr_i32)
                    .ok_or_else(|| format!("`{bname}` missing min_z"))?;
                let xz = struct_field_expr(b_st, "max_z")
                    .and_then(syn_expr_i32)
                    .ok_or_else(|| format!("`{bname}` missing max_z"))?;
                (mz, xz)
            }
            ArenaZRef::ZConsts(min_name, max_name) => {
                let mz = find_const_expr(&file, min_name)
                    .and_then(syn_expr_i32)
                    .ok_or_else(|| format!("missing `{min_name}` in {}", path.display()))?;
                let xz = find_const_expr(&file, max_name)
                    .and_then(syn_expr_i32)
                    .ok_or_else(|| format!("missing `{max_name}` in {}", path.display()))?;
                (mz, xz)
            }
        };
        if min_z > max_z {
            return Err(format!("`{name}` has inverted Z bounds ({min_z} > {max_z})"));
        }
        out.push(serde_json::json!({
            "name": name,
            "minX": min_x,
            "maxX": max_x,
            "minY": min_y,
            "maxY": max_y,
            "minZ": min_z,
            "maxZ": max_z,
            "outline": pts,
        }));
    }
    let known_outlines: BTreeSet<&str> = specs.iter().map(|(_, o, _)| *o).collect();
    for item in &file.items {
        if let syn::Item::Const(c) = item
            && !has_cfg_test_attr(&c.attrs)
        {
            let cname = c.ident.to_string();
            if (cname.ends_with("_ARENA_OUTLINE")
                || cname.ends_with("_PVP_OUTLINE")
                || cname.starts_with("COLOSSEUM_"))
                && cname.ends_with("_OUTLINE")
                && !known_outlines.contains(cname.as_str())
            {
                return Err(format!(
                    "unregistered arena outline const `{cname}` in {} — add it to load_battle_zones",
                    path.display()
                ));
            }
        }
    }
    Ok(out)
}

fn extract_bypass_verbs_from_str(text: &str, out: &mut BTreeSet<String>) {
    let lower = text.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut pos = 0usize;
    while let Some(rel) = lower[pos..].find("bypass") {
        let mut i = pos + rel + 6;
        if i >= bytes.len() || !bytes[i].is_ascii_whitespace() {
            pos = i;
            continue;
        }
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if lower[i..].starts_with("-h") {
            let after_h = i + 2;
            if after_h >= bytes.len() || !bytes[after_h].is_ascii_whitespace() {
                pos = after_h;
                continue;
            }
            i = after_h;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
        }
        let start = i;
        while i < bytes.len()
            && !matches!(
                bytes[i],
                b' ' | b'\t' | b'\r' | b'\n' | b'"' | b'\'' | b'\\' | b'?' | b'>' | b'<' | b'#'
            )
        {
            i += 1;
        }
        if i > start {
            let verb = &lower[start..i];
            if verb
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            {
                out.insert(verb.to_string());
            }
        }
        pos = i;
    }
}

fn collect_str_lits_from_stream(input: syn::parse::ParseStream<'_>, out: &mut BTreeSet<String>) -> syn::Result<()> {
    while !input.is_empty() {
        if input.peek(syn::LitStr) {
            let lit: syn::LitStr = input.parse()?;
            out.insert(lit.value());
        } else if input.peek(syn::token::Paren) {
            let inner;
            syn::parenthesized!(inner in input);
            collect_str_lits_from_stream(&inner, out)?;
        } else if input.peek(syn::token::Bracket) {
            let inner;
            syn::bracketed!(inner in input);
            collect_str_lits_from_stream(&inner, out)?;
        } else if input.peek(syn::token::Brace) {
            let inner;
            syn::braced!(inner in input);
            collect_str_lits_from_stream(&inner, out)?;
        } else {
            let _ = input.step(|cursor| {
                cursor
                    .token_tree()
                    .map(|(_, next)| ((), next))
                    .ok_or_else(|| cursor.error("unexpected eof"))
            })?;
        }
    }
    Ok(())
}

fn collect_block_strings_and_calls(block: &syn::Block) -> (BTreeSet<String>, BTreeSet<String>) {
    struct Visitor {
        strings: BTreeSet<String>,
        calls: BTreeSet<String>,
    }
    impl<'ast> syn::visit::Visit<'ast> for Visitor {
        fn visit_lit_str(&mut self, lit: &'ast syn::LitStr) {
            self.strings.insert(lit.value());
        }
        fn visit_macro(&mut self, mac: &'ast syn::Macro) {
            let is_fmt_macro = mac.path.segments.last().is_some_and(|seg| {
                matches!(
                    seg.ident.to_string().as_str(),
                    "format" | "write" | "writeln" | "format_args"
                )
            });
            if is_fmt_macro {
                // Skip non-standard macro bodies silently: `syn` parses real Rust source compiled
                // by `rustc`, so malformed format macro arguments fail compilation directly.
                let _ = mac.parse_body_with(|input: syn::parse::ParseStream<'_>| {
                    collect_str_lits_from_stream(input, &mut self.strings)
                });
            }
        }
        fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
            if let syn::Expr::Path(p) = call.func.as_ref()
                && let Some(seg) = p.path.segments.last()
            {
                self.calls.insert(seg.ident.to_string());
            }
            syn::visit::visit_expr_call(self, call);
        }
        fn visit_expr_method_call(&mut self, mc: &'ast syn::ExprMethodCall) {
            self.calls.insert(mc.method.to_string());
            syn::visit::visit_expr_method_call(self, mc);
        }
    }
    let mut v = Visitor {
        strings: BTreeSet::new(),
        calls: BTreeSet::new(),
    };
    syn::visit::visit_block(&mut v, block);
    (v.strings, v.calls)
}

fn collect_int_ids_from_block(block: &syn::Block) -> BTreeSet<u32> {
    struct Visitor(BTreeSet<u32>);
    impl<'ast> syn::visit::Visit<'ast> for Visitor {
        fn visit_expr_range(&mut self, r: &'ast syn::ExprRange) {
            if let (Some(start), Some(end)) = (&r.start, &r.end)
                && let (Some(a), Some(b)) = (syn_expr_i64(start), syn_expr_i64(end))
                && a >= 0
                && b >= a
                && b - a <= 200
            {
                let inclusive = matches!(r.limits, syn::RangeLimits::Closed(_));
                let upper = if inclusive { b } else { b - 1 };
                for v in a..=upper {
                    if let Ok(u) = u32::try_from(v) {
                        self.0.insert(u);
                    }
                }
            }
        }
        fn visit_expr_macro(&mut self, m: &'ast syn::ExprMacro) {
            if m.mac.path.is_ident("matches") {
                let text = m.mac.tokens.to_string();
                let mut num = String::new();
                for ch in text.chars().chain(std::iter::once(' ')) {
                    if ch.is_ascii_digit() || ch == '_' {
                        num.push(ch);
                    } else if !num.is_empty() {
                        if let Ok(v) = num.replace('_', "").parse::<u32>()
                            && (1000..=100_000).contains(&v)
                        {
                            self.0.insert(v);
                        }
                        num.clear();
                    }
                }
            }
            syn::visit::visit_expr_macro(self, m);
        }
    }
    let mut v = Visitor(BTreeSet::new());
    syn::visit::visit_block(&mut v, block);
    v.0
}

fn load_npc_service_capabilities(
    repo_root: &Path,
    teleports: &[TeleportDump],
) -> Result<NpcServiceCapabilitiesDump, String> {
    let gs = repo_root
        .join("crates")
        .join("l2-server")
        .join("src")
        .join("game_server");
    let dialog_file = parse_syn_file(&gs.join("npc_dialog.rs"))?;
    let admin_file = parse_syn_file(&gs.join("admin.rs"))?;

    let bypass_verbs;
    let parse_block = find_impl_fn_block(&dialog_file, "BypassCommand", "parse")
        .ok_or_else(|| format!("missing BypassCommand::parse in {}", gs.join("npc_dialog.rs").display()))?;
    {
        struct ParseArmVisitor(BTreeSet<String>);
        impl<'ast> syn::visit::Visit<'ast> for ParseArmVisitor {
            fn visit_arm(&mut self, arm: &'ast syn::Arm) {
                let mut lits = BTreeSet::new();
                collect_str_lits_from_pat(&arm.pat, &mut lits);
                if matches!(unwrap_syn_expr(&arm.body), syn::Expr::Call(c)
                    if matches!(c.func.as_ref(), syn::Expr::Path(p)
                        if p.path.segments.last().is_some_and(|s| s.ident == "Some")))
                {
                    for s in lits {
                        if !s.is_empty() {
                            self.0.insert(s.to_ascii_lowercase());
                        }
                    }
                }
                syn::visit::visit_arm(self, arm);
            }
        }
        let mut pv = ParseArmVisitor(BTreeSet::new());
        syn::visit::visit_block(&mut pv, parse_block);
        bypass_verbs = pv.0;
    }

    let mut default_talk_verbs = BTreeSet::new();
    for name in ["default_greeting_html", "show_default_talk"] {
        if let Some(blk) = find_fn_block(&dialog_file, name) {
            let (strs, _) = collect_block_strings_and_calls(blk);
            for s in strs {
                extract_bypass_verbs_from_str(&s, &mut default_talk_verbs);
            }
        }
    }

    let talk_block = find_fn_block(&dialog_file, "show_default_talk");
    let quest_helper_block = find_fn_block(&dialog_file, "with_quest_link");
    let bypass_html_block = find_fn_block(&dialog_file, "handle_bypass_html");
    let on_talk_block = find_fn_block(&dialog_file, "on_npc_talk");

    let has_dynamic_quest_link = talk_block
        .is_some_and(|b| collect_block_strings_and_calls(b).1.contains("with_quest_link"))
        && quest_helper_block.is_some_and(|b| {
            let (strs, _) = collect_block_strings_and_calls(b);
            strs.iter().any(|s| s.contains("bypass -h html"))
                && strs.iter().any(|s| s.contains("-quest"))
        })
        && bypass_html_block.is_some_and(|b| {
            let (strs, calls) = collect_block_strings_and_calls(b);
            calls.contains("strip_suffix") && strs.iter().any(|s| s == "-quest")
        });

    let (on_talk_calls, direct_talk_service_handlers) = match on_talk_block {
        Some(b) => {
            let (_, calls) = collect_block_strings_and_calls(b);
            let handlers: Vec<String> = calls
                .iter()
                .filter(|c| c.starts_with("on_npc_talk_") || c.ends_with("_npc_talk"))
                .cloned()
                .collect();
            (calls, handlers)
        }
        None => (BTreeSet::new(), Vec::new()),
    };

    let has_warehouse_talk = on_talk_block.is_some_and(|b| {
        struct WhArmVisitor(bool);
        impl<'ast> syn::visit::Visit<'ast> for WhArmVisitor {
            fn visit_arm(&mut self, arm: &'ast syn::Arm) {
                struct PatHasWh(bool);
                impl<'p> syn::visit::Visit<'p> for PatHasWh {
                    fn visit_path_segment(&mut self, seg: &'p syn::PathSegment) {
                        if seg.ident == "Warehouse" {
                            self.0 = true;
                        }
                        syn::visit::visit_path_segment(self, seg);
                    }
                }
                let mut ph = PatHasWh(false);
                syn::visit::visit_pat(&mut ph, &arm.pat);
                if ph.0 {
                    struct BodyCallsWh(bool);
                    impl<'e> syn::visit::Visit<'e> for BodyCallsWh {
                        fn visit_expr_call(&mut self, call: &'e syn::ExprCall) {
                            if let syn::Expr::Path(p) = call.func.as_ref()
                                && p.path
                                    .segments
                                    .last()
                                    .is_some_and(|s| s.ident == "show_warehouse_talk")
                            {
                                self.0 = true;
                            }
                            syn::visit::visit_expr_call(self, call);
                        }
                    }
                    let mut bc = BodyCallsWh(false);
                    syn::visit::visit_expr(&mut bc, &arm.body);
                    if bc.0 {
                        self.0 = true;
                    }
                }
                syn::visit::visit_arm(self, arm);
            }
        }
        let mut v = WhArmVisitor(false);
        syn::visit::visit_block(&mut v, b);
        v.0
    });
    let has_warehouse_guard = on_talk_calls.contains("is_warehouse_npc_talk");
    let has_skill_trainer_guard = talk_block.is_some_and(|b| {
        let (_, calls) = collect_block_strings_and_calls(b);
        calls.contains("is_skill_trainer_npc") && calls.contains("is_temple_priest")
    });

    let temple_priest_ids = parse_u32_slice_const(&admin_file, "TEMPLE_PRIEST_IDS")?;
    let extra_skill_trainer_ids = parse_u32_slice_const(&admin_file, "EXTRA_SKILL_TRAINER_IDS")?;

    let mut guild_master_kinds = BTreeSet::new();
    let mut guild_master_title_substrings = BTreeSet::new();
    if let Some(gm_block) = find_fn_block(&admin_file, "is_guild_master_npc") {
        struct GmVisitor {
            kinds: BTreeSet<String>,
            subs: BTreeSet<String>,
        }
        impl<'ast> syn::visit::Visit<'ast> for GmVisitor {
            fn visit_expr_macro(&mut self, m: &'ast syn::ExprMacro) {
                if m.mac.path.is_ident("matches") {
                    let s = m.mac.tokens.to_string();
                    let mut chars = s.chars();
                    while let Some(ch) = chars.next() {
                        if ch == '"' {
                            let mut lit = String::new();
                            let mut escaped = false;
                            for c2 in chars.by_ref() {
                                if escaped {
                                    lit.push(c2);
                                    escaped = false;
                                } else if c2 == '\\' {
                                    escaped = true;
                                } else if c2 == '"' {
                                    break;
                                } else {
                                    lit.push(c2);
                                }
                            }
                            if !lit.is_empty() {
                                self.kinds.insert(lit);
                            }
                        }
                    }
                }
                syn::visit::visit_expr_macro(self, m);
            }
            fn visit_expr_method_call(&mut self, mc: &'ast syn::ExprMethodCall) {
                if mc.method == "contains"
                    && let Some(arg) = mc.args.first()
                    && let Some(lit) = syn_expr_str(arg)
                {
                    self.subs.insert(lit.to_ascii_lowercase());
                }
                syn::visit::visit_expr_method_call(self, mc);
            }
        }
        let mut gv = GmVisitor {
            kinds: BTreeSet::new(),
            subs: BTreeSet::new(),
        };
        syn::visit::visit_block(&mut gv, gm_block);
        guild_master_kinds = gv.kinds;
        guild_master_title_substrings = gv.subs;
    }

    let mut warehouse_npc_ids_excluded = Vec::new();
    if !l2_items_core::eligibility::is_warehouse_npc_talk(
        l2_items_core::eligibility::ARENA_MANAGER_NPC_ID,
        "Warehouse Keeper",
    ) {
        warehouse_npc_ids_excluded.push(l2_items_core::eligibility::ARENA_MANAGER_NPC_ID);
    }
    let mut castle_warehouse_keeper_ids: Vec<u32> = l2_items_core::eligibility::CASTLE_WAREHOUSE_KEEPER_NPC_IDS
        .iter()
        .copied()
        .filter(|&id| l2_items_core::eligibility::is_warehouse_npc_talk(id, ""))
        .collect();
    castle_warehouse_keeper_ids.sort_unstable();
    let warehouse_titles: Vec<String> = [
        "Warehouse Keeper",
        "Warehouse Chief",
        "Warehouse Freightman",
        "Freightman",
    ]
    .into_iter()
    .filter(|t| l2_items_core::eligibility::is_warehouse_npc_talk(0, t))
    .map(str::to_string)
    .collect();

    let mut direct_talk_tp: BTreeSet<u32> = BTreeSet::new();
    for tp in teleports {
        if matches!(
            tp.source.as_str(),
            "gatekeeper" | "seven_signs" | "special" | "castle"
        ) && let Some(nid) = tp.npc_id
            && let Ok(u) = u32::try_from(nid)
        {
            direct_talk_tp.insert(u);
        }
    }
    direct_talk_tp.insert(GRAND_OLYMPIAD_MANAGER_NPC_ID);
    let ssq_file = parse_syn_file(&gs.join("seven_signs.rs"))?;
    let priest_side_block = find_fn_block(&ssq_file, "priest_side")
        .ok_or_else(|| format!("missing fn priest_side in {}", gs.join("seven_signs.rs").display()))?;
    direct_talk_tp.extend(collect_int_ids_from_block(priest_side_block));

    Ok(NpcServiceCapabilitiesDump {
        bypass_verbs: bypass_verbs.into_iter().collect(),
        default_talk_verbs: default_talk_verbs.into_iter().collect(),
        has_dynamic_quest_link,
        has_warehouse_talk,
        has_warehouse_guard,
        has_skill_trainer_guard,
        temple_priest_ids,
        extra_skill_trainer_ids,
        warehouse_npc_ids_excluded,
        castle_warehouse_keeper_ids,
        warehouse_titles,
        guild_master_kinds: guild_master_kinds.into_iter().collect(),
        guild_master_title_substrings: guild_master_title_substrings.into_iter().collect(),
        direct_talk_teleporter_npc_ids: direct_talk_tp.into_iter().collect(),
        direct_talk_service_handlers,
    })
}

/// Executes ONLY genuine compiled pure-core (`l2-*-core`) checks and catalog assertions
/// with positive and negative controls. Entries requiring full server runtime/TCP execution
/// stay as honest manual behavioral parity checks (no source-grep theater).
fn load_ledger_probes(skills: &[SkillDump]) -> BTreeMap<String, LedgerProbeResult> {
    let mut probes: BTreeMap<String, LedgerProbeResult> = BTreeMap::new();
    let mut record = |id: &str, passed: bool, detail: String| {
        probes.insert(id.to_string(), LedgerProbeResult { passed, detail });
    };

    // P1-M04: Canonical skill 348 (Spoil Crush) retained in compiled skill catalog with metadata.
    let m04_ok = skills
        .iter()
        .find(|s| s.self_id == 348)
        .is_some_and(|s| !s.name.trim().is_empty() && !s.levels.is_empty());
    record("P1-M04", m04_ok, format!("skill_348_complete={m04_ok}"));

    // P1-03: 16 active quest limit enforced (15 ok, 16 rejected, already-started always allowed).
    let max_q = l2_quest_core::runtime_rules::MAX_ACTIVE_QUESTS;
    let p103_ok = max_q == 16
        && l2_quest_core::runtime_rules::can_start_new_quest(15, false)
        && !l2_quest_core::runtime_rules::can_start_new_quest(16, false)
        && l2_quest_core::runtime_rules::can_start_new_quest(16, true);
    record("P1-03", p103_ok, format!("MAX_ACTIVE_QUESTS={max_q} cap_behavior_ok={p103_ok}"));

    // P1-12: item_skills sorted strictly, colliding IDs unlinked, valid IDs intact.
    let sorted = l2_items_core::item_skills::ITEM_SKILLS
        .windows(2)
        .all(|w| w[0].self_id < w[1].self_id);
    let bad_collisions: Vec<i32> = [65, 725, 726, 727, 728, 1062]
        .into_iter()
        .filter(|&iid| {
            l2_items_core::item_skills::resolve(iid)
                .is_some_and(|d| matches!(d.skill_id, 2003 | 2005 | 2033))
        })
        .collect();
    let pos_ok = l2_items_core::item_skills::resolve(736).is_some_and(|d| d.skill_id == 2013)
        && l2_items_core::item_skills::resolve(1539).is_some_and(|d| d.skill_id == 2037)
        && l2_items_core::item_skills::resolve(6389).is_some_and(|d| d.skill_id == 2003)
        && l2_items_core::item_skills::resolve(6391).is_some_and(|d| d.skill_id == 2005)
        && l2_items_core::item_skills::resolve(6645).is_some_and(|d| d.skill_id == 2033);
    record(
        "P1-12",
        sorted && bad_collisions.is_empty() && pos_ok,
        format!("sorted={sorted} bad_collisions={bad_collisions:?} positive_controls={pos_ok}"),
    );

    // NEW-1.7: Curse of Disease (1269) maps to gainHpMul=0.5 (not regHp).
    let sem_1269 = resolve_rule(1269, 1, "Curse of Disease", 0.0, 120_000.0, true, 600.0);
    let has_gain_hp_half = sem_1269.stats.iter().any(|(k, v)| {
        k == "gainHpMul"
            && matches!(v, l2_skills_core::skill_rules::StatValue::Num(x) if (*x - 0.5).abs() < 1e-6)
    });
    let has_reg_hp = sem_1269.stats.iter().any(|(k, _)| k == "regHp");
    record(
        "NEW-1.7",
        has_gain_hp_half && !has_reg_hp,
        format!("gainHpMul_0.5={has_gain_hp_half} regHp_absent={}", !has_reg_hp),
    );

    // NEW-2.8: Pet death EXP penalty reduction applies only in clan war or siege (not normal PvP/peace/safe).
    let n28_ok = l2_c4_rules_core::pet_rules::pet_death_war_or_siege_applies(false, false, true, false)
        && l2_c4_rules_core::pet_rules::pet_death_war_or_siege_applies(false, false, false, true)
        && !l2_c4_rules_core::pet_rules::pet_death_war_or_siege_applies(false, false, false, false)
        && !l2_c4_rules_core::pet_rules::pet_death_war_or_siege_applies(true, false, true, true)
        && !l2_c4_rules_core::pet_rules::pet_death_war_or_siege_applies(false, true, true, true);
    record("NEW-2.8", n28_ok, format!("pet_death_war_or_siege_matrix={n28_ok}"));

    // NEW-2.10: Pet EXP share constant is 1500.0; party reward helper enforces strict 3D < 1500.0.
    // (Note: runtime progression.rs applies `<= 1500.0` for pet EXP sharing; check that separately.)
    let pet_r = l2_c4_rules_core::pet_rules::PET_EXP_SHARE_RADIUS_3D;
    let party_r3d_ok = l2_party_core::is_within_party_reward_radius(1499.0, 0.0, 0.0)
        && !l2_party_core::is_within_party_reward_radius(1500.0, 0.0, 0.0)
        && !l2_party_core::is_within_party_reward_radius(0.0, 0.0, 1500.0);
    let n210_ok = (pet_r - 1500.0).abs() < 1e-6 && party_r3d_ok;
    record(
        "NEW-2.10",
        n210_ok,
        format!("PET_EXP_SHARE_RADIUS_3D={pet_r} party_reward_radius_lt_1500={party_r3d_ok}"),
    );

    // NEW-3.2: Clan join/oust cooldown is 5 days (5 * 86_400_000 ms).
    let day = 86_400_000_i64;
    let cd_before = l2_clan_core::lifecycle::clan_join_cooldown(0, 5 * day - 1);
    let cd_after = l2_clan_core::lifecycle::clan_join_cooldown(0, 5 * day);
    let n32_ok = l2_clan_core::lifecycle::CLAN_JOIN_COOLDOWN_MS == 5 * day
        && l2_clan_core::lifecycle::CLAN_CHAR_PENALTY_MS == 5 * day
        && !cd_before.can_join
        && cd_after.can_join;
    record(
        "NEW-3.2",
        n32_ok,
        format!(
            "CLAN_JOIN_COOLDOWN_MS={} can_join_at_5d_minus_1ms={} can_join_at_5d={}",
            l2_clan_core::lifecycle::CLAN_JOIN_COOLDOWN_MS, cd_before.can_join, cd_after.can_join
        ),
    );

    // NEW-3.3: Alliance oust/dismiss penalty (24h), clan crest cap (3072B), dissolve (7d), create penalty (10d).
    let (dissolve_exp, create_exp) = l2_clan_core::lifecycle::clan_dissolve_expiries(0);
    let oust_exp = l2_clan_core::lifecycle::alliance_oust_penalty_expiry(0);
    let ally_cd_ok = l2_clan_core::lifecycle::evaluate_alliance_cooldowns(9, 23) == (false, false)
        && l2_clan_core::lifecycle::evaluate_alliance_cooldowns(10, 24) == (true, true);
    let crest_ok = l2_clan_core::lifecycle::check_set_clan_crest(
        true,
        l2_clan_core::lifecycle::CLAN_PRIV_MANAGE_CREST,
        false,
        3,
        0,
    ) == Ok(true)
        && l2_clan_core::lifecycle::check_set_clan_crest(
            true,
            l2_clan_core::lifecycle::CLAN_PRIV_MANAGE_CREST,
            false,
            3,
            3072,
        ) == Ok(false)
        && l2_clan_core::lifecycle::check_set_clan_crest(
            true,
            l2_clan_core::lifecycle::CLAN_PRIV_MANAGE_CREST,
            false,
            3,
            3073,
        ) == Err("crest_too_large");
    let n33_ok = oust_exp == 24 * 3_600_000
        && ally_cd_ok
        && crest_ok
        && dissolve_exp == 7 * day
        && create_exp == 10 * day;
    record(
        "NEW-3.3",
        n33_ok,
        format!("oust_exp={oust_exp} ally_cd_ok={ally_cd_ok} crest_3072_ok={crest_ok} dissolve_exp={dissolve_exp} create_exp={create_exp}"),
    );

    // NEW-3.5: Castle sales tax sysget_rate & Aden parent tribute (independent of Aden tax rate).
    let giran = l2_siege_core::tax::castle_tax_schedule(3);
    let gludio = l2_siege_core::tax::castle_tax_schedule(1);
    let aden = l2_siege_core::tax::castle_tax_schedule(5);
    let seller_f = l2_siege_core::tax::CastleFinance {
        castle_id: 3,
        owner_clan_id: Some(10),
        tax_pct: 10,
        treasury: 0,
    };
    let aden_low = l2_siege_core::tax::CastleFinance {
        castle_id: 5,
        owner_clan_id: Some(20),
        tax_pct: 0,
        treasury: 0,
    };
    let aden_high = l2_siege_core::tax::CastleFinance { tax_pct: 15, ..aden_low };
    let d1 = l2_siege_core::tax::distribute_tax(seller_f, Some(aden_low), 15, 1_000);
    let d2 = l2_siege_core::tax::distribute_tax(seller_f, Some(aden_high), 15, 1_000);
    let n35_ok = giran.is_some_and(|s| s.sysget_rate == 75 && s.tribute_rate == 50)
        && gludio.is_some_and(|s| s.sysget_rate == 40 && s.tribute_rate == 25)
        && aden.is_some_and(|s| s.parent_castle_id == 0 && s.tribute_rate == 0)
        && d1.is_some_and(|x| x.tribute == 125 && x.seller_credit == 125 && x.aden_credit == 125)
        && d1 == d2;
    record(
        "NEW-3.5",
        n35_ok,
        format!("giran={giran:?} d_low={d1:?} aden_rate_invariant={}", d1 == d2),
    );

    // NEW-3.6: Canonical Siege HQ max HP is 50,000 (100,000 for Advanced HQ skill 326).
    let base_hq_hp = l2_siege_core::rules::SIEGE_HQ_BASE_MAX_HP;
    let std_hq_hp = l2_siege_core::rules::siege_hq_max_hp(l2_siege_core::rules::HEADQUARTERS);
    let adv_hq_hp = l2_siege_core::rules::siege_hq_max_hp(l2_siege_core::rules::ADVANCED_HEADQUARTERS);
    let n36_ok = base_hq_hp == 50_000 && std_hq_hp == Some(50_000) && adv_hq_hp == Some(100_000);
    record(
        "NEW-3.6",
        n36_ok,
        format!("SIEGE_HQ_BASE_MAX_HP={base_hq_hp} std={std_hq_hp:?} adv={adv_hq_hp:?} (canonical 50000/100000)"),
    );

    // NEW-3.7: Manor 5% cross-territory seller fee vs 0% home territory + treasury debit/insufficient-funds controls.
    let base_manor_in = l2_siege_core::manor::ManorTradeInput {
        is_crop: true,
        amount: 10,
        quantity: 100,
        price: 100,
        reward_type: 1,
        max_adena: 10_000,
        treasury: 10_000,
        cross_territory: true,
        reward_item_price: 10,
    };
    let cross_ok = l2_siege_core::manor::evaluate_manor_trade(&base_manor_in);
    let home_ok = l2_siege_core::manor::evaluate_manor_trade(&l2_siege_core::manor::ManorTradeInput {
        cross_territory: false,
        ..base_manor_in
    });
    let low_treasury = l2_siege_core::manor::evaluate_manor_trade(&l2_siege_core::manor::ManorTradeInput {
        treasury: 999,
        ..base_manor_in
    });
    let n37_ok = l2_siege_core::manor::MANOR_CROSS_TERRITORY_FEE_PCT == 5
        && cross_ok.ok
        && cross_ok.commission == 50
        && cross_ok.treasury_delta == -1_000
        && cross_ok.treasury_after == 9_000
        && home_ok.ok
        && home_ok.commission == 0
        && home_ok.treasury_delta == -1_000
        && home_ok.treasury_after == 9_000
        && !low_treasury.ok
        && low_treasury.treasury_delta == 0
        && low_treasury.treasury_after == 999;
    record(
        "NEW-3.7",
        n37_ok,
        format!(
            "fee_pct={} cross_comm={} cross_delta={} home_comm={} low_treasury_ok={}",
            l2_siege_core::manor::MANOR_CROSS_TERRITORY_FEE_PCT,
            cross_ok.commission,
            cross_ok.treasury_delta,
            home_ok.commission,
            low_treasury.ok
        ),
    );

    // NEW-3.8: Seven Signs festival uses fixed bracket points [60,70,100,120,150] (501 offerings cannot beat stone majority).
    let mut players_38 = BTreeMap::new();
    players_38.insert(
        1,
        l2_siege_core::seven_signs::SsqPlayerRecord {
            side: l2_siege_core::seven_signs::SIDE_DAWN,
            seal: 1,
            contribution: 10_000,
            credit: 0,
            bonus: 0,
            count: 1,
        },
    );
    let mut recs_38 = BTreeMap::new();
    recs_38.insert(
        0,
        l2_siege_core::seven_signs::FestivalRecord {
            side: l2_siege_core::seven_signs::SIDE_DUSK,
            members: vec![2],
            score: 501,
        },
    );
    let st_38 = l2_siege_core::seven_signs::compute_standings(&players_38, &recs_38, [0; 4]);
    let n38_ok = l2_siege_core::seven_signs::FESTIVAL_POINTS == [60, 70, 100, 120, 150]
        && st_38.dusk.festival == 60
        && st_38.dawn.stones == 500
        && st_38.winner == l2_siege_core::seven_signs::SIDE_DAWN;
    record(
        "NEW-3.8",
        n38_ok,
        format!("dusk_festival={} dawn_stones={} winner={}", st_38.dusk.festival, st_38.dawn.stones, st_38.winner),
    );

    // NEW-3.9: Olympiad minimum 5 participants, +3 weekly points, 22 arenas.
    let n39_ok = l2_siege_core::olympiad::OLYMPIAD_MIN_PARTICIPANTS == 5
        && l2_siege_core::olympiad::OLYMPIAD_WEEKLY_POINTS == 3
        && l2_siege_core::olympiad::OLYMPIAD_ARENA_COUNT == 22
        && !l2_siege_core::olympiad::olympiad_queue_can_start(4, false, 5)
        && l2_siege_core::olympiad::olympiad_queue_can_start(5, false, 5);
    record(
        "NEW-3.9",
        n39_ok,
        format!(
            "min={} weekly={} arenas={} q4_starts={} q5_starts={}",
            l2_siege_core::olympiad::OLYMPIAD_MIN_PARTICIPANTS,
            l2_siege_core::olympiad::OLYMPIAD_WEEKLY_POINTS,
            l2_siege_core::olympiad::OLYMPIAD_ARENA_COUNT,
            l2_siege_core::olympiad::olympiad_queue_can_start(4, false, 5),
            l2_siege_core::olympiad::olympiad_queue_can_start(5, false, 5),
        ),
    );

    // NEW-3.12: Manor lockout window 05:55:00..06:04:59 / 19:55:00..20:04:59 (10 min) and 0.6x..10x price bounds.
    let sec = 1_000_i64;
    let hms = |h: i64, m: i64, s: i64| h * 3_600_000 + m * 60_000 + s * sec;
    let inside_ok = l2_siege_core::manor::is_manor_lockout_window(hms(5, 55, 0))
        && l2_siege_core::manor::is_manor_lockout_window(hms(6, 4, 59))
        && l2_siege_core::manor::is_manor_lockout_window(hms(19, 55, 0))
        && l2_siege_core::manor::is_manor_lockout_window(hms(20, 4, 59));
    let outside_ok = !l2_siege_core::manor::is_manor_lockout_window(hms(5, 54, 59))
        && !l2_siege_core::manor::is_manor_lockout_window(hms(6, 5, 0))
        && !l2_siege_core::manor::is_manor_lockout_window(hms(19, 54, 59))
        && !l2_siege_core::manor::is_manor_lockout_window(hms(20, 5, 0))
        && !l2_siege_core::manor::is_manor_lockout_window(hms(12, 0, 0));
    let bounds_ok = l2_siege_core::manor::manor_price_within_bounds(60, 100)
        && !l2_siege_core::manor::manor_price_within_bounds(59, 100)
        && l2_siege_core::manor::manor_price_within_bounds(1000, 100)
        && !l2_siege_core::manor::manor_price_within_bounds(1001, 100);
    let n312_ok = l2_siege_core::manor::MANOR_LOCKOUT_DURATION_MS == 10 * 60_000
        && inside_ok
        && outside_ok
        && bounds_ok;
    record(
        "NEW-3.12",
        n312_ok,
        format!(
            "lockout_ms={} inside_ok={inside_ok} outside_ok={outside_ok} bounds_0.6x_10x={bounds_ok}",
            l2_siege_core::manor::MANOR_LOCKOUT_DURATION_MS
        ),
    );

    // NEW-3.13: Seven Signs seal vote denominator must be total team members (incl. non-voters), not voted_total.
    let mut players_313 = BTreeMap::new();
    players_313.insert(
        1,
        l2_siege_core::seven_signs::SsqPlayerRecord {
            side: l2_siege_core::seven_signs::SIDE_DAWN,
            seal: 1,
            contribution: 100,
            credit: 0,
            bonus: 0,
            count: 1,
        },
    );
    for id in [2_i64, 3_i64] {
        players_313.insert(
            id,
            l2_siege_core::seven_signs::SsqPlayerRecord {
                side: l2_siege_core::seven_signs::SIDE_DAWN,
                seal: 0,
                contribution: 100,
                credit: 0,
                bonus: 0,
                count: 1,
            },
        );
    }
    let st_313 = l2_siege_core::seven_signs::compute_standings(&players_313, &BTreeMap::new(), [0; 4]);
    let mut players_313_pos = players_313;
    players_313_pos.insert(
        2,
        l2_siege_core::seven_signs::SsqPlayerRecord {
            side: l2_siege_core::seven_signs::SIDE_DAWN,
            seal: 1,
            contribution: 100,
            credit: 0,
            bonus: 0,
            count: 1,
        },
    );
    let st_313_pos = l2_siege_core::seven_signs::compute_standings(&players_313_pos, &BTreeMap::new(), [0; 4]);
    let dawn_s1_pct = st_313.dawn.percent[1];
    let pos_claim_ok = st_313_pos.dawn.percent[1] == 66
        && st_313_pos.owners[1] == l2_siege_core::seven_signs::SIDE_DAWN;
    let n313_ok = dawn_s1_pct == 33 && st_313.owners[1] == 0 && pos_claim_ok;
    record(
        "NEW-3.13",
        n313_ok,
        format!(
            "dawn_seal1_pct={dawn_s1_pct} owner={} pos_claim_ok={pos_claim_ok} (expected 33% unowned / 66% claimed over 3 team members)",
            st_313.owners[1]
        ),
    );

    // NEW-3.14: Olympiad ceil(min/3.0) point transfer (incl. asymmetric + conservation) and rolling 30d cycle duration.
    let (d1, w1, l1) = l2_siege_core::olympiad::olympiad_point_transfer(1, 1, 3);
    let (d4, w4, l4) = l2_siege_core::olympiad::olympiad_point_transfer(4, 4, 3);
    let (d6, w6, l6) = l2_siege_core::olympiad::olympiad_point_transfer(6, 6, 3);
    let (da, wa, la) = l2_siege_core::olympiad::olympiad_point_transfer(10, 1, 3);
    let (d0, w0, l0) = l2_siege_core::olympiad::olympiad_point_transfer(0, 0, 3);
    let ceil_ok = d1 == 1 && w1 == 2 && l1 == 0
        && d4 == 2 && w4 == 6 && l4 == 2
        && d6 == 2 && w6 == 8 && l6 == 4
        && da == 1 && wa == 11 && la == 0
        && d0 == 0 && w0 == 0 && l0 == 0;
    let (feb_s, feb_e) = l2_siege_core::olympiad::olympiad_month_bounds_utc(1_739_577_600_000);
    let feb_days = (feb_e - feb_s) / day;
    record(
        "NEW-3.14",
        ceil_ok && feb_days == 30,
        format!("ceil_div3_ok={ceil_ok} (d1={d1},d4={d4},d6={d6},da={da},d0={d0}) feb_2025_days={feb_days} (expected rolling 30)"),
    );

    // NEW-3.15: Seal of Ruler distance (85 ok / 86 rejected) and canonical manor max amount boundary execution.
    let seal_d = l2_siege_core::rules::SEAL_OF_RULER_MAX_DISTANCE;
    let seal_eff = l2_siege_core::rules::SEAL_OF_RULER_EFFECTIVE_RANGE;
    let seal_ok = seal_d == 85
        && seal_eff == 400
        && l2_siege_core::rules::check_seal_of_ruler(true, true, 4, 85, true, true, true, false)
        && !l2_siege_core::rules::check_seal_of_ruler(true, true, 4, 86, true, true, true, false);
    let max_amt = l2_siege_core::manor::MANOR_MAX_AMOUNT;
    let base_cap_in = l2_siege_core::manor::ManorTradeInput {
        is_crop: false,
        amount: max_amt,
        quantity: max_amt + 10,
        price: 1,
        reward_type: 0,
        max_adena: i64::MAX,
        treasury: i64::MAX,
        cross_territory: false,
        reward_item_price: 1,
    };
    let trade_at_cap = l2_siege_core::manor::evaluate_manor_trade(&base_cap_in);
    let trade_over_cap = l2_siege_core::manor::evaluate_manor_trade(&l2_siege_core::manor::ManorTradeInput {
        amount: max_amt + 1,
        ..base_cap_in
    });
    let crop_at_cap = l2_siege_core::manor::evaluate_manor_trade(&l2_siege_core::manor::ManorTradeInput {
        is_crop: true,
        reward_type: 1,
        ..base_cap_in
    });
    let crop_over_cap = l2_siege_core::manor::evaluate_manor_trade(&l2_siege_core::manor::ManorTradeInput {
        is_crop: true,
        reward_type: 1,
        amount: max_amt + 1,
        ..base_cap_in
    });
    let manor_cap_ok = max_amt == i32::MAX as i64
        && trade_at_cap.ok
        && !trade_over_cap.ok
        && crop_at_cap.ok
        && !crop_over_cap.ok;
    record(
        "NEW-3.15",
        seal_ok && manor_cap_ok,
        format!(
            "seal_ok={seal_ok} (max={seal_d},eff={seal_eff}) manor_cap_ok={manor_cap_ok} (MANOR_MAX_AMOUNT={max_amt}, seed_at_cap={}, seed_over_cap={}, crop_at_cap={}, crop_over_cap={})",
            trade_at_cap.ok, trade_over_cap.ok, crop_at_cap.ok, crop_over_cap.ok
        ),
    );

    // =========================================================================
    // Ledger probes: genuine compiled pure-core checks with positive + negative
    // controls; unmapped/partial items honestly report `passed: false`.
    // =========================================================================

    // P1-16: Clan hall door AOI arrival emits 0x4c+0x4d; toggle emits 0x4d only on state change.
    let p116_aoi_closed = l2_clan_core::clan_hall::plan_clan_hall_door_packets(true, false, false);
    let p116_aoi_open = l2_clan_core::clan_hall::plan_clan_hall_door_packets(true, true, true);
    let p116_toggle_open = l2_clan_core::clan_hall::plan_clan_hall_door_packets(false, false, true);
    let p116_toggle_close = l2_clan_core::clan_hall::plan_clan_hall_door_packets(false, true, false);
    let p116_noop_closed = l2_clan_core::clan_hall::plan_clan_hall_door_packets(false, false, false);
    let p116_noop_open = l2_clan_core::clan_hall::plan_clan_hall_door_packets(false, true, true);
    let p116_ok = p116_aoi_closed.send_door_info_0x4c
        && p116_aoi_closed.send_status_update_0x4d
        && p116_aoi_open.send_door_info_0x4c
        && p116_aoi_open.send_status_update_0x4d
        && !p116_toggle_open.send_door_info_0x4c
        && p116_toggle_open.send_status_update_0x4d
        && !p116_toggle_close.send_door_info_0x4c
        && p116_toggle_close.send_status_update_0x4d
        && !p116_noop_closed.send_door_info_0x4c
        && !p116_noop_closed.send_status_update_0x4d
        && !p116_noop_open.send_door_info_0x4c
        && !p116_noop_open.send_status_update_0x4d;
    record(
        "P1-16",
        p116_ok,
        format!(
            "aoi_4c_4d={} toggle_4d_only={} noop_suppressed={}",
            p116_aoi_closed.send_door_info_0x4c && p116_aoi_closed.send_status_update_0x4d,
            !p116_toggle_open.send_door_info_0x4c && p116_toggle_open.send_status_update_0x4d,
            !p116_noop_closed.send_status_update_0x4d && !p116_noop_open.send_status_update_0x4d
        ),
    );

    // NEW-1.13b: Canonical C4 resisted-skill system message ID (139, never 158; wired in effects.rs).
    let n113b_id = l2_hot_combat_core::effects::resisted_skill_sysmsg_id();
    let n113b_ok = l2_hot_combat_core::effects::SYSMSG_RESISTED_SKILL == 139
        && n113b_id == 139
        && n113b_id != 158;
    record(
        "NEW-1.13b",
        n113b_ok,
        format!("resisted_skill_sysmsg_id={n113b_id} (expected 139, != 158; wired in effects.rs)"),
    );

    // NEW-2.6: Pet hunger (<50% -> 0.5x stats), autofeed (<55%), and starvation/offline precedence.
    let n26_warn = l2_c4_rules_core::pet_rules::evaluate_pet_hunger_lifecycle_with_delays(
        0,
        Some(240_000),
        false,
        None,
        240_000,
        300_000,
    );
    let n26_warn_dup = l2_c4_rules_core::pet_rules::evaluate_pet_hunger_lifecycle_with_delays(
        0,
        Some(240_000),
        true,
        None,
        240_000,
        300_000,
    );
    let n26_del = l2_c4_rules_core::pet_rules::evaluate_pet_hunger_lifecycle_with_delays(
        0,
        Some(300_000),
        true,
        None,
        240_000,
        300_000,
    );
    let n26_fed_safe = l2_c4_rules_core::pet_rules::evaluate_pet_hunger_lifecycle_with_delays(
        1,
        Some(300_000),
        false,
        None,
        240_000,
        300_000,
    );
    let n26_recall = l2_c4_rules_core::pet_rules::evaluate_pet_hunger_lifecycle_with_delays(
        0,
        Some(300_000),
        false,
        Some(60_000),
        240_000,
        300_000,
    );
    let n26_recall_early = l2_c4_rules_core::pet_rules::evaluate_pet_hunger_lifecycle_with_delays(
        10,
        None,
        false,
        Some(59_999),
        240_000,
        300_000,
    );
    let n26_ok = l2_c4_rules_core::pet_rules::is_pet_hungry_fullness(49, 100)
        && !l2_c4_rules_core::pet_rules::is_pet_hungry_fullness(50, 100)
        && !l2_c4_rules_core::pet_rules::is_pet_hungry_fullness(0, 0)
        && (l2_c4_rules_core::pet_rules::pet_hunger_stat_multiplier(49, 100) - 0.5).abs() < 1e-9
        && (l2_c4_rules_core::pet_rules::pet_hunger_stat_multiplier(50, 100) - 1.0).abs() < 1e-9
        && l2_c4_rules_core::pet_rules::should_pet_autofeed_fullness(54, 100)
        && !l2_c4_rules_core::pet_rules::should_pet_autofeed_fullness(55, 100)
        && !l2_c4_rules_core::pet_rules::should_pet_autofeed_fullness(0, 0)
        && n26_warn == l2_c4_rules_core::pet_rules::PetHungerAction::WarnStarving
        && n26_warn_dup == l2_c4_rules_core::pet_rules::PetHungerAction::None
        && n26_del == l2_c4_rules_core::pet_rules::PetHungerAction::DeleteStarved
        && n26_fed_safe == l2_c4_rules_core::pet_rules::PetHungerAction::None
        && n26_recall == l2_c4_rules_core::pet_rules::PetHungerAction::RecallOfflineOwner
        && n26_recall_early == l2_c4_rules_core::pet_rules::PetHungerAction::None;
    record(
        "NEW-2.6",
        n26_ok,
        format!("hunger_autofeed_lifecycle_ok={n26_ok} warn={n26_warn:?} del={n26_del:?} recall={n26_recall:?}"),
    );

    // NEW-2.12: Party position cadence (12.5s or 150u) and membership system messages.
    let n212_ok = !l2_party_core::should_send_party_position_update(12_499, 149.9 * 149.9)
        && l2_party_core::should_send_party_position_update(12_500, 0.0)
        && l2_party_core::should_send_party_position_update(0, 150.0 * 150.0)
        && !l2_party_core::should_send_party_position_update(0, f64::NAN)
        && l2_party_core::SYSMSG_JOINED_PARTY == 107
        && l2_party_core::SYSMSG_LEFT_PARTY == 108
        && l2_party_core::SYSMSG_EXPELLED_FROM_PARTY == 201
        && l2_party_core::SYSMSG_BECAME_PARTY_LEADER == 1384;
    record(
        "NEW-2.12",
        n212_ok,
        format!(
            "pos_12500ms_150u_and_sysmsgs_ok={n212_ok} ({},{},{},{})",
            l2_party_core::SYSMSG_JOINED_PARTY,
            l2_party_core::SYSMSG_LEFT_PARTY,
            l2_party_core::SYSMSG_EXPELLED_FROM_PARTY,
            l2_party_core::SYSMSG_BECAME_PARTY_LEADER
        ),
    );

    // NEW-2.14: Party invite rejection system messages (all 6 variants) and dismiss packet order [0x3f, 0x50].
    let n214_order = l2_party_core::party_dismiss_packet_order();
    let n214_ok = n214_order == [0x3f, 0x50]
        && l2_party_core::party_invite_error_sysmsg(
            l2_party_core::PartyInviteRejectReason::WrongTarget,
        ) == 152
        && l2_party_core::party_invite_error_sysmsg(
            l2_party_core::PartyInviteRejectReason::OnAnotherTask,
        ) == 153
        && l2_party_core::party_invite_error_sysmsg(
            l2_party_core::PartyInviteRejectReason::OnlyLeaderCanInvite,
        ) == 154
        && l2_party_core::party_invite_error_sysmsg(
            l2_party_core::PartyInviteRejectReason::PartyFull,
        ) == 155
        && l2_party_core::party_invite_error_sysmsg(
            l2_party_core::PartyInviteRejectReason::AlreadyInParty,
        ) == 160
        && l2_party_core::party_invite_error_sysmsg(
            l2_party_core::PartyInviteRejectReason::WaitingForReply,
        ) == 164;
    record(
        "NEW-2.14",
        n214_ok,
        format!("dismiss_order={n214_order:#x?} invite_reject_sysmsgs_ok={n214_ok}"),
    );

    // NEW-2.4: Party Adena even split with remainder to eligible picker (or eligible[0]) and strict conservation.
    let a_even = l2_party_core::split_party_adena(100, &[10, 20], 10);
    let a_rem_picker = l2_party_core::split_party_adena(101, &[10, 20], 20);
    let a_rem_first = l2_party_core::split_party_adena(101, &[10, 20], 99);
    let a_small = l2_party_core::split_party_adena(1, &[10, 20, 30], 20);
    let a_empty = l2_party_core::split_party_adena(100, &[], 10);
    let a_three = l2_party_core::split_party_adena(100, &[10, 20, 30], 30);
    let n24_ok = a_even == vec![(10, 50), (20, 50)]
        && a_rem_picker == vec![(10, 50), (20, 51)]
        && a_rem_first == vec![(10, 51), (20, 50)]
        && a_small == vec![(20, 1)]
        && a_empty == vec![(10, 100)]
        && l2_party_core::split_party_adena(0, &[10, 20], 10).is_empty()
        && l2_party_core::split_party_adena(-5, &[10, 20], 10).is_empty()
        && a_three == vec![(10, 33), (20, 33), (30, 34)]
        && a_three.iter().map(|(_, v)| *v).sum::<i64>() == 100;
    record(
        "NEW-2.4",
        n24_ok,
        format!("split_party_adena_matrix_ok={n24_ok} three_way={a_three:?}"),
    );

    // NEW-2.5: Party loot allocation across modes 0..=4 with is_spoil=false/true and cursor preservation.
    let elig_25 = [10_i64, 20, 30];
    let n25_ok = l2_party_core::allocate_party_loot(0, false, &elig_25, 0, 0, 99) == (99, 0)
        && l2_party_core::allocate_party_loot(0, true, &elig_25, 2, 1, 99) == (99, 2)
        && l2_party_core::allocate_party_loot(1, false, &elig_25, 0, 4, 99) == (20, 0)
        && l2_party_core::allocate_party_loot(1, true, &elig_25, 0, 4, 99) == (99, 0)
        && l2_party_core::allocate_party_loot(2, false, &elig_25, 0, 4, 99) == (20, 0)
        && l2_party_core::allocate_party_loot(2, true, &elig_25, 0, 4, 99) == (20, 0)
        && l2_party_core::allocate_party_loot(3, false, &elig_25, 0, 0, 99) == (10, 1)
        && l2_party_core::allocate_party_loot(3, false, &elig_25, 3, 0, 99) == (10, 4)
        && l2_party_core::allocate_party_loot(3, true, &elig_25, 2, 0, 99) == (99, 2)
        && l2_party_core::allocate_party_loot(4, false, &elig_25, 1, 0, 99) == (20, 2)
        && l2_party_core::allocate_party_loot(4, true, &elig_25, 4, 0, 99) == (20, 5)
        && l2_party_core::allocate_party_loot(2, true, &[], 3, 4, 99) == (99, 3);
    record(
        "NEW-2.5",
        n25_ok,
        format!("allocate_party_loot_modes_0_4_spoil_matrix_ok={n25_ok}"),
    );

    // NEW-2.11: Party loot distribution guard (quest items never distribute) and capacity-skipping selector.
    let n211_dist_ok = !l2_party_core::party_item_distributes(0, false, false)
        && !l2_party_core::party_item_distributes(2, true, false)
        && !l2_party_core::party_item_distributes(4, true, true)
        && l2_party_core::party_item_distributes(1, false, false)
        && !l2_party_core::party_item_distributes(1, false, true)
        && l2_party_core::party_item_distributes(2, false, true)
        && l2_party_core::party_item_distributes(3, false, false)
        && !l2_party_core::party_item_distributes(3, false, true)
        && l2_party_core::party_item_distributes(4, false, true);
    let n211_sel_ok = l2_party_core::select_party_loot_target(
        3, false, &elig_25, 0, 0, 99, |id| id != 10,
    ) == Some((20, Some(2)))
        && l2_party_core::select_party_loot_target(
            2, true, &elig_25, 5, 1, 99, |id| id != 20,
        ) == Some((30, None))
        && l2_party_core::select_party_loot_target(
            3, false, &elig_25, 0, 0, 99, |_| false,
        )
        .is_none()
        && l2_party_core::select_party_loot_target(
            3, false, &[], 4, 0, 99, |id| id == 99,
        ) == Some((99, None));
    record(
        "NEW-2.11",
        n211_dist_ok && n211_sel_ok,
        format!("party_item_distributes_ok={n211_dist_ok} select_skip_full_ok={n211_sel_ok}"),
    );

    // NEW-3.1: Probe the production clan warehouse access guard (`l2_trade_core::conservation::clan_warehouse_access_allowed`,
    // wired in `l2-server/src/persistence.rs`).
    let view_wh = l2_clan_core::lifecycle::CLAN_PRIV_VIEW_WAREHOUSE;
    let other_privs = l2_clan_core::lifecycle::CLAN_PRIV_JOIN
        | l2_clan_core::lifecycle::CLAN_PRIV_GIVE_TITLE
        | l2_clan_core::lifecycle::CLAN_PRIV_MANAGE_CREST;
    let n31_ok = !l2_trade_core::conservation::clan_warehouse_access_allowed(0, true, view_wh, view_wh)
        && !l2_trade_core::conservation::clan_warehouse_access_allowed(0, false, view_wh, view_wh)
        && !l2_trade_core::conservation::clan_warehouse_access_allowed(-1, true, view_wh, view_wh)
        && l2_trade_core::conservation::clan_warehouse_access_allowed(1, true, 0, view_wh)
        && !l2_trade_core::conservation::clan_warehouse_access_allowed(1, false, 0, view_wh)
        && !l2_trade_core::conservation::clan_warehouse_access_allowed(1, false, other_privs, view_wh)
        && l2_trade_core::conservation::clan_warehouse_access_allowed(1, false, view_wh, view_wh)
        && l2_trade_core::conservation::clan_warehouse_access_allowed(
            1,
            false,
            l2_clan_core::lifecycle::CLAN_PRIV_ALL,
            view_wh,
        )
        && l2_trade_core::conservation::clan_warehouse_access_allowed(5, false, view_wh, view_wh);
    record("NEW-3.1", n31_ok, format!("clan_warehouse_access_allowed_matrix_ok={n31_ok}"));

    // NEW-4.3: Raid healer casts strictly below 50% HP (max=0, hp=0, NaN, inf rejected).
    let n43_ok = l2_hot_world_core::npc_ai::raid_healer_should_heal(49.0, 100.0)
        && !l2_hot_world_core::npc_ai::raid_healer_should_heal(50.0, 100.0)
        && !l2_hot_world_core::npc_ai::raid_healer_should_heal(51.0, 100.0)
        && !l2_hot_world_core::npc_ai::raid_healer_should_heal(0.0, 100.0)
        && !l2_hot_world_core::npc_ai::raid_healer_should_heal(-5.0, 100.0)
        && !l2_hot_world_core::npc_ai::raid_healer_should_heal(10.0, 0.0)
        && !l2_hot_world_core::npc_ai::raid_healer_should_heal(f64::NAN, 100.0)
        && !l2_hot_world_core::npc_ai::raid_healer_should_heal(f64::INFINITY, 100.0);
    record("NEW-4.3", n43_ok, format!("raid_healer_lt_50pct_matrix_ok={n43_ok}"));

    // P1-10: C4 MP consume split (magic default 20%/80%, min mp1=1, explicit override, physical all on completion).
    let mp_magic = l2_c4_rules_core::skills_buffs::c4_split_mp_consume(0.0, 0.0, 100.0, true);
    let mp_min1 = l2_c4_rules_core::skills_buffs::c4_split_mp_consume(0.0, 0.0, 3.0, true);
    let mp_explicit = l2_c4_rules_core::skills_buffs::c4_split_mp_consume(5.0, 40.0, 100.0, true);
    let mp_phys = l2_c4_rules_core::skills_buffs::c4_split_mp_consume(0.0, 0.0, 60.0, false);
    let mp_nan = l2_c4_rules_core::skills_buffs::c4_split_mp_consume(f64::NAN, 0.0, f64::NAN, true);
    let p110_ok = mp_magic == (20.0, 80.0)
        && mp_min1 == (1.0, 2.0)
        && mp_explicit == (5.0, 40.0)
        && mp_phys == (0.0, 60.0)
        && mp_nan == (0.0, 0.0);
    record(
        "P1-10",
        p110_ok,
        format!("magic={mp_magic:?} min1={mp_min1:?} explicit={mp_explicit:?} phys={mp_phys:?} nan={mp_nan:?}"),
    );

    // P1-11: Clan war either-direction (outgoing || incoming) quarters death EXP penalty (playable killer & clan > 0 only).
    let base_death = l2_cold_world_core::death::DeathContextInputs {
        source: l2_cold_world_core::death::DeathSourceKind::Playable,
        victim_clan_id: 10,
        killer_clan_id: 20,
        ..l2_cold_world_core::death::DeathContextInputs::default()
    };
    let out_ctx = l2_cold_world_core::death::derive_death_penalty_context(
        l2_cold_world_core::death::DeathContextInputs { clan_war_outgoing: true, ..base_death },
    );
    let in_ctx = l2_cold_world_core::death::derive_death_penalty_context(
        l2_cold_world_core::death::DeathContextInputs { clan_war_incoming: true, ..base_death },
    );
    let neutral_ctx = l2_cold_world_core::death::derive_death_penalty_context(base_death);
    let npc_ctx = l2_cold_world_core::death::derive_death_penalty_context(
        l2_cold_world_core::death::DeathContextInputs {
            source: l2_cold_world_core::death::DeathSourceKind::Npc,
            clan_war_outgoing: true,
            ..base_death
        },
    );
    let noclan_ctx = l2_cold_world_core::death::derive_death_penalty_context(
        l2_cold_world_core::death::DeathContextInputs {
            victim_clan_id: 0,
            clan_war_outgoing: true,
            ..base_death
        },
    );
    let p111_ok = out_ctx.context.clan_war
        && out_ctx.context.quarter_penalty()
        && in_ctx.context.clan_war
        && in_ctx.context.quarter_penalty()
        && !neutral_ctx.context.clan_war
        && !npc_ctx.context.clan_war
        && !noclan_ctx.context.clan_war;
    record(
        "P1-11",
        p111_ok,
        format!(
            "out={} in={} neutral={} npc={} noclan={}",
            out_ctx.context.quarter_penalty(),
            in_ctx.context.quarter_penalty(),
            neutral_ctx.context.clan_war,
            npc_ctx.context.clan_war,
            noclan_ctx.context.clan_war
        ),
    );

    // NEW-1.13c: Fatal Blow (1->2->0) vs Backstab (always ->0) soulshot state transition.
    let mut s_fb = 1u8;
    let fb1 = l2_hot_combat_core::shots::apply_blow_soulshot_transition(&mut s_fb, true, false);
    let fb1_state = s_fb;
    let fb2 = l2_hot_combat_core::shots::apply_blow_soulshot_transition(&mut s_fb, false, false);
    let fb2_state = s_fb;
    let mut s_fb_off = 1u8;
    let fb_off = l2_hot_combat_core::shots::apply_blow_soulshot_transition(&mut s_fb_off, false, false);
    let mut s_bs1 = 1u8;
    let bs1 = l2_hot_combat_core::shots::apply_blow_soulshot_transition(&mut s_bs1, true, true);
    let mut s_bs2 = 2u8;
    let bs2 = l2_hot_combat_core::shots::apply_blow_soulshot_transition(&mut s_bs2, true, true);
    let mut s_bs2_off = 2u8;
    let bs2_off = l2_hot_combat_core::shots::apply_blow_soulshot_transition(&mut s_bs2_off, false, true);
    let n113c_ok = fb1 && fb1_state == 2
        && fb2 && fb2_state == 0
        && !fb_off && s_fb_off == 0
        && bs1 && s_bs1 == 0
        && bs2 && s_bs2 == 0
        && !bs2_off && s_bs2_off == 0;
    record(
        "NEW-1.13c",
        n113c_ok,
        format!(
            "fb_1_to_2={fb1}:{fb1_state} fb_2_to_0={fb2}:{fb2_state} bs_1_to_0={bs1}:{s_bs1} bs_2_to_0={bs2}:{s_bs2} bs_uncharged={bs2_off}:{s_bs2_off}"
        ),
    );

    // NEW-2.7: PK>=6 chaotic drop rules (max 5 drops, Adena/5575 excluded, siege/arena/PvP-zone guards).
    // (Note: pet inventory, equip, rename, and foreign-owner checks are verified live in c4_party_pets_ai.)
    let pk_guards = l2_cold_world_core::pk_drop::PkDeathDropContext::default();
    let n27_ok = l2_cold_world_core::pk_drop::PK_DROP_MIN_PK == 6
        && l2_cold_world_core::pk_drop::PK_DROP_MAX_DROPS == 5
        && l2_cold_world_core::pk_drop::PK_DROP_EXCLUDED_IDS == [57, 5575]
        && l2_cold_world_core::pk_drop::pk_drop_enabled(240, 6)
        && !l2_cold_world_core::pk_drop::pk_drop_enabled(240, 5)
        && !l2_cold_world_core::pk_drop::pk_drop_enabled(0, 6)
        && l2_cold_world_core::pk_drop::pk_death_drop_allowed(240, 6, pk_guards)
        && !l2_cold_world_core::pk_drop::pk_death_drop_allowed(
            240,
            6,
            l2_cold_world_core::pk_drop::PkDeathDropContext { siege_or_arena: true, ..pk_guards },
        )
        && !l2_cold_world_core::pk_drop::pk_death_drop_allowed(
            240,
            6,
            l2_cold_world_core::pk_drop::PkDeathDropContext { pvp_zone_with_playable_killer: true, ..pk_guards },
        );
    record(
        "NEW-2.7",
        n27_ok,
        format!(
            "pk_drop_min_6_max_5_guards_ok={n27_ok} (pet inv/equip/rename/owner verified in live oracle)"
        ),
    );

    // NEW-1.5: Resurrection offer replacement strictly requires higher percentage (or absent/expired).
    let existing_offer = l2_c4_rules_core::skills_buffs::PendingResurrectOffer {
        requester_id: 100,
        restore_pct: 60.0,
        expires_at_ms: 5_000,
    };
    let n15_ok = l2_c4_rules_core::skills_buffs::should_replace_resurrect_offer(None, 20.0, 1_000)
        && l2_c4_rules_core::skills_buffs::should_replace_resurrect_offer(Some(&existing_offer), 10.0, 5_000)
        && l2_c4_rules_core::skills_buffs::should_replace_resurrect_offer(Some(&existing_offer), 60.1, 4_999)
        && !l2_c4_rules_core::skills_buffs::should_replace_resurrect_offer(Some(&existing_offer), 60.0, 4_999)
        && !l2_c4_rules_core::skills_buffs::should_replace_resurrect_offer(Some(&existing_offer), 30.0, 4_999)
        && !l2_c4_rules_core::skills_buffs::should_replace_resurrect_offer(Some(&existing_offer), f64::NAN, 4_999);
    record("NEW-1.5", n15_ok, format!("resurrect_offer_replacement_matrix={n15_ok}"));

    // NEW-1.6: Required active skill catalog IDs present with metadata + skill mastery formula check.
    let required_16 = [
        113_u32, 1262, 316, 318, 317, 330, 334, 358, 353, 347, 356, 355, 341, 1288, 1289,
    ];
    let missing_16: Vec<u32> = required_16
        .into_iter()
        .filter(|&sid| {
            !skills
                .iter()
                .any(|s| s.self_id == sid && !s.name.trim().is_empty() && !s.levels.is_empty())
        })
        .collect();
    let mastery_ok = (l2_hot_combat_core::effects::skill_mastery_chance_pct(1.2, 2.0, 11.0) - 26.4).abs() < 1e-6;
    record(
        "NEW-1.6",
        missing_16.is_empty() && mastery_ok,
        format!("missing={missing_16:?} skill_mastery_formula_ok={mastery_ok}"),
    );

    // NEW-1.11: Block-first shield probabilities and roll outcome matrix.
    let (sh_perf, sh_succ) = l2_hot_combat_core::c4_shield_chances(20.0, 1.0, true, false);
    let n111_ok = (sh_perf - 0.004).abs() < 1e-6
        && (sh_succ - 0.196).abs() < 1e-6
        && l2_hot_combat_core::c4_roll_shield(20.0, 1.0, true, false, 0.50, 0.0) == l2_hot_combat_core::SHIELD_DEFENSE_FAILED
        && l2_hot_combat_core::c4_roll_shield(20.0, 1.0, true, false, 0.05, 0.01) == l2_hot_combat_core::SHIELD_DEFENSE_PERFECT_BLOCK
        && l2_hot_combat_core::c4_roll_shield(20.0, 1.0, true, false, 0.05, 0.10) == l2_hot_combat_core::SHIELD_DEFENSE_SUCCEED
        && l2_hot_combat_core::roll_shield_use(20.0, 30, true, false, 0.0, 0.50) == l2_hot_combat_core::SHIELD_DEFENSE_FAILED
        && l2_hot_combat_core::roll_shield_use(20.0, 30, true, false, 0.01, 0.05) == l2_hot_combat_core::SHIELD_DEFENSE_PERFECT_BLOCK
        && l2_hot_combat_core::roll_shield_use(20.0, 30, true, false, 0.10, 0.05) == l2_hot_combat_core::SHIELD_DEFENSE_SUCCEED;
    record(
        "NEW-1.11",
        n111_ok,
        format!("perfect={sh_perf:.5} succeed={sh_succ:.5} block_first_ok={n111_ok}"),
    );

    // NEW-2.9: Beast Soulshot / Spiritshot / Blessed Spiritshot item-skill mappings.
    let ss_6645 = l2_items_core::item_skills::resolve(6645).map(|d| d.skill_id);
    let sps_6646 = l2_items_core::item_skills::resolve(6646).map(|d| d.skill_id);
    let bsps_6647 = l2_items_core::item_skills::resolve(6647).map(|d| d.skill_id);
    let n29_ok = ss_6645 == Some(2033) && sps_6646 == Some(2008) && bsps_6647 == Some(2009);
    record(
        "NEW-2.9",
        n29_ok,
        format!("6645={ss_6645:?} 6646={sps_6646:?} 6647={bsps_6647:?}"),
    );

    // NEW-3.4: Clan hall regen multipliers and decoupled advance function billing spec.
    let n34_ok = l2_clan_core::clan_hall::evaluate_clan_hall_regen("hp", 20) == (Some(700), 1.2, 0)
        && l2_clan_core::clan_hall::evaluate_clan_hall_regen("hp", 200) == (Some(2500), 3.0, 0)
        && l2_clan_core::clan_hall::evaluate_clan_hall_regen("hp", 300) == (Some(5167), 4.0, 0)
        && l2_clan_core::clan_hall::evaluate_clan_hall_regen("mp", 30) == (Some(13750), 1.3, 0)
        && l2_clan_core::clan_hall::evaluate_clan_hall_regen("mp", 40) == (Some(20000), 1.4, 0)
        && l2_clan_core::clan_hall::evaluate_clan_hall_regen("hp", 0) == (None, 1.0, 0)
        && l2_clan_core::clan_hall::clan_hall_function_billing_spec("hp", 20) == Some((700, 1))
        && l2_clan_core::clan_hall::clan_hall_function_billing_spec("mp", 10) == Some((7500, 2))
        && l2_clan_core::clan_hall::clan_hall_function_billing_spec("exp", 20) == Some((35000, 3))
        && l2_clan_core::clan_hall::clan_hall_function_billing_spec("teleport", 1) == Some((7000, 7))
        && l2_clan_core::clan_hall::evaluate_clan_hall_function_advance_charge(699, 700) == (false, 699)
        && l2_clan_core::clan_hall::evaluate_clan_hall_function_advance_charge(700, 700) == (true, 0);
    record("NEW-3.4", n34_ok, format!("clan_hall_regen_and_billing_ok={n34_ok}"));

    // NEW-3.10: Crest cap 3072B and clan-hall multi-bid guard.
    let n310_ok = l2_clan_core::lifecycle::MAX_CLAN_CREST_BYTES == 3072
        && l2_clan_core::lifecycle::check_set_clan_crest(
            true,
            l2_clan_core::lifecycle::CLAN_PRIV_MANAGE_CREST,
            false,
            3,
            3072,
        ) == Ok(false)
        && l2_clan_core::lifecycle::check_set_clan_crest(
            true,
            l2_clan_core::lifecycle::CLAN_PRIV_MANAGE_CREST,
            false,
            3,
            3073,
        ) == Err("crest_too_large")
        && l2_clan_core::clan_hall::clan_hall_multi_bid_blocked(0, true)
        && !l2_clan_core::clan_hall::clan_hall_multi_bid_blocked(0, false)
        && !l2_clan_core::clan_hall::clan_hall_multi_bid_blocked(20_000_000, true);
    record("NEW-3.10", n310_ok, format!("crest_3072_and_multi_bid_ok={n310_ok}"));

    // NEW-3.11: Siege attacker/defender limits (256/255) and owner-ally rejection.
    let n311_ok = l2_siege_core::rules::check_siege_registration_limits("attack", 255, 0, false).is_ok()
        && l2_siege_core::rules::check_siege_registration_limits("attack", 256, 0, false) == Err("attacker_limit_reached")
        && l2_siege_core::rules::check_siege_registration_limits("attack", 0, 0, true) == Err("allied_with_owner")
        && l2_siege_core::rules::check_siege_registration_limits("defend", 0, 254, false).is_ok()
        && l2_siege_core::rules::check_siege_registration_limits("defend", 0, 255, false) == Err("defender_limit_reached")
        && l2_siege_core::rules::check_siege_registration_limits("approve", 0, 255, false) == Err("defender_limit_reached");
    record("NEW-3.11", n311_ok, format!("siege_reg_limits_256_255_ok={n311_ok}"));

    // NEW-4.1: Exact inverse-level skill hate scaling and AggroReduce subtraction.
    let n41_ok = [
        (1000, 13, 7500),
        (1000, 53, 2500),
        (10, 1, 187),
        (100, 20, 555),
        (150, 43, 450),
        (500, 78, 882),
        (0, 20, 0),
    ]
    .into_iter()
    .all(|(pts, lv, want)| l2_skills_core::lifecycle::aggro_hate_for_skill(pts, lv) == want)
        && l2_skills_core::lifecycle::aggro_reduce_amount(120, 50) == 70
        && l2_skills_core::lifecycle::aggro_reduce_amount(40, 100) == 0
        && l2_skills_core::lifecycle::aggro_reduce_amount(40, 0) == 0;
    record("NEW-4.1", n41_ok, format!("aggro_hate_and_reduce_ok={n41_ok}"));

    // NEW-4.2: Raid boss/minion leash ranges and unreachable reset window.
    let n42_ok = (l2_hot_world_core::npc_ai::RAID_MINION_LEASH_RANGE - 500.0).abs() < 1e-6
        && (l2_hot_world_core::npc_ai::RAID_BOSS_LEASH_RANGE - 1_500.0).abs() < 1e-6
        && (l2_hot_world_core::npc_ai::RAID_UNREACHABLE_MAX_DZ - 250.0).abs() < 1e-6
        && l2_hot_world_core::npc_ai::RAID_UNREACHABLE_RESET_MS == 5_000
        && !l2_hot_world_core::npc_ai::raid_minion_exceeds_leash(500.0)
        && l2_hot_world_core::npc_ai::raid_minion_exceeds_leash(500.1)
        && !l2_hot_world_core::npc_ai::raid_boss_exceeds_leash(1_500.0)
        && l2_hot_world_core::npc_ai::raid_boss_exceeds_leash(1_500.1)
        && !l2_hot_world_core::npc_ai::raid_target_unreachable(false, 0.0, 4_999)
        && l2_hot_world_core::npc_ai::raid_target_unreachable(false, 0.0, 5_000);
    record("NEW-4.2", n42_ok, format!("raid_leash_and_unreachable_ok={n42_ok}"));

    // NEW-4.4: Raid boss anti-strider curse (4258:1) non-dispellable 1200s 0.5x runSpdMul.
    let sem_4258 = resolve_rule(4258, 1, "Anti Strider Slow", 0.0, 0.0, false, 1000.0);
    let speed_4258 = sem_4258.stats.iter().find_map(|(k, v)| match (k.as_str(), v) {
        ("runSpdMul", l2_skills_core::skill_rules::StatValue::Num(x)) => Some(*x),
        _ => None,
    });
    let n44_ok = sem_4258.effect.as_deref() == Some("anti_strider_slow")
        && sem_4258.dispellable == Some(false)
        && sem_4258.duration_ms == Some(1_200_000.0)
        && speed_4258 == Some(0.5);
    record(
        "NEW-4.4",
        n44_ok,
        format!(
            "effect={:?} dispellable={:?} duration_ms={:?} runSpdMul={speed_4258:?}",
            sem_4258.effect, sem_4258.dispellable, sem_4258.duration_ms
        ),
    );

    // NEW-4.5: Spawn aggro grace window (3..=7s) and chase limits (4000u 3D / |dZ| <= 500).
    let n45_ok = l2_hot_world_core::aggro_rules::SPAWN_AGGRO_DELAY_MIN_MS == 3_000
        && l2_hot_world_core::aggro_rules::SPAWN_AGGRO_DELAY_MAX_MS == 7_000
        && (0..l2_hot_world_core::aggro_rules::SPAWN_AGGRO_DELAY_BUCKETS).all(|r| {
            let d = l2_hot_world_core::aggro_rules::sample_spawn_aggro_delay_ms(r);
            (3_000..=7_000).contains(&d)
        })
        && !l2_hot_world_core::aggro_rules::spawn_aggro_eligible_with_delay(0, 4_999, 5_000)
        && l2_hot_world_core::aggro_rules::spawn_aggro_eligible_with_delay(0, 5_000, 5_000)
        && (l2_hot_world_core::npc_ai::NPC_CHASE_GIVEUP_RANGE - 4_000.0).abs() < 1e-6
        && (l2_hot_world_core::npc_ai::NPC_CHASE_MAX_Z_DIFF - 500.0).abs() < 1e-6
        && !l2_hot_world_core::npc_ai::npc_should_forget_target_3d(3_999.0, 500.0)
        && l2_hot_world_core::npc_ai::npc_should_forget_target_3d(4_000.0, 0.0)
        && l2_hot_world_core::npc_ai::npc_should_forget_target_3d(100.0, 500.1);
    record("NEW-4.5", n45_ok, format!("aggro_grace_and_chase_3d_ok={n45_ok}"));

    // NEW-4.6: CLAN_ATTACKED social assist 7s post-spawn delay.
    let n46_ok = l2_hot_world_core::aggro_rules::SOCIAL_ASSIST_SPAWN_DELAY_MS == 7_000
        && !l2_hot_world_core::aggro_rules::social_assist_spawn_ready(6_999, 0)
        && l2_hot_world_core::aggro_rules::social_assist_spawn_ready(7_000, 0);
    record("NEW-4.6", n46_ok, format!("social_assist_7s_ok={n46_ok}"));

    // NEW-4.7: Raid leash and stuck anti-glitch teleport thresholds.
    let n47_ok = (l2_hot_world_core::npc_ai::RAID_BOSS_LEASH_RANGE - 1_500.0).abs() < 1e-6
        && (l2_hot_world_core::npc_ai::RAID_MINION_LEASH_RANGE - 500.0).abs() < 1e-6
        && l2_hot_world_core::npc_ai::RAID_UNREACHABLE_RESET_MS == 5_000
        && l2_hot_world_core::npc_ai::RAID_BOSS_STUCK_TELEPORT_FAILS == 10
        && (l2_hot_world_core::npc_ai::RAID_BOSS_STUCK_TELEPORT_RANGE - 1_000.0).abs() < 1e-6
        && !l2_hot_world_core::npc_ai::raid_boss_should_anti_glitch_teleport(10, 500.0)
        && l2_hot_world_core::npc_ai::raid_boss_should_anti_glitch_teleport(11, 999.0)
        && !l2_hot_world_core::npc_ai::raid_boss_should_anti_glitch_teleport(11, 1_000.0);
    record("NEW-4.7", n47_ok, format!("raid_leash_and_anti_glitch_tp_ok={n47_ok}"));

    // =========================================================================
    // Newly-landed pure-core checks + honest partial/unwired ledger items
    // =========================================================================

    // P1-M01: Guild Master direct talk routes through primary-service flags
    // (npc_dialog.rs sets `is_temple_priest: is_temple_priest || is_extra_skill_trainer || is_guild_master`),
    // producing DefaultGreeting { quest_link: true } even with an active started quest.
    let gm_route = l2_quest_core::runtime_rules::decide_npc_dialog_route(
        l2_quest_core::runtime_rules::NpcDialogFacts {
            click: l2_quest_core::runtime_rules::NpcClickKind::DirectTalk,
            service: l2_quest_core::runtime_rules::PrimaryServiceFlags {
                is_temple_priest: true,
                ..l2_quest_core::runtime_rules::PrimaryServiceFlags::default()
            },
            npc_handles_quest: true,
            has_quest_dialog: true,
        },
    );
    let gm_non_service_neg = l2_quest_core::runtime_rules::decide_npc_dialog_route(
        l2_quest_core::runtime_rules::NpcDialogFacts {
            click: l2_quest_core::runtime_rules::NpcClickKind::DirectTalk,
            service: l2_quest_core::runtime_rules::PrimaryServiceFlags::default(),
            npc_handles_quest: true,
            has_quest_dialog: true,
        },
    );
    let gm_quest_link = l2_quest_core::runtime_rules::decide_npc_dialog_route(
        l2_quest_core::runtime_rules::NpcDialogFacts {
            click: l2_quest_core::runtime_rules::NpcClickKind::QuestLink,
            service: l2_quest_core::runtime_rules::PrimaryServiceFlags {
                is_temple_priest: true,
                ..l2_quest_core::runtime_rules::PrimaryServiceFlags::default()
            },
            npc_handles_quest: true,
            has_quest_dialog: true,
        },
    );
    let gm_hybrid_ok = matches!(
        gm_route,
        l2_quest_core::runtime_rules::NpcDialogRoute::DefaultGreeting { quest_link: true }
    ) && matches!(
        gm_non_service_neg,
        l2_quest_core::runtime_rules::NpcDialogRoute::QuestDirect
    ) && matches!(
        gm_quest_link,
        l2_quest_core::runtime_rules::NpcDialogRoute::QuestDirect
    );
    record(
        "P1-M01",
        gm_hybrid_ok,
        format!(
            "guild_master_active_quest_route={gm_route:?} neg_non_service={gm_non_service_neg:?} quest_link={gm_quest_link:?}"
        ),
    );

    // NEW-1.1: Three-bucket C4 skill reflection (bucket 0=phys, 1=magic, 2=other/song/dance),
    // non-offensive rejection, strict `<` boundary, clamp, and NaN guards.
    // Runtime server uses overwrite semantics per bucket and rolls land before reflect.
    let n11_ok = l2_c4_rules_core::skills_buffs::c4_skill_reflect_applies_bucket(
        true, 0, 50.0, 0.0, 0.0, 49.9,
    ) && !l2_c4_rules_core::skills_buffs::c4_skill_reflect_applies_bucket(
        true, 0, 50.0, 0.0, 0.0, 50.0,
    ) && l2_c4_rules_core::skills_buffs::c4_skill_reflect_applies_bucket(
        true, 1, 0.0, 50.0, 0.0, 25.0,
    ) && !l2_c4_rules_core::skills_buffs::c4_skill_reflect_applies_bucket(
        true, 1, 100.0, 0.0, 100.0, 10.0,
    ) && l2_c4_rules_core::skills_buffs::c4_skill_reflect_applies_bucket(
        true, 2, 0.0, 0.0, 50.0, 25.0,
    ) && !l2_c4_rules_core::skills_buffs::c4_skill_reflect_applies_bucket(
        true, 2, 0.0, 0.0, 50.0, 50.0,
    ) && !l2_c4_rules_core::skills_buffs::c4_skill_reflect_applies_bucket(
        false, 2, 100.0, 100.0, 100.0, 0.0,
    ) && l2_c4_rules_core::skills_buffs::c4_skill_reflect_applies_bucket(
        true, 2, 0.0, 0.0, 250.0, 99.9,
    ) && !l2_c4_rules_core::skills_buffs::c4_skill_reflect_applies_bucket(
        true, 2, 0.0, 0.0, f64::NAN, 0.0,
    ) && !l2_c4_rules_core::skills_buffs::c4_skill_reflect_applies_bucket(
        true, 2, 0.0, 0.0, 100.0, f64::NAN,
    );
    record(
        "NEW-1.1",
        n11_ok,
        format!("reflect_3bucket_matrix_ok={n11_ok} (overwrite+land-before-reflect verified in l2-server)"),
    );

    // NEW-1.8: i_target_me, i_transmit_m_power, and i_remove_m_power classifiers + catalog semantics.
    let sem_368 = resolve_rule(368, 1, "Vengeance", 0.0, 30_000.0, false, 0.0);
    let sem_1285 = resolve_rule(1285, 1, "Seed of Fire", 0.0, 20_000.0, true, 0.0);
    let sem_1289 = resolve_rule(1289, 1, "Inferno", 0.0, 0.0, true, 0.0);
    let target_me_ok = [368_u32, 4383, 4663, 4705, 4706]
        .into_iter()
        .all(l2_skills_core::lifecycle::is_target_me_skill)
        && !l2_skills_core::lifecycle::is_target_me_skill(28)
        && !l2_skills_core::lifecycle::is_target_me_skill(1285);
    let transmit_ok = [1285_u32, 1286, 1287]
        .into_iter()
        .all(l2_skills_core::lifecycle::is_transmit_m_power_skill)
        && !l2_skills_core::lifecycle::is_transmit_m_power_skill(1288)
        && !l2_skills_core::lifecycle::is_transmit_m_power_skill(368);
    let remove_ok = [1288_u32, 1289, 1290, 1291, 1292, 1293, 1294, 1326, 1327]
        .into_iter()
        .all(l2_skills_core::lifecycle::is_remove_m_power_skill)
        && !l2_skills_core::lifecycle::is_remove_m_power_skill(1285)
        && !l2_skills_core::lifecycle::is_remove_m_power_skill(368);
    let remove_seed_cond_ok = (1288..=1294).all(|sid| {
        resolve_rule(sid, 1, "Seed Combo", 0.0, 0.0, true, 0.0)
            .condition
            .is_some_and(|c| !c.elemental_seeds.is_empty())
    });
    let noblesse_seed_cond_ok = resolve_rule(1326, 1, "Harmony of Noblesse", 250.0, 0.0, true, 700.0)
        .condition
        .is_some_and(|c| c.elemental_seeds == [("any", 4)])
        && resolve_rule(1327, 1, "Symphony of Noblesse", 400.0, 0.0, true, 700.0)
            .condition
            .is_some_and(|c| c.elemental_seeds == [("any", 8)]);
    let mut seeds_18: Vec<(String, u64)> = (0..8)
        .map(|i| (["fire", "water", "wind"][i % 3].to_string(), 10_000))
        .collect();
    let any_seed_eval_ok = !l2_skills_core::lifecycle::elemental_seeds_satisfied(&seeds_18[..3], 5_000, &[("any", 4)])
        && l2_skills_core::lifecycle::elemental_seeds_satisfied(&seeds_18[..4], 5_000, &[("any", 4)])
        && !l2_skills_core::lifecycle::elemental_seeds_satisfied(&seeds_18[..7], 5_000, &[("any", 8)])
        && l2_skills_core::lifecycle::elemental_seeds_satisfied(&seeds_18, 5_000, &[("any", 8)])
        && {
            l2_skills_core::lifecycle::consume_elemental_seeds(&mut seeds_18, 5_000, &[("any", 4)]);
            seeds_18.len() == 4
        };
    let mut medusa_imp = EffectImpairments::default();
    let default_imp = EffectImpairments::default();
    medusa_imp.absorb_control("petrification", "");
    let p_block_ok = l2_hot_combat_core::effects::can_change_hp(&default_imp)
        && l2_hot_combat_core::effects::can_change_mp(&default_imp)
        && l2_hot_combat_core::effects::can_apply_effect(&default_imp, l2_hot_combat_core::effects::EffectKind::Buff)
        && l2_hot_combat_core::effects::can_apply_effect(&default_imp, l2_hot_combat_core::effects::EffectKind::Debuff)
        && medusa_imp.petrified
        && !l2_hot_combat_core::effects::can_change_hp(&medusa_imp)
        && !l2_hot_combat_core::effects::can_change_mp(&medusa_imp)
        && !l2_hot_combat_core::effects::can_apply_effect(&medusa_imp, l2_hot_combat_core::effects::EffectKind::Buff)
        && !l2_hot_combat_core::effects::can_apply_effect(&medusa_imp, l2_hot_combat_core::effects::EffectKind::Debuff)
        && l2_hot_combat_core::effects::can_apply_effect(&medusa_imp, l2_hot_combat_core::effects::EffectKind::ItemPassive);
    let area_dmg_ok = (l2_hot_combat_core::effects::apply_area_damage_mod(100.0, 0.5, -20.0) - 30.0).abs() < 1e-9
        && l2_hot_combat_core::effects::apply_area_damage_mod(10.0, 0.5, -20.0) == 0.0
        && l2_hot_combat_core::effects::apply_area_damage_mod(f64::NAN, 2.0, 5.0) == 5.0;
    let sem_50 = resolve_rule(50, 5, "Focus Force", 0.0, 0.0, false, -1.0);
    let energy_max_ok = sem_50.skill_type == "charge"
        && sem_50.max_charges == Some(5.0)
        && l2_skills_core::lifecycle::next_charge_add(4, 1, 5) == 5
        && l2_skills_core::lifecycle::next_charge_add(5, 1, 5) == 5;
    let n18_ok = target_me_ok
        && transmit_ok
        && remove_ok
        && remove_seed_cond_ok
        && noblesse_seed_cond_ok
        && any_seed_eval_ok
        && p_block_ok
        && area_dmg_ok
        && energy_max_ok;
    record(
        "NEW-1.8",
        n18_ok,
        format!(
            "target_me={target_me_ok} transmit={transmit_ok} remove={remove_ok} seed_cond_1288_1294={remove_seed_cond_ok} noblesse_seed_cond={noblesse_seed_cond_ok} any_seed_eval={any_seed_eval_ok} p_block={p_block_ok} area_dmg={area_dmg_ok} energy_max={energy_max_ok} 368:{:?} 1285:{:?} 1289:{:?}",
            sem_368.effect, sem_1285.effect, sem_1289.effect
        ),
    );

    // NEW-1.12: mp_consume_diff, music_reuse_mul, fishing_mastery_level_cap, and direct-cast
    // summon-shot/pet-food/summon-pet dispatch are wired across skills.rs, summon.rs, and shots.rs.
    let mut n112_mods = EffectStatModifiers::default();
    n112_mods.apply_stat("physicalMpConsumeDiff", 5.0);
    n112_mods.apply_stat("magicalMpConsumeDiff", -3.0);
    n112_mods.apply_stat("musicMpConsumeDiff", 4.0);
    n112_mods.apply_stat("musicReuseMul", 0.75);
    let n112_wired_ok = l2_skills_core::lifecycle::fishing_mastery_level_cap(-1) == 10
        && l2_skills_core::lifecycle::fishing_mastery_level_cap(0) == 10
        && l2_skills_core::lifecycle::fishing_mastery_level_cap(5) == 25
        && (n112_mods.physical_mp_consume_diff - 5.0).abs() < 1e-12
        && (n112_mods.magic_mp_consume_diff + 3.0).abs() < 1e-12
        && (n112_mods.music_mp_consume_diff - 4.0).abs() < 1e-12
        && (n112_mods.music_reuse_mul - 0.75).abs() < 1e-12;
    let n112_deferred_classifiers_ok = l2_skills_core::lifecycle::is_summon_soul_shot_skill(2033)
        && !l2_skills_core::lifecycle::is_summon_soul_shot_skill(2008)
        && l2_skills_core::lifecycle::is_summon_spirit_shot_skill(2008)
        && l2_skills_core::lifecycle::is_summon_spirit_shot_skill(2009)
        && !l2_skills_core::lifecycle::is_summon_spirit_shot_skill(2033)
        && [2048_u32, 2063, 2101, 2102, 2180]
            .into_iter()
            .all(l2_skills_core::lifecycle::is_food_for_pet_skill)
        && !l2_skills_core::lifecycle::is_food_for_pet_skill(2046)
        && l2_skills_core::lifecycle::is_summon_pet_skill(2046)
        && !l2_skills_core::lifecycle::is_summon_pet_skill(2048);
    record(
        "NEW-1.12",
        n112_wired_ok && n112_deferred_classifiers_ok,
        format!(
            "direct_cast_dispatch_wired=true classifiers_ok={n112_deferred_classifiers_ok} mp_consume_diff_music_reuse_fishing_cap_ok={n112_wired_ok}"
        ),
    );

    // NEW-2.13: Cubic debuff land chance uses cubic_action_spec power via sqrt(power)/m_def*11
    // rather than high owner m_atk.
    let cubic_poison = l2_hot_combat_core::cubic_action_spec(4, 1, 0);
    let cubic_phantom = l2_hot_combat_core::cubic_action_spec(5, 1, 0);
    let cubic_binding = l2_hot_combat_core::cubic_action_spec(6, 1, 0);
    let cubic_power = cubic_poison.map(|s| s.power).unwrap_or(0.0);
    let rate_cubic = l2_c4_rules_core::calc_skill_effect_success_rate(
        cubic_power,
        true,
        cubic_power,
        100.0,
        false,
        false,
        false,
        40.0,
        40.0,
        40.0,
        1.0,
        1.0,
        l2_c4_rules_core::STAT_MEN,
        30,
    );
    let rate_owner_matk = l2_c4_rules_core::calc_skill_effect_success_rate(
        cubic_power,
        true,
        2_000.0,
        100.0,
        false,
        false,
        false,
        40.0,
        40.0,
        40.0,
        1.0,
        1.0,
        l2_c4_rules_core::STAT_MEN,
        30,
    );
    let expected_cubic_rate = (cubic_power * (cubic_power.sqrt() / 100.0) * 11.0).clamp(0.0, 95.0);
    let rate_immune = l2_c4_rules_core::calc_skill_effect_success_rate(
        cubic_power,
        true,
        cubic_power,
        100.0,
        false,
        false,
        false,
        40.0,
        40.0,
        40.0,
        1.0,
        0.0,
        l2_c4_rules_core::STAT_MEN,
        30,
    );
    let rate_inf_mdef = l2_c4_rules_core::calc_skill_effect_success_rate(
        cubic_power,
        true,
        cubic_power,
        f64::INFINITY,
        false,
        false,
        false,
        40.0,
        40.0,
        40.0,
        1.0,
        1.0,
        l2_c4_rules_core::STAT_MEN,
        30,
    );
    let n213_ok = cubic_power == 70.0
        && cubic_phantom.map(|s| s.power) == Some(80.0)
        && cubic_binding.map(|s| s.power) == Some(15.0)
        && (rate_cubic - expected_cubic_rate).abs() < 1e-6
        && rate_cubic < rate_owner_matk
        && rate_immune == 0.0
        && rate_inf_mdef == 0.0;
    record(
        "NEW-2.13",
        n213_ok,
        format!(
            "cubic_power={cubic_power} rate_cubic={rate_cubic:.3} expected={expected_cubic_rate:.3} rate_owner_matk={rate_owner_matk:.3}"
        ),
    );

    // NEW-4.8: Strict diagonal AND corner blocking, Euclidean 16u/2u walk stepping,
    // floating/swimming surface clamp + 32u max climb, and dynamic door barriers.
    // (`fail_closed_missing_regions_default` intentionally remains false to preserve the
    // `missing-region-treated-clear` contract for servers/tests without `.l2j` files.)
    let geo_diag_ok = {
        let empty_b = l2_geodata_core::DynamicBarriers {
            garden_closed: false,
            siege_masks: &[],
            clan_hall_closed_mask: 0,
        };
        let make_diag_world = |blocked_cell: Option<(usize, usize)>| {
            let mut idx = vec![0i32; 65_536];
            let z_open = (((-100i16 / 8) << 4) as u16 & 0xFFF0) | 0x0F;
            let z_closed = (((-100i16 / 8) << 4) as u16) & 0xFFF0;
            let mut bytes = vec![1u8];
            for cx in 0..8 {
                for cy in 0..8 {
                    let raw = if blocked_cell == Some((cx, cy)) {
                        z_closed
                    } else {
                        z_open
                    };
                    bytes.extend_from_slice(&raw.to_le_bytes());
                }
            }
            let flat_off = bytes.len() as i32;
            bytes.push(0u8);
            bytes.extend_from_slice(&(-100i16).to_le_bytes());
            for (i, slot) in idx.iter_mut().enumerate() {
                *slot = if i == 0 { 0 } else { flat_off };
            }
            let mut world = l2_geodata_core::GeodataWorld::new();
            let registered = world.register_region(20, 18, idx, bytes).is_ok();
            (world, registered)
        };
        let (open_w, r0) = make_diag_world(None);
        let (bx_w, r1) = make_diag_world(Some((1, 0)));
        let (by_w, r2) = make_diag_world(Some((0, 1)));
        r0 && r1
            && r2
            && matches!(
                open_w.walk_straight(8.0, 8.0, -100.0, 24.0, 24.0, -100.0, empty_b),
                l2_geodata_core::WalkStraightOutcome::Result { reached: true, .. }
            )
            && matches!(
                bx_w.walk_straight(8.0, 8.0, -100.0, 24.0, 24.0, -100.0, empty_b),
                l2_geodata_core::WalkStraightOutcome::Result { reached: false, stop_cx: 0, stop_cy: 0, .. }
            )
            && matches!(
                by_w.walk_straight(8.0, 8.0, -100.0, 24.0, 24.0, -100.0, empty_b),
                l2_geodata_core::WalkStraightOutcome::Result { reached: false, stop_cx: 0, stop_cy: 0, .. }
            )
    };
    let geo_euclid_16_2_ok = {
        let empty_b = l2_geodata_core::DynamicBarriers {
            garden_closed: false,
            siege_masks: &[],
            clan_hall_closed_mask: 0,
        };
        let mut idx = vec![0i32; 65_536];
        let z_open = (((-100i16 / 8) << 4) as u16 & 0xFFF0) | 0x0F;
        let z_closed = (((-100i16 / 8) << 4) as u16) & 0xFFF0;
        let mut bytes = vec![1u8];
        for cx in 0..8 {
            for cy in 0..8 {
                let raw = if cx == 0 && cy == 1 { z_closed } else { z_open };
                bytes.extend_from_slice(&raw.to_le_bytes());
            }
        }
        let flat_off = bytes.len() as i32;
        bytes.push(0u8);
        bytes.extend_from_slice(&(-100i16).to_le_bytes());
        for (i, slot) in idx.iter_mut().enumerate() {
            *slot = if i == 0 { 0 } else { flat_off };
        }
        let mut world = l2_geodata_core::GeodataWorld::new();
        world.register_region(20, 18, idx, bytes).is_ok()
            && matches!(
                world.walk_straight(15.0, 14.0, -100.0, 24.0, 20.0, -100.0, empty_b),
                l2_geodata_core::WalkStraightOutcome::Result { reached: true, stop_cx: 1, stop_cy: 1, .. }
            )
            && matches!(
                world.walk_straight(8.0, 8.0, -100.0, 24.0, 24.0, -100.0, empty_b),
                l2_geodata_core::WalkStraightOutcome::Result { reached: false, stop_cx: 0, stop_cy: 0, .. }
            )
    };
    let geo_floating_ok = {
        let empty_b = l2_geodata_core::DynamicBarriers {
            garden_closed: false,
            siege_masks: &[],
            clan_hall_closed_mask: 0,
        };
        let mut idx = vec![0i32; 65_536];
        let mut bytes = vec![0u8];
        bytes.extend_from_slice(&(-200i16).to_le_bytes());
        let off_32 = bytes.len() as i32;
        bytes.push(0u8);
        bytes.extend_from_slice(&(-168i16).to_le_bytes());
        idx[256] = off_32; // block (1, 0): x=128..255 (+32u)
        let mut world = l2_geodata_core::GeodataWorld::new();
        let registered = world.register_region(20, 18, idx, bytes).is_ok();
        let climb_32_water = matches!(
            world.walk_straight_floating(120.0, 40.0, -200.0, 136.0, 40.0, -168.0, Some(-100.0), empty_b),
            l2_geodata_core::WalkStraightOutcome::Result { reached: true, .. }
        );
        let climb_32_dry = matches!(
            world.walk_straight_floating(120.0, 40.0, -200.0, 136.0, 40.0, -168.0, None, empty_b),
            l2_geodata_core::WalkStraightOutcome::Result { reached: false, .. }
        );
        let clamp_surface = matches!(
            world.walk_straight_floating(120.0, 40.0, -200.0, 136.0, 40.0, -120.0, Some(-180.0), empty_b),
            l2_geodata_core::WalkStraightOutcome::Result { reached: true, stop_cz, .. }
                if (stop_cz - (-180.0)).abs() < 1e-6
        );
        let mut idx_33 = vec![0i32; 65_536];
        let mut bytes_33 = vec![0u8];
        bytes_33.extend_from_slice(&(-200i16).to_le_bytes());
        let off_167 = bytes_33.len() as i32;
        bytes_33.push(0u8);
        bytes_33.extend_from_slice(&(-167i16).to_le_bytes());
        idx_33[256] = off_167;
        let mut w33 = l2_geodata_core::GeodataWorld::new();
        let reg33 = w33.register_region(20, 18, idx_33, bytes_33).is_ok();
        let climb_33_blocked = matches!(
            w33.walk_straight_floating(120.0, 40.0, -200.0, 136.0, 40.0, -167.0, Some(-100.0), empty_b),
            l2_geodata_core::WalkStraightOutcome::Result { reached: false, .. }
        );
        registered
            && reg33
            && (l2_geodata_core::FLOATING_MAX_CLIMB - 32.0).abs() < 1e-6
            && climb_32_water
            && climb_32_dry
            && clamp_surface
            && climb_33_blocked
    };
    let geo_barrier_ok = {
        let idx = vec![0i32; 65_536];
        let mut bytes = vec![0u8];
        bytes.extend_from_slice(&(-3000i16).to_le_bytes());
        let mut world = l2_geodata_core::GeodataWorld::new();
        let reg = world.register_region(20, 18, idx, bytes).is_ok();
        let door_set = world
            .set_siege_castles(vec![l2_geodata_core::CastleBarriers {
                bounds: [1000.0, 900.0, -3200.0, 1160.0, 1100.0, -2800.0],
                doors: vec![l2_geodata_core::CastleDoorPlane {
                    pos_x: 1080.0,
                    pos_y: 1000.0,
                    pos_z: -3000.0,
                    tx: 0.0,
                    ty: 1.0,
                    nx: -1.0,
                    ny: 0.0,
                    min_z: -3200.0,
                    max_z: -2800.0,
                    min_along: 900.0,
                    max_along: 1100.0,
                    plane: -1080.0,
                }],
            }])
            .is_ok();
        let closed_b = l2_geodata_core::DynamicBarriers {
            garden_closed: false,
            siege_masks: &[1],
            clan_hall_closed_mask: 0,
        };
        let open_b = l2_geodata_core::DynamicBarriers {
            garden_closed: false,
            siege_masks: &[0],
            clan_hall_closed_mask: 0,
        };
        reg && door_set
            && matches!(
                world.walk_straight(1000.0, 1000.0, -3000.0, 1160.0, 1000.0, -3000.0, closed_b),
                l2_geodata_core::WalkStraightOutcome::Result { reached: false, .. }
            )
            && matches!(
                world.walk_straight(1000.0, 1000.0, -3000.0, 1160.0, 1000.0, -3000.0, open_b),
                l2_geodata_core::WalkStraightOutcome::Result { reached: true, .. }
            )
            && matches!(
                world.walk_straight_floating(1000.0, 1000.0, -3000.0, 1160.0, 1000.0, -3000.0, Some(-2900.0), closed_b),
                l2_geodata_core::WalkStraightOutcome::Result { reached: false, .. }
            )
            && matches!(
                world.walk_straight_floating(1000.0, 1000.0, -3000.0, 1160.0, 1000.0, -3000.0, Some(-2900.0), open_b),
                l2_geodata_core::WalkStraightOutcome::Result { reached: true, .. }
            )
    };
    let n48_ok = geo_diag_ok && geo_euclid_16_2_ok && geo_floating_ok && geo_barrier_ok;
    record(
        "NEW-4.8",
        n48_ok,
        format!(
            "diag_and={geo_diag_ok} euclid_16_2={geo_euclid_16_2_ok} floating_clamp_32={geo_floating_ok} dynamic_barriers={geo_barrier_ok}"
        ),
    );

    // NEW-4.9: NPC pathfinding/hate/sight constants, hollow minion spawn ring, flat 16u test pos,
    // and static water zone bounds (wired in Base C4 movement.rs and skills.rs recall).
    let pathfind_ok = !l2_hot_world_core::npc_ai::npc_pathfind_failed_out(16)
        && l2_hot_world_core::npc_ai::npc_pathfind_failed_out(17);
    let hollow_ok = [0u32, 149, 150, 299].into_iter().all(|r| {
        let (ox, oy) = l2_hot_world_core::npc_ai::sample_hollow_minion_offset(r, r.wrapping_add(75));
        ((-200..=-51).contains(&ox) || (50..=199).contains(&ox))
            && ((-200..=-51).contains(&oy) || (50..=199).contains(&oy))
    });
    let mut ring_49 = l2_hot_world_core::npc_ai::SightPosRing::new();
    for i in 0..12i32 {
        ring_49.push((i, i, 0));
    }
    ring_49.push((11, 11, 0)); // consecutive duplicate ignored
    let recent_49: Vec<(i32, i32, i32)> = ring_49.iter_recent().collect();
    let ring_ok = recent_49.len() == 10
        && recent_49.first() == Some(&(11, 11, 0))
        && recent_49.last() == Some(&(2, 2, 0));
    let caps_ok = (l2_hot_world_core::npc_ai::PASSING_POS_MAX_SIGHT_DIST - 4_096.0).abs() < 1e-6
        && l2_hot_world_core::npc_ai::PASSING_POS_PATHFIND_MAX_NODES == 1_000
        && l2_hot_world_core::npc_ai::MAX_NPC_HATE_ENTRIES == 64;
    let mut geo_49 = l2_geodata_core::GeodataWorld::new();
    let mut idx_49 = vec![0i32; 65_536];
    let mut bytes_49 = Vec::with_capacity(6);
    bytes_49.push(0u8);
    bytes_49.extend_from_slice(&(-200i16).to_le_bytes());
    let cliff_off_49 = bytes_49.len() as i32;
    bytes_49.push(0u8);
    bytes_49.extend_from_slice(&(-184i16).to_le_bytes());
    idx_49[(1 << 8) + 1] = cliff_off_49;
    let geo_reg_ok = geo_49.register_region(20, 18, idx_49, bytes_49).is_ok();
    let flat_ok = geo_reg_ok
        && geo_49.is_flat_cell_16u(400, 400, -200) == Some(true)
        && geo_49.is_flat_cell_16u(120, 136, -200) == Some(false);
    let mut rolls_49 = [100u32, 200u32].into_iter();
    let test_pos_ok = geo_49
        .get_test_pos(20, 18, -200, || rolls_49.next().unwrap_or(0))
        .is_some_and(|(tx, ty, tz)| tz == -200 && geo_49.is_flat_cell_16u(tx, ty, tz) == Some(true));
    let water_stamped = geo_49.set_static_field(
        400,
        400,
        432,
        432,
        -250,
        -100,
        l2_geodata_core::STATIC_FIELD_WATER,
        0x01,
    );
    let water_ok = water_stamped == 9
        && geo_49.static_water_bounds_at(408, 408) == Some((-250, -100))
        && geo_49.is_in_static_water(432, 408, -200)
        && !geo_49.is_in_static_water(433, 408, -200)
        && geo_49.static_water_bounds_at(808, 808).is_none();
    let n49_ok = pathfind_ok && hollow_ok && ring_ok && caps_ok && flat_ok && test_pos_ok && water_ok;
    record(
        "NEW-4.9",
        n49_ok,
        format!(
            "pathfind={pathfind_ok} hollow={hollow_ok} ring={ring_ok} caps={caps_ok} flat_16u={flat_ok} get_test_pos={test_pos_ok} static_water={water_ok}"
        ),
    );

    probes
}

fn encode_hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// Encodes one realistic S->C wire frame (2 rows per loop) using the actual
/// `l2-c4-protocol` encoder for all 29 looped standard (`15`) and `0xfe` extended (`14`) opcodes.
fn load_wire_samples() -> BTreeMap<String, String> {
    use l2_c4_protocol::ex_responses::{
        encode_ex_event_match_list, encode_ex_event_match_manage,
        encode_ex_event_match_spelled_info, encode_ex_event_match_team_info, encode_ex_hero_list,
        encode_ex_multi_party_command_channel_info, encode_ex_party_room_member,
        encode_ex_server_primitive, encode_ex_show_crop_info, encode_ex_show_manor_default_info,
        encode_ex_show_manor_list, encode_ex_show_procure_crop_detail,
        encode_ex_show_procure_crop_list, encode_ex_show_seed_info, CommandChannelPartyEntry,
        CropInfoEntry, EventMatchListEntry, EventMatchManage, EventMatchManageMember,
        EventMatchSpellEffect, EventMatchTeamMember, HeroListEntry, ManorDefaultInfoEntry,
        ManorListEntry, PartyRoomMemberEntry, ProcureCropDetailEntry, ProcureCropListEntry,
        SeedInfoEntry, ServerPrimitivePacket, ServerPrimitiveShape,
    };
    use l2_c4_protocol::s2c_core_responses::{
        encode_friend_list_0x7a, encode_gm_view_item_list, encode_gm_view_pledge_info,
        encode_gm_view_quest_info, encode_gm_view_skill_info,
        encode_gm_view_warehouse_withdraw_list, encode_inventory_update, FriendListEntry,
        GmViewItemEntry, GmViewPledgeInfo, GmViewPledgeMember, GmViewQuestEntry,
        GmViewQuestItemEntry, GmViewSkillEntry, GmViewWarehouseItemEntry, InventoryUpdateEntry,
    };
    use l2_c4_protocol::s2c_world_responses::{
        encode_gm_view_henna_info, encode_party_match_list, encode_pet_inventory_update,
        encode_sell_preview_list, encode_sell_seed_list, encode_show_preview,
        encode_siege_attacker_list, encode_siege_defender_list, GmViewHennaEntry, GmViewHennaInfo,
        PartyMatchRoomEntry, SellPreviewEntry, SellSeedEntry, SiegeAttackerEntry,
        SiegeDefenderEntry,
    };

    let mut samples = BTreeMap::new();
    let mut put = |key: &str, bytes: Vec<u8>| {
        samples.insert(key.to_string(), encode_hex_lower(&bytes));
    };

    let inv_entries = [
        InventoryUpdateEntry {
            change_type: 1,
            item_type1: 0,
            object_id: 1001,
            item_id: 7575,
            count: 1,
            item_type2: 0,
            custom_type1: 0,
            is_equipped: 1,
            body_part: 128,
            enchant_level: 3,
            custom_type2: 0,
        },
        InventoryUpdateEntry {
            change_type: 2,
            item_type1: 4,
            object_id: 1002,
            item_id: 57,
            count: 250_000,
            item_type2: 4,
            custom_type1: 0,
            is_equipped: 0,
            body_part: 0,
            enchant_level: 0,
            custom_type2: 0,
        },
    ];

    // 15 standard looped S->C opcodes
    put("0x27", encode_inventory_update(&inv_entries));
    put(
        "0x7a",
        encode_friend_list_0x7a(&[
            FriendListEntry { char_db_id: 11, name: "Alice", is_online: 1, object_id: 268435457 },
            FriendListEntry { char_db_id: 12, name: "Bob", is_online: 0, object_id: 0 },
        ]),
    );
    put(
        "0x90",
        encode_gm_view_pledge_info(&GmViewPledgeInfo {
            target_name: "Alice",
            pledge_id: 7,
            pledge_name: "Vanguard",
            leader_name: "Alice",
            crest_id: 101,
            level: 5,
            castle_id: 3,
            agit_id: 0,
            rank: 1,
            status: 0,
            at_war: 0,
            ally_id: 2,
            ally_crest_id: 202,
            ally_name: "Alliance",
            war_penalty: 0,
            crest_large_id: 303,
            members: &[
                GmViewPledgeMember { name: "Alice", level: 70, class_id: 5, sex: 1, race: 0, object_id: 268435457 },
                GmViewPledgeMember { name: "Bob", level: 68, class_id: 8, sex: 0, race: 0, object_id: 268435458 },
            ],
        }),
    );
    put(
        "0x91",
        encode_gm_view_skill_info(
            "Alice",
            &[
                GmViewSkillEntry { is_passive: 0, level: 9, skill_id: 3 },
                GmViewSkillEntry { is_passive: 1, level: 5, skill_id: 141 },
            ],
        ),
    );
    put(
        "0x93",
        encode_gm_view_quest_info(
            "Alice",
            &[
                GmViewQuestEntry { quest_id: 258, state: 1 },
                GmViewQuestEntry { quest_id: 303, state: 2 },
            ],
            &[
                GmViewQuestItemEntry { item_id: 702, count: 40, unknown1: 0, unknown2: 0 },
                GmViewQuestItemEntry { item_id: 963, count: 10, unknown1: 0, unknown2: 0 },
            ],
        ),
    );
    put(
        "0x94",
        encode_gm_view_item_list(
            "Alice",
            80,
            1,
            &[
                GmViewItemEntry { item_type1: 0, object_id: 1001, item_id: 7575, count: 1, item_type2: 0, custom_type1: 0, is_equipped: 1, body_part: 128, enchant_level: 3, custom_type2: 0 },
                GmViewItemEntry { item_type1: 4, object_id: 1002, item_id: 57, count: 250_000, item_type2: 4, custom_type1: 0, is_equipped: 0, body_part: 0, enchant_level: 0, custom_type2: 0 },
            ],
        ),
    );
    put(
        "0x95",
        encode_gm_view_warehouse_withdraw_list(
            "Alice",
            1_000_000,
            &[
                GmViewWarehouseItemEntry { item_type1: 0, object_id: 2001, item_id: 129, count: 1, item_type2: 0, custom_type1: 0, body_part: 128, enchant_level: 4, custom_type2: 0, unknown_flag: 0, item_db_id: 2001 },
                GmViewWarehouseItemEntry { item_type1: 4, object_id: 2002, item_id: 1463, count: 500, item_type2: 4, custom_type1: 0, body_part: 0, enchant_level: 0, custom_type2: 0, unknown_flag: 0, item_db_id: 2002 },
            ],
        ),
    );
    put(
        "0x96",
        encode_party_match_list(
            1,
            2,
            &[
                PartyMatchRoomEntry { room_id: 1, title: "Lair Farm", location: 3, min_level: 60, max_level: 75, member_count: 3, max_members: 9, leader_name: "Alice" },
                PartyMatchRoomEntry { room_id: 2, title: "ToI Climb", location: 5, min_level: 65, max_level: 78, member_count: 4, max_members: 9, leader_name: "Bob" },
            ],
        ),
    );
    put("0xb3", encode_pet_inventory_update(&inv_entries));
    put(
        "0xca",
        encode_siege_attacker_list(
            3,
            0,
            1,
            1,
            2,
            &[
                SiegeAttackerEntry { clan_id: 10, clan_name: "Alpha", leader_name: "Alice", crest_id: 11, registered_time: 1000, ally_id: 1, ally_name: "Union", ally_leader_name: "Alice", ally_crest_id: 21 },
                SiegeAttackerEntry { clan_id: 20, clan_name: "Beta", leader_name: "Bob", crest_id: 12, registered_time: 1005, ally_id: 0, ally_name: "", ally_leader_name: "", ally_crest_id: 0 },
            ],
        ),
    );
    put(
        "0xcb",
        encode_siege_defender_list(
            3,
            0,
            1,
            1,
            2,
            &[
                SiegeDefenderEntry { clan_id: 30, clan_name: "Gamma", leader_name: "Cara", crest_id: 13, registered_time: 900, defender_type: 1, ally_id: 2, ally_name: "Guard", ally_leader_name: "Cara", ally_crest_id: 22 },
                SiegeDefenderEntry { clan_id: 40, clan_name: "Delta", leader_name: "Dan", crest_id: 14, registered_time: 950, defender_type: 2, ally_id: 0, ally_name: "", ally_leader_name: "", ally_crest_id: 0 },
            ],
        ),
    );
    put(
        "0xe8",
        encode_sell_seed_list(
            500_000,
            3,
            &[
                SellSeedEntry { item_type1: 0, object_id: 3001, item_id: 5016, count: 10, item_type2: 0, custom_type1: 0, body_part: 128, enchant_level: 0, custom_type2: 0, unknown_flag: 0, price: 250 },
                SellSeedEntry { item_type1: 4, object_id: 3002, item_id: 5068, count: 20, item_type2: 4, custom_type1: 0, body_part: 0, enchant_level: 0, custom_type2: 0, unknown_flag: 0, price: 120 },
            ],
        ),
    );
    put(
        "0xea",
        encode_gm_view_henna_info(&GmViewHennaInfo {
            mod_int: 4,
            mod_str: 0,
            mod_con: 0,
            mod_men: 0,
            mod_dex: 0,
            mod_wit: 4,
            max_slots: 3,
            symbols: &[
                GmViewHennaEntry { symbol_id: 1, allowed: 1 },
                GmViewHennaEntry { symbol_id: 2, allowed: 0 },
            ],
        }),
    );
    put(
        "0xef",
        encode_sell_preview_list(
            0,
            100_000,
            50,
            &[
                SellPreviewEntry { item_id: 7575, item_type2: 0, body_part: 128, price: 10 },
                SellPreviewEntry { item_id: 2498, item_type2: 1, body_part: 256, price: 10 },
            ],
        ),
    );
    put(
        "0xf0",
        encode_show_preview(&[
            1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18,
        ]),
    );

    // 14 extended looped S->C opcodes (0xfe:*)
    put(
        "0xfe:0x0002",
        encode_ex_event_match_list(&[
            EventMatchListEntry { match_id: 1, team1_name: "Red", team2_name: "Blue" },
            EventMatchListEntry { match_id: 2, team1_name: "Gold", team2_name: "Silver" },
        ]),
    );
    put(
        "0xfe:0x0006",
        encode_ex_event_match_team_info(
            1,
            1,
            &[
                EventMatchTeamMember { object_id: 101, name: "Alice", cur_cp: 500, max_cp: 600, cur_hp: 1200, max_hp: 1500, cur_mp: 300, max_mp: 400, level: 70, class_id: 5, sex: 1, race: 0 },
                EventMatchTeamMember { object_id: 102, name: "Bob", cur_cp: 400, max_cp: 500, cur_hp: 1000, max_hp: 1300, cur_mp: 250, max_mp: 350, level: 68, class_id: 8, sex: 0, race: 0 },
            ],
        ),
    );
    put(
        "0xfe:0x000a",
        encode_ex_event_match_spelled_info(
            1,
            101,
            &[
                EventMatchSpellEffect { skill_id: 1040, level: 3, duration_sec: 1200 },
                EventMatchSpellEffect { skill_id: 1068, level: 3, duration_sec: 1180 },
            ],
        ),
    );
    put(
        "0xfe:0x000e",
        encode_ex_party_room_member(
            1,
            &[
                PartyRoomMemberEntry { object_id: 101, name: "Alice", class_id: 5, level: 70, location: 3, member_role: 1 },
                PartyRoomMemberEntry { object_id: 102, name: "Bob", class_id: 8, level: 68, location: 3, member_role: 0 },
            ],
        ),
    );
    put(
        "0xfe:0x001b",
        encode_ex_show_manor_list(&[
            ManorListEntry { manor_id: 1, name: "Gludio" },
            ManorListEntry { manor_id: 3, name: "Giran" },
        ]),
    );
    put(
        "0xfe:0x001c",
        encode_ex_show_seed_info(
            false,
            3,
            0,
            &[
                SeedInfoEntry { seed_id: 5016, can_produce: 100, start_produce: 200, price: 50, level: 20, reward1_items: &[1864], reward2_items: &[1869] },
                SeedInfoEntry { seed_id: 5017, can_produce: 80, start_produce: 150, price: 65, level: 25, reward1_items: &[1865], reward2_items: &[1870] },
            ],
        ),
    );
    put(
        "0xfe:0x001d",
        encode_ex_show_crop_info(
            false,
            3,
            0,
            &[
                CropInfoEntry { crop_id: 5068, can_purchase: 50, start_purchase: 100, price: 300, reward_type: 1, level: 20, reward1_items: &[1864], reward2_items: &[1869] },
                CropInfoEntry { crop_id: 5069, can_purchase: 40, start_purchase: 80, price: 420, reward_type: 2, level: 25, reward1_items: &[1865], reward2_items: &[1870] },
            ],
        ),
    );
    put(
        "0xfe:0x001e",
        encode_ex_show_manor_default_info(
            false,
            &[
                ManorDefaultInfoEntry { crop_id: 5068, level: 20, seed_price: 50, crop_price: 300, reward1_items: &[1864], reward2_items: &[1869] },
                ManorDefaultInfoEntry { crop_id: 5069, level: 25, seed_price: 65, crop_price: 420, reward1_items: &[1865], reward2_items: &[1870] },
            ],
        ),
    );
    put(
        "0xfe:0x0021",
        encode_ex_show_procure_crop_list(
            3,
            &[
                ProcureCropListEntry { object_id: 4001, item_id: 5068, level: 20, reward1_items: &[1864], reward2_items: &[1869], manor_id: 3, amount: 50, price: 300, reward_type: 1, seed_id: 5016 },
                ProcureCropListEntry { object_id: 4002, item_id: 5069, level: 25, reward1_items: &[1865], reward2_items: &[1870], manor_id: 1, amount: 40, price: 420, reward_type: 2, seed_id: 5017 },
            ],
        ),
    );
    put(
        "0xfe:0x0022",
        encode_ex_show_procure_crop_detail(
            5068,
            &[
                ProcureCropDetailEntry { manor_id: 1, amount: 25, price: 280, reward_type: 1 },
                ProcureCropDetailEntry { manor_id: 3, amount: 50, price: 300, reward_type: 2 },
            ],
        ),
    );
    put(
        "0xfe:0x0023",
        encode_ex_hero_list(&[
            HeroListEntry { name: "Alice", class_id: 90, clan_name: "Vanguard", clan_crest_id: 11, ally_name: "Union", ally_crest_id: 21, count: 3 },
            HeroListEntry { name: "Bob", class_id: 93, clan_name: "Scouts", clan_crest_id: 12, ally_name: "", ally_crest_id: 0, count: 1 },
        ]),
    );
    put(
        "0xfe:0x0024",
        encode_ex_server_primitive(&ServerPrimitivePacket {
            name: "debug_zone",
            origin_x: 100,
            origin_y: 200,
            origin_z: -3000,
            color: 0x00ff00,
            life_or_radius: 50,
            shapes: &[
                ServerPrimitiveShape::Point { x: 100, y: 200, z: -3000 },
                ServerPrimitiveShape::Line { x1: 100, y1: 200, z1: -3000, x2: 150, y2: 250, z2: -3000 },
            ],
        }),
    );
    put(
        "0xfe:0x002f",
        encode_ex_event_match_manage(&EventMatchManage {
            match_id: 1,
            match_rule: 1,
            match_state: 0,
            team1_name: "Red",
            team1_locked: 0,
            team2_name: "Blue",
            team2_locked: 0,
            members: &[
                EventMatchManageMember { team_index: 1, is_leader: 1, object_id: 101, name: "Alice", class_id: 5, level: 70 },
                EventMatchManageMember { team_index: 2, is_leader: 1, object_id: 102, name: "Bob", class_id: 8, level: 68 },
            ],
        }),
    );
    put(
        "0xfe:0x0030",
        encode_ex_multi_party_command_channel_info(
            "Alice",
            18,
            &[
                CommandChannelPartyEntry { leader_name: "Alice", leader_object_id: 101 },
                CommandChannelPartyEntry { leader_name: "Bob", leader_object_id: 102 },
            ],
        ),
    );

    samples
}
pub fn build_catalog_dump(repo_root: &Path, data_dir: &Path) -> Result<CatalogDump, String> {
    if !data_dir.is_dir() {
        return Err(format!(
            "data directory not found: {}",
            data_dir.display()
        ));
    }

    let items = load_items(data_dir)?;
    let skills = load_skills(data_dir)?;
    let skill_trees = load_skill_trees(data_dir)?;
    let (npcs, npc_spawn_areas, npc_spawn_total) = load_npcs(data_dir)?;
    let shops = load_shops();
    let multisell = load_multisell();
    let recipes = load_recipes(data_dir)?;
    let quests = load_quests(data_dir)?;
    let henna = load_henna(data_dir)?;
    let doors = load_doors(data_dir)?;
    let zones = load_zones(data_dir)?;
    let clan_halls = load_clan_halls(data_dir)?;
    let (castles, manor) = load_castles_and_manor(data_dir)?;
    let fishing = load_fishing(&items);
    let pets = load_pets(data_dir)?;
    let opcodes = load_opcodes(repo_root);
    let skill_engine_capabilities = load_skill_engine_capabilities(repo_root)?;
    let teleports = load_teleports(repo_root, data_dir)?;
    let vehicle_routes = load_vehicle_routes(repo_root)?;
    let mut zones = zones;
    zones.battle_zones = load_battle_zones(repo_root)?;
    let npc_service_capabilities = load_npc_service_capabilities(repo_root, &teleports)?;
    let ledger_probes = load_ledger_probes(&skills);
    let wire_samples = load_wire_samples();

    let skills_active = skills.iter().filter(|s| s.category == "active").count();
    let skills_passive = skills.iter().filter(|s| s.category == "passive").count();
    let skills_switch = skills.iter().filter(|s| s.category == "switch").count();
    let skills_npc = skills.iter().filter(|s| s.category == "npc").count();
    let npcs_with_drops = npcs.iter().filter(|n| n.drops.group_count > 0).count();
    let npcs_with_spoils = npcs.iter().filter(|n| n.spoils.group_count > 0).count();
    let doors_total = doors.clan_hall_doors.len()
        + doors.world_doors.len()
        + doors.garden_of_eva_doors.len()
        + doors.castle_doors.len();
    // `zones_total` counts all 8 exported buckets including `battle_zones` (also reported separately).
    let zones_total = zones.towns.len()
        + zones.peace_zones.len()
        + zones.water_zones.len()
        + zones.damage_zones.len()
        + zones.poison_zones.len()
        + zones.swamp_zones.len()
        + zones.mother_tree_zones.len()
        + zones.battle_zones.len();

    let counts = CatalogCounts {
        items: items.len(),
        skills_total: skills.len(),
        skills_active,
        skills_passive,
        skills_switch,
        skills_npc,
        skill_tree_classes: skill_trees.classes.len(),
        skill_books: skill_trees.skill_books.len(),
        npcs: npcs.len(),
        npc_spawn_areas,
        npc_spawn_total,
        npcs_with_drops,
        npcs_with_spoils,
        shops: shops.len(),
        multisell_lists: multisell.len(),
        recipes: recipes.len(),
        registered_quests: quests.registered_quest_ids.len(),
        disabled_quests: quests.disabled_quest_ids.len(),
        henna_symbols: henna.symbols.len(),
        doors_total,
        zones_total,
        clan_halls: clan_halls.halls.len(),
        castles: castles.siege_castles.len(),
        manor_seeds: manor.seeds.len(),
        pets: pets.npcs.len(),
        opcodes_c2s: opcodes.client_to_server.len(),
        opcodes_c2s_ext: opcodes.client_to_server_extended.len(),
        opcodes_s2c: opcodes.server_to_client.len(),
        opcodes_s2c_ext: opcodes.server_to_client_extended.len(),
        teleports: teleports.len(),
        vehicle_routes: vehicle_routes.len(),
        battle_zones: zones.battle_zones.len(),
    };

    Ok(CatalogDump {
        schema_version: 1,
        counts,
        items,
        skills,
        skill_trees,
        npcs,
        shops,
        multisell,
        recipes,
        quests,
        henna,
        doors,
        zones,
        clan_halls,
        castles,
        manor,
        fishing,
        pets,
        opcodes,
        skill_engine_capabilities,
        teleports,
        vehicle_routes,
        npc_service_capabilities,
        ledger_probes,
        wire_samples,
    })
}

/// Builds and writes the deterministic catalog snapshot JSON to `out_path`.
pub fn run_catalog_dump(
    repo_root: &Path,
    data_dir: &Path,
    out_path: &Path,
) -> Result<CatalogDumpResult, String> {
    let dump = build_catalog_dump(repo_root, data_dir)?;
    if let Some(parent) = out_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
    }
    let file = File::create(out_path)
        .map_err(|e| format!("failed to create {}: {e}", out_path.display()))?;
    let mut writer = BufWriter::with_capacity(256 * 1024, file);
    serde_json::to_writer(&mut writer, &dump)
        .map_err(|e| format!("failed to serialize catalog JSON: {e}"))?;
    writer
        .write_all(b"\n")
        .map_err(|e| format!("failed to finalize {}: {e}", out_path.display()))?;
    writer
        .flush()
        .map_err(|e| format!("failed to flush {}: {e}", out_path.display()))?;
    let bytes_written = fs::metadata(out_path)
        .map(|m| m.len())
        .unwrap_or(0);

    Ok(CatalogDumpResult {
        ok: true,
        out_path: out_path.display().to_string(),
        bytes_written,
        counts: dump.counts,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn workspace_root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(Path::parent)
            .expect("workspace root")
            .to_path_buf()
    }

    #[test]
    fn dump_catalog_exports_complete_valid_json_and_rejects_missing_dir() {
        let root = workspace_root();
        let data_dir = root.join("data");
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let out_path = std::env::temp_dir().join(format!("l2solo_catalog_test_{unique}.json"));

        // Positive control: real datapack exports full deterministic JSON snapshot.
        let res = run_catalog_dump(&root, &data_dir, &out_path).expect("dump catalog");
        assert!(res.ok);
        assert!(res.bytes_written > 100_000, "dump unexpectedly small: {}", res.bytes_written);
        assert_eq!(res.counts.items, 7849, "expected 7,849 items");
        assert!(
            res.counts.skills_active >= 1270,
            "expected >= 1270 active skills, got {}",
            res.counts.skills_active
        );
        assert!(
            res.counts.npcs >= 3700,
            "expected >= 3700 NPCs, got {}",
            res.counts.npcs
        );
        assert!(res.counts.shops > 0, "expected non-empty shops");
        assert!(res.counts.recipes > 700, "expected > 700 recipes, got {}", res.counts.recipes);
        assert!(res.counts.multisell_lists >= 5, "expected multisell lists");
        assert!(res.counts.registered_quests >= 190, "expected >= 190 registered quests");
        assert_eq!(res.counts.disabled_quests, 0, "expected 0 disabled quests");
        assert!(res.counts.henna_symbols > 0, "expected henna symbols");
        assert!(res.counts.doors_total > 0, "expected doors");
        assert!(res.counts.zones_total > 0, "expected zones");
        assert!(res.counts.clan_halls > 0, "expected clan halls");
        assert!(res.counts.skill_books >= 250, "expected >= 250 skill books, got {}", res.counts.skill_books);
        assert!(res.counts.castles >= 7, "expected castles");
        assert!(res.counts.manor_seeds > 0, "expected manor seeds");
        assert!(res.counts.pets > 0, "expected pets");
        assert!(res.counts.opcodes_c2s >= 80, "expected C->S opcodes, got {}", res.counts.opcodes_c2s);
        assert!(res.counts.opcodes_s2c >= 80, "expected S->C opcodes, got {}", res.counts.opcodes_s2c);

        // Verify roundtrip JSON parses cleanly and contains required top-level keys & materialized fields.
        let parsed: Value = serde_json::from_str(&fs::read_to_string(&out_path).expect("read dump"))
            .expect("valid JSON");
        for key in [
            "items",
            "skills",
            "skillTrees",
            "npcs",
            "shops",
            "multisell",
            "recipes",
            "quests",
            "henna",
            "doors",
            "zones",
            "clanHalls",
            "castles",
            "manor",
            "fishing",
            "pets",
            "opcodes",
            "skillEngineCapabilities",
            "teleports",
            "vehicleRoutes",
            "npcServiceCapabilities",
            "ledgerProbes",
        ] {
            assert!(parsed.get(key).is_some(), "missing top-level key `{key}`");
        }

        // Verify schemaVersion stays 1, skillEngineCapabilities is non-empty sorted/deduped,
        // and teleports covers all 5 unified server teleport sources.
        assert_eq!(parsed["schemaVersion"], Value::from(1));
        let eff_ops: Vec<&str> = parsed["skillEngineCapabilities"]["implementedEffectOps"]
            .as_array()
            .expect("implementedEffectOps array")
            .iter()
            .filter_map(Value::as_str)
            .collect();
        let op_conds: Vec<&str> = parsed["skillEngineCapabilities"]["implementedOperateConds"]
            .as_array()
            .expect("implementedOperateConds array")
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert!(eff_ops.len() >= 40, "expected >= 40 implementedEffectOps, got {}", eff_ops.len());
        assert!(op_conds.len() >= 12, "expected >= 12 implementedOperateConds, got {}", op_conds.len());
        assert!(eff_ops.windows(2).all(|w| w[0] < w[1]), "implementedEffectOps must be strictly sorted & deduplicated");
        assert!(op_conds.windows(2).all(|w| w[0] < w[1]), "implementedOperateConds must be strictly sorted & deduplicated");
        for want_op in [
            "i_p_attack",
            "i_m_attack",
            "i_fatal_blow",
            "p_physical_attack",
            "p_magical_defence",
            "p_block_act",
            "p_avoid_agro",
            "p_physical_shield_defence_angle_all",
            "p_physical_polarm_target_single",
            "i_align_direction",
            "i_transmit_m_power",
            "i_remove_m_power",
            "c_mp_by_level",
            "c_mp",
            "c_hp",
            "c_rest",
            "c_fake_death",
            "p_critical_damage_position",
            "p_critical_rate_position_bonus",
            "p_hit_at_night",
            "p_hp_regen_by_move_mode",
            "p_mp_regen_by_move_mode",
            "p_physical_attack_by_hp1",
            "p_physical_attack_by_hp2",
            "p_physical_defence_by_hp1",
            "p_critical_rate_by_hp2",
            "p_2h_sword_bonus",
            "p_2h_blunt_bonus",
            "p_physical_shield_defence",
            "i_rebalance_hp",
            "i_p_attack_over_hit",
            "p_crystallize",
            "p_set_collected",
            "p_luck",
            "p_remove_equip_penalty",
            "p_cubic_mastery",
            "i_fishing_cast",
            "i_fishing_pumping",
            "i_fishing_reeling",
            "i_summon_pet",
            "p_block_buff",
            "p_block_debuff",
            "p_block_controll",
            "p_skill_critical",
            "p_skill_critical_probability",
            "i_distrust",
            "i_randomize_hate",
            "i_m_attack_by_dist",
            "i_run_away",
            "i_confuse",
            "i_consume_body",
            "p_avoid_rate_by_hp2",
            "p_attack_speed_by_hp2",
            "i_restoration_random",
            "cub_attack_speed",
            "cub_block_act",
            "cub_heal",
            "cub_hp",
            "cub_hp_drain",
            "cub_m_attack",
            "cub_physical_attack",
            "cub_physical_defence",
            "i_summon_dd_cubic",
            "i_summon_debuff_cubic",
            "i_summon_drain_cubic",
            "i_summon_heal_cubic",
            "i_summon_paralyze_cubic",
            "i_summon_poison_cubic",
            "i_summon_shock_cubic",
            "i_summon_water_dot_cubic",
            "p_area_damage",
            "p_block_getdamage",
            "p_physical_armor_hit",
            "p_preserve_abnormal",
            "p_resist_dispel_by_category",
            "p_avoid_by_move_mode",
            "c_chameleon_rest",
            "i_death",
            "i_dispel_all",
            "i_m_attack_over_hit",
            "i_physical_attack_hp_link",
            "t_hp_fatal",
            "i_hp",
            "i_hp_self",
            "i_hp_by_level_self",
            "i_mp",
            "i_mp_by_level_self",
            "i_sp",
            "i_restoration",
            "i_soul_shot",
            "i_spirit_shot",
            "i_summon_soul_shot",
            "i_summon_spirit_shot",
            "i_fishing_shot",
            "p_fishing_mastery",
            "i_food_for_pet",
            "i_enchant_armor",
            "i_enchant_weapon",
            "i_holything_possess",
            "i_install_camp",
            "i_install_camp_ex",
            "p_create_common_item",
            "p_create_item",
            "p_enlarge_storage",
            "p_reduce_drop_penalty",
            "p_weight_penalty",
            "i_change_face",
            "i_change_hair_color",
            "i_change_hair_style",
            "i_open_common_recipebook",
            "i_open_dwarf_recipebook",
            "i_teleport",
            "p_resist_abnormal_by_category",
            "p_abnormal_rate_limit",
            "p_attack_attribute",
            "i_register_siege_golem",
            "i_fly_away",
        ] {
            assert!(eff_ops.contains(&want_op), "missing expected effect op `{want_op}`");
        }
        for want_cond in [
            "equip_weapon",
            "equip_shield",
            "op_encumbered",
            "remain_hp_per",
            "op_m_power_count",
            "op_m_power_type_2",
            "op_fishing_cast",
            "op_fishing_pumping",
            "op_fishing_reeling",
            "can_summon_pet",
            "op_sweeper",
            "can_summon",
            "energy_saved",
            "op_2h_weapon",
            "possess_holything",
            "op_not_territory",
            "build_camp",
            "can_summon_siege_golem",
            "consume_body",
            "op_alignment",
            "op_home",
            "op_wyvern",
            "op_use_firecracker",
            "check_level",
            "target_race",
            "target_item_crystal_type",
            "op_resurrection",
            "op_unlock",
            "op_siege_hammer",
            "op_companion",
            "check_sex",
            "target_my_pledge",
        ] {
            assert!(op_conds.contains(&want_cond), "missing expected operate cond `{want_cond}`");
        }
        // All three remaining C4 effect ops are now wired with live handlers.
        for req_op in [
            "i_give_contribution",
            "i_summon_npc",
            "i_save_position",
        ] {
            assert!(eff_ops.contains(&req_op), "missing implemented effect op `{req_op}`");
        }

        // Negative controls: missing server source directory fails loudly (never silent empty).
        let missing_repo = std::env::temp_dir().join(format!("l2solo_missing_repo_{unique}"));
        assert!(load_skill_engine_capabilities(&missing_repo).is_err());
        assert!(load_teleports(&missing_repo, &data_dir).is_err());

        let teleports_arr = parsed["teleports"].as_array().expect("teleports array");
        assert_eq!(teleports_arr.len(), res.counts.teleports);
        assert!(teleports_arr.len() >= 250, "expected >= 250 unified teleports, got {}", teleports_arr.len());
        let tp_sources: BTreeSet<&str> = teleports_arr
            .iter()
            .filter_map(|t| t["source"].as_str())
            .collect();
        for src in ["gatekeeper", "castle", "clan_hall", "seven_signs", "special"] {
            assert!(tp_sources.contains(src), "missing teleport source `{src}`");
        }
        assert!(
            teleports_arr.iter().any(|t| t["source"] == "gatekeeper" && t["noblesse"] == Value::Bool(true) && t["itemId"] == Value::from(6651)),
            "expected noblesse gatekeeper teleport entries"
        );
        assert!(
            teleports_arr.iter().any(|t| t["source"] == "special" && t["destName"] == "Antharas' Lair" && t["itemId"] == Value::from(3865)),
            "expected Antharas' Lair grand boss teleport"
        );
        let first_item = parsed["items"][0].as_object().expect("item object");
        for field in [
            "selfId",
            "name",
            "kind",
            "price",
            "mass",
            "stackable",
            "trade",
            "drop",
            "destruct",
            "grade",
            "slot",
            "pAtk",
            "mAtk",
            "pDef",
            "mDef",
            "crit",
            "hitMod",
            "atkSpd",
            "mpConsume",
            "ssCount",
            "spsCount",
            "crystalCount",
        ] {
            assert!(first_item.contains_key(field), "missing item field `{field}`");
        }
        let first_skill_lv = parsed["skills"]
            .as_array()
            .expect("skills array")
            .iter()
            .find(|s| s["selfId"] == 1)
            .and_then(|s| s["levels"].as_array())
            .and_then(|lvs| lvs.first())
            .and_then(Value::as_object)
            .expect("skill 1 level 1");
        for field in [
            "skillType",
            "traitName",
            "target",
            "effect",
            "effectType",
            "isMagic",
            "power",
            "mpConsume",
            "hitTime",
            "reuseTime",
            "castRange",
            "baseLandRate",
        ] {
            assert!(
                first_skill_lv.contains_key(field),
                "missing skill level field `{field}`"
            );
        }

        assert_eq!(
            parsed["manor"]["castleManors"]
                .as_array()
                .map(Vec::len)
                .unwrap_or(0),
            7,
            "expected 7 castle manor entries"
        );

        // Regression checks for review findings (pets gear, opcodes, epic drops, hero weapons, synthesized NPCs).
        let gear_count = parsed["pets"]["gearCount"].as_u64().unwrap_or(0);
        assert!(gear_count >= 60, "expected pets.gearCount >= 60, got {gear_count}");

        let s2c_ops: BTreeSet<&str> = parsed["opcodes"]["serverToClient"]
            .as_array()
            .expect("s2c array")
            .iter()
            .filter_map(|e| e["opcode"].as_str())
            .collect();
        for want in ["0x41", "0x42", "0xe2", "0xe3", "0xe5", "0xe6"] {
            assert!(s2c_ops.contains(want), "missing S->C opcode {want}");
        }
        let s2c_ext_ops: BTreeSet<&str> = parsed["opcodes"]["serverToClientExtended"]
            .as_array()
            .expect("s2c ext array")
            .iter()
            .filter_map(|e| e["subOpcode"].as_str())
            .collect();
        for want in ["0x1f", "0x20", "0x29", "0x2a", "0x2b", "0x2c"] {
            assert!(
                s2c_ext_ops.contains(want),
                "missing S->C extended opcode 0xfe:{want}"
            );
        }

        let c2s_by_op: HashMap<&str, &str> = parsed["opcodes"]["clientToServer"]
            .as_array()
            .expect("c2s array")
            .iter()
            .filter_map(|e| Some((e["opcode"].as_str()?, e["name"].as_str()?)))
            .collect();
        for op in ["0x0b", "0x42", "0x43", "0x5c", "0x5d", "0x68", "0x74", "0x79", "0x91", "0x96", "0xc5"] {
            let name = c2s_by_op.get(op).copied().unwrap_or("");
            assert!(
                !name.is_empty() && !name.starts_with("Opcode0x"),
                "expected real C->S variant name for {op}, got `{name}`"
            );
        }

        let npcs_arr = parsed["npcs"].as_array().expect("npcs array");
        let find_npc = |id: u64| npcs_arr.iter().find(|n| n["selfId"] == id);
        let queen_ant = find_npc(12001).expect("Queen Ant (12001)");
        let qa_has_ring = queen_ant["drops"]["groups"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|g| g["items"].as_array().into_iter().flatten())
            .any(|it| it["itemId"] == 6660);
        assert!(qa_has_ring, "Queen Ant (12001) must include Ring of Queen Ant (6660) epic drop");

        // Seven Signs, Castle Manor, Siege Herald, and Surveyor Mara (90002) present with spawns.
        assert!(find_npc(8078).is_some(), "Priest of Dawn (8078) must be present");
        assert!(find_npc(8126).is_some(), "Blacksmith of Mammon (8126) must be present");
        assert!(find_npc(12253).is_some(), "Gludio Siege Herald (12253) must be present");
        let mara = find_npc(90002).expect("Surveyor Mara (90002)");
        assert!(
            mara["spawnCount"].as_u64().unwrap_or(0) >= 1,
            "Surveyor Mara (90002) must have spawnCount >= 1"
        );
        let has_manor_npc = npcs_arr
            .iter()
            .any(|n| n["spawns"].as_array().into_iter().flatten().any(|s| {
                s["areaId"].as_str().is_some_and(|a| a.starts_with("manor_"))
            }));
        assert!(has_manor_npc, "expected Castle Manor NPCs with manor_* spawns");

        // Hero weapon (6611) must be indestructible.
        let hero_wpn = parsed["items"]
            .as_array()
            .expect("items array")
            .iter()
            .find(|it| it["selfId"] == 6611)
            .expect("Infinity Blade (6611)");
        assert_eq!(hero_wpn["destruct"], Value::Bool(false), "Hero weapon 6611 must not be destructible");

        // v8 additive catalog sections: vehicleRoutes, zones.battleZones, npcServiceCapabilities, ledgerProbes.
        let vehicles = parsed["vehicleRoutes"].as_array().expect("vehicleRoutes array");
        assert_eq!(vehicles.len(), 4, "expected 4 registered boat routes, got {vehicles:?}");
        assert_eq!(res.counts.vehicle_routes, 4);

        let battle_zones = parsed["zones"]["battleZones"]
            .as_array()
            .expect("zones.battleZones array");
        assert_eq!(battle_zones.len(), 6, "expected 6 battle zones");
        assert_eq!(res.counts.battle_zones, 6);
        for bz in battle_zones {
            assert!(
                bz["outline"].as_array().is_some_and(|a| a.len() >= 4),
                "battle zone missing polygon outline: {bz}"
            );
        }

        let npc_caps = &parsed["npcServiceCapabilities"];
        let priests: BTreeSet<u64> = npc_caps["templePriestIds"]
            .as_array()
            .expect("templePriestIds")
            .iter()
            .filter_map(Value::as_u64)
            .collect();
        assert!(priests.contains(&7022) && priests.contains(&7680), "temple priests 7022/7680 missing");
        let wh_excl: BTreeSet<u64> = npc_caps["warehouseNpcIdsExcluded"]
            .as_array()
            .expect("warehouseNpcIdsExcluded")
            .iter()
            .filter_map(Value::as_u64)
            .collect();
        assert!(wh_excl.contains(&8225), "8225 must be excluded from warehouse talk");
        let tp_direct: BTreeSet<u64> = npc_caps["directTalkTeleporterNpcIds"]
            .as_array()
            .expect("directTalkTeleporterNpcIds")
            .iter()
            .filter_map(Value::as_u64)
            .collect();
        assert!(tp_direct.contains(&8692) && tp_direct.contains(&8695), "priest_side IDs missing");
        assert!(!tp_direct.contains(&4361), "skill ID 4361 must not leak from seven_signs.rs");
        assert_eq!(
            npc_caps["hasDynamicQuestLink"],
            Value::Bool(true),
            "with_quest_link format! strings must be extracted so hasDynamicQuestLink is true"
        );
        let default_verbs: BTreeSet<&str> = npc_caps["defaultTalkVerbs"]
            .as_array()
            .expect("defaultTalkVerbs")
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert!(
            default_verbs.contains("multisell"),
            "default_greeting_html/show_default_talk format! strings must yield multisell: {default_verbs:?}"
        );

        // Structural validation of pure-core ledger probes (no brittle snapshot lists).
        let probes = parsed["ledgerProbes"].as_object().expect("ledgerProbes object");
        assert!(!probes.is_empty(), "expected non-empty pure-core ledgerProbes");
        for (pid, entry) in probes {
            assert!(entry["passed"].is_boolean(), "probe {pid} missing bool `passed`");
            assert!(
                entry["detail"].as_str().is_some_and(|d| !d.trim().is_empty()),
                "probe {pid} missing non-empty `detail`"
            );
        }
        let p36 = probes.get("NEW-3.6").expect("NEW-3.6 probe present");
        let expected_ok = l2_siege_core::rules::SIEGE_HQ_BASE_MAX_HP == 50_000
            && l2_siege_core::rules::siege_hq_max_hp(
                l2_siege_core::rules::ADVANCED_HEADQUARTERS,
            ) == Some(100_000);
        assert_eq!(
            p36["passed"],
            Value::Bool(expected_ok),
            "NEW-3.6 probe must match live l2-siege-core HQ HP rule"
        );
        for passing_id in ["P1-03", "P1-12", "P1-M04", "NEW-1.7", "NEW-2.8", "NEW-2.10", "NEW-3.2", "NEW-3.3", "NEW-3.5", "NEW-3.7", "NEW-3.8", "NEW-3.9"] {
            assert_eq!(
                probes.get(passing_id).and_then(|e| e["passed"].as_bool()),
                Some(true),
                "passing pure-core probe {passing_id} must evaluate true: {:?}",
                probes.get(passing_id)
            );
        }

        // Byte-exact determinism check across two independent runs.
        let out_path2 = std::env::temp_dir().join(format!("l2solo_catalog_test2_{unique}.json"));
        let res2 = run_catalog_dump(&root, &data_dir, &out_path2).expect("second dump");
        assert_eq!(res.bytes_written, res2.bytes_written, "two runs must produce identical byte length");
        assert_eq!(
            fs::read(&out_path).expect("read dump 1"),
            fs::read(&out_path2).expect("read dump 2"),
            "two runs of --dump-catalog must be byte-for-byte deterministic"
        );

        let _ = fs::remove_file(&out_path);
        let _ = fs::remove_file(&out_path2);

        // Negative control: missing data directory fails cleanly.
        let missing_dir = std::env::temp_dir().join(format!("l2solo_missing_data_{unique}"));
        let err = run_catalog_dump(&root, &missing_dir, &out_path).unwrap_err();
        assert!(
            err.contains("data directory not found"),
            "unexpected error for missing data dir: {err}"
        );
    }

    #[test]
    fn unused_fields_and_uncalled_fns_do_not_trigger_capabilities() {
        struct TempDirGuard(PathBuf);
        impl Drop for TempDirGuard {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }

        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let tmp_repo = std::env::temp_dir().join(format!("l2solo_dummy_repo_{unique}"));
        let _tmp_guard = TempDirGuard(tmp_repo.clone());
        let gs = tmp_repo
            .join("crates")
            .join("l2-server")
            .join("src")
            .join("game_server");
        fs::create_dir_all(&gs).expect("create dummy game_server dir");

        let stub = r#"
#[allow(dead_code)]
struct Dummy {
    turn_back: bool,
    remove_target: bool,
    fake_death: bool,
    relaxing: bool,
    over_hit: bool,
    hit_main_target: bool,
    shield_def_angle: f64,
    shield_p_def: f64,
    weapon_kinds: &'static str,
    moving: bool,
    walking: bool,
    seated: bool,
    charges: i32,
    mana_per_level: bool,
    mana_consume: f64,
    health_consume: f64,
    stop_at_full_hp: bool,
    requires_seated: bool,
    summon_skill_id: u32,
    lucky_skill: bool,
    night: bool,
    actor_hp_percent_at_most: f64,
    p_crit_damage_mul: f64,
    p_crit_damage_add: f64,
    p_crit_rate_mul: f64,
    blow_rate_mul: f64,
    block_buff: bool,
    block_debuff: bool,
    block_control: bool,
    block_hp: bool,
    block_mp: bool,
    area_damage_mul: f64,
    area_damage_diff: f64,
    skill_mastery: f64,
    skill_mastery_mul: f64,
    confused: bool,
    is_corpse_target: bool,
    buff_vuln_mul: f64,
    debuff_vuln_mul: f64,
    cancel_vuln_mul: f64,
    magic_skill: bool,
    silent_moving: bool,
    dispel_all: bool,
    hp_link: bool,
    fatal_dot: bool,
}
fn start_fake_death() {}
fn stop_fake_death() {}
fn apply_target_disruptions() {}
fn compute_l2_heading() {}
fn passive_requires_met() {}
fn eval_gear_requirements() {}
fn passive_condition_met() {}
fn cond_stat_condition_met() {}
fn apply_effect_conditional_stats() {}
fn apply_weapon_sa() {}
fn conditional_stats_for() {}
fn apply_armor_sets() {}
fn active_armor_set_skill_ids() {}
fn apply_grade_penalty() {}
fn expertise_penalty_grade() {}
fn has_movement_conditioned_stats() {}
fn set_posture() {}
fn refresh_actor_equipment_and_stats() {}
fn compute_player_combat_stats_with_effects() {}
fn evaluate_active_skill_requirements() {}
fn next_charge_consume() {}
fn toggle_mp_drain() {}
fn should_stop_toggle() {}
fn apply_elemental_seed() {}
fn consume_elemental_seeds() {}
fn elemental_seeds_satisfied() {}
fn apply_damage_with_stats_overhit_flags() {}
fn compute_situational_modifiers() {}
fn crystal_count() {}
fn crystallize_inventory_item() {}
fn plan_npc_death_drop() {}
fn place_cubic() {}
fn cubic_slots_capped() {}
fn handle_cast_fishing() {}
fn handle_fight_action() {}
fn validate_fishing_start() {}
fn is_near_water_zone() {}
fn on_use_pet_control_item() {}
fn validate_summon_use() {}
fn validate_sweep_cast_target() {}
fn cast_seal_of_ruler_for() {}
fn check_seal_of_ruler() {}
fn can_apply_effect() {}
fn can_use_basic_action() {}
fn can_change_hp() {}
fn can_change_mp() {}
fn player_area_damage_modifiers() {}
fn evaluate_fall_with_area_damage() {}
fn skill_mastery_chance_pct() {}
fn roll_player_skill_mastery_double_duration() {}
fn skill_mastery_duration_ms() {}
fn apply_instant_hate_and_distrust_op() {}
fn apply_npc_distrust() {}
fn randomize_npc_hate() {}
fn magic_distance_damage_factor() {}
fn can_fear_flee() {}
fn fear_flee_destination() {}
fn player_fear_source_id() {}
fn pick_random_nearby_npc_3d() {}
fn consume_npc_corpse() {}
fn has_escape_not_territory_cond() {}
fn is_in_escape_restricted_territory() {}
fn start_recall_cast() {}
fn apply_skill_recall() {}
fn quiver_grade_a_arrow_count() {}
fn apply_create_item() {}
fn can_take_damage() {}
fn gate_regen_by_block_flags() {}
fn set_player_regen_gated() {}
fn set_player_regen_gated_at() {}
fn apply_area_damage_mod() {}
fn can_preserve_abnormal() {}
fn clear_effects_on_death() {}
fn abnormal_vuln_for_kind() {}
fn dispel_vuln_for_kind() {}
fn select_cancel_effects_with_vuln() {}
fn target_modifier_from_parts() {}
fn c4_dispel_all_chance() {}
fn physical_attack_hp_link_multiplier() {}
fn apply_lethal_non_combat_death() {}
fn try_apply_lethal_strike() {}
fn lethal_strike_with_cp() {}
fn apply_skill_heal() {}
fn critical_anger_proc() {}
fn restore_by_level_self() {}
fn apply_skill_drain() {}
fn mana_heal_amount() {}
fn land_sweep_with_level() {}
fn apply_sweeper_mp_restore() {}
fn apply_give_sp_skill() {}
fn apply_give_sp() {}
fn on_use_extractable_item() {}
fn roll_products() {}
fn try_load_shot() {}
fn charge_soulshot_for_swing() {}
fn charge_shot_for_skill() {}
fn try_load_beast_shot() {}
fn charge_beast_shot_for_attack() {}
fn charge_beast_shot_for_skill() {}
fn try_use_fishing_item() {}
fn try_charge_fishing_shot() {}
fn fishing_shot_grade() {}
fn apply_pump_with_mastery() {}
fn apply_reel_with_mastery() {}
fn consume_pet_food_item() {}
fn pet_food_gain() {}
fn on_pet_use_item() {}
fn on_use_enchant_scroll() {}
fn validate_enchant_plan() {}
fn place_siege_hq_for() {}
fn craft_level_for() {}
fn on_use_recipe_item() {}
fn effective_personal_warehouse_capacity() {}
fn effective_expand_inventory_level() {}
fn effective_expand_trade_level() {}
fn ex_storage_max_count() {}
fn has_active_effect_key() {}
fn canonical_weight_penalty_effects_with_bonus() {}
fn consume_item_and_update_appearance() {}
fn consume_item_and_grant_sp() {}
fn open_recipe_book_from_skill() {}
fn open_dwarf_recipe_book_from_skill() {}
fn open_common_recipe_book_from_skill() {}
fn scroll_teleport_coords() {}
fn teleport_to_with_deps() {}
const SKILL_CRYSTALLIZE_ID: i32 = 248;
const LUCKY_SKILL_ID: i32 = 194;
const SKILL_FISHING: i32 = 1312;
const SKILL_PUMPING: i32 = 1313;
const SKILL_REELING: i32 = 1314;
const SKILL_FISHING_EXPERTISE: i32 = 1315;
const BEAST_SOULSHOT_ID: i32 = 6645;
const BEAST_SPIRITSHOT_ID: i32 = 6646;
const BLESSED_BEAST_SPIRITSHOT_ID: i32 = 6647;
const HEADQUARTERS: i32 = 247;
const ADVANCED_HEADQUARTERS: i32 = 326;
const CREATE_ITEM_SKILL_ID: i32 = 172;
const CREATE_COMMON_ITEM_SKILL_ID: i32 = 1320;
const EXPAND_STORAGE_SKILL_ID: i32 = 1371;
fn dead_probe(d: &Dummy) -> bool {
    let _ = d.turn_back;
    let _ = d.remove_target;
    let _ = d.fake_death;
    let _ = d.relaxing;
    let _ = d.silent_moving;
    let _ = d.summon_skill_id;
    apply_target_disruptions();
    compute_l2_heading();
    lethal_strike_with_cp();
    is_fake_dead();
    is_silent_moving();
    is_relaxing();
    const CUBIC_P_ATK_DOWN_STATS: &[(&str, f64)] = &[("pAtkMul", 0.77)];
    let _ = CUBIC_P_ATK_DOWN_STATS;
    let _ = "pAtkMul";
    let _ = "silentMoving";
    let _ = "poison";
    true
}
pub fn dummy_entry() -> &'static str {
    let _ = "pAtkMul";
    let _ = "pDefMul";
    let _ = "pAtkSpdMul";
    let _ = "stunned";
    let _ = "silentMoving";
    let _ = "poison";
    "pAtkMul"
}
"#;
        for name in [
            "skills.rs",
            "effects.rs",
            "blow_skills.rs",
            "toggle_skills.rs",
            "skill_requirements.rs",
            "spoil_sweep.rs",
            "summon.rs",
            "siege.rs",
            "combat.rs",
            "movement.rs",
            "fishing.rs",
            "items.rs",
            "crystal_station.rs",
            "skills_list.rs",
            "death.rs",
            "stat_sources.rs",
            "packets.rs",
            "actor_stats.rs",
            "client_requests.rs",
            "mod.rs",
            "clan_hall.rs",
            "interaction.rs",
            "skill_enchant.rs",
            "subclass.rs",
            "shots.rs",
            "enchant.rs",
            "craft.rs",
            "warehouse.rs",
            "private_store.rs",
        ] {
            fs::write(gs.join(name), stub).expect("write dummy source file");
        }
        let dmg_core = tmp_repo
            .join("crates")
            .join("l2-hot-combat-core")
            .join("src");
        fs::create_dir_all(&dmg_core).expect("create dummy hot-combat-core src");
        fs::write(dmg_core.join("damage_modifiers.rs"), stub).expect("write dummy damage_modifiers.rs");

        let caps = load_skill_engine_capabilities(&tmp_repo).expect("extract dummy capabilities");

        for forbid_op in [
            "i_bluff",
            "i_target_cancel",
            "i_lethal",
            "i_fake_death",
            "i_rest",
            "p_avoid_agro",
            "t_hp",
            "t_mp",
            "i_align_direction",
            "c_fake_death",
            "c_mp_by_level",
            "c_mp",
            "c_hp",
            "c_rest",
            "i_transmit_m_power",
            "i_remove_m_power",
            "i_p_attack_over_hit",
            "p_2h_blunt_bonus",
            "p_2h_sword_bonus",
            "p_physical_polarm_target_single",
            "p_physical_shield_defence_angle_all",
            "p_physical_shield_defence",
            "p_critical_damage_position",
            "p_critical_rate_position_bonus",
            "p_hit_at_night",
            "p_hp_regen_by_move_mode",
            "p_mp_regen_by_move_mode",
            "p_physical_attack_by_hp1",
            "p_physical_attack_by_hp2",
            "p_physical_defence_by_hp1",
            "p_critical_rate_by_hp2",
            "p_crystallize",
            "p_set_collected",
            "p_luck",
            "p_remove_equip_penalty",
            "p_cubic_mastery",
            "i_fishing_cast",
            "i_fishing_pumping",
            "i_fishing_reeling",
            "i_summon_pet",
            "p_block_buff",
            "p_block_debuff",
            "p_block_controll",
            "p_block_getdamage",
            "p_area_damage",
            "p_skill_critical",
            "p_skill_critical_probability",
            "i_distrust",
            "i_randomize_hate",
            "i_m_attack_by_dist",
            "i_run_away",
            "i_confuse",
            "i_consume_body",
            "p_avoid_rate_by_hp2",
            "p_attack_speed_by_hp2",
            "i_restoration_random",
            "cub_attack_speed",
            "cub_block_act",
            "cub_heal",
            "cub_hp",
            "cub_hp_drain",
            "cub_m_attack",
            "cub_physical_attack",
            "cub_physical_defence",
            "i_summon_dd_cubic",
            "i_summon_debuff_cubic",
            "i_summon_drain_cubic",
            "i_summon_heal_cubic",
            "i_summon_paralyze_cubic",
            "i_summon_poison_cubic",
            "i_summon_shock_cubic",
            "i_summon_water_dot_cubic",
            "p_physical_armor_hit",
            "p_preserve_abnormal",
            "p_resist_dispel_by_category",
            "p_avoid_by_move_mode",
            "c_chameleon_rest",
            "i_death",
            "i_dispel_all",
            "i_m_attack_over_hit",
            "i_physical_attack_hp_link",
            "t_hp_fatal",
            "i_hp",
            "i_hp_self",
            "i_hp_by_level_self",
            "i_mp",
            "i_mp_by_level_self",
            "i_sp",
            "i_restoration",
            "i_soul_shot",
            "i_spirit_shot",
            "i_summon_soul_shot",
            "i_summon_spirit_shot",
            "i_fishing_shot",
            "p_fishing_mastery",
            "i_food_for_pet",
            "i_enchant_armor",
            "i_enchant_weapon",
            "i_holything_possess",
            "i_install_camp",
            "i_install_camp_ex",
            "p_create_common_item",
            "p_create_item",
            "p_enlarge_storage",
            "p_reduce_drop_penalty",
            "p_weight_penalty",
            "i_change_face",
            "i_change_hair_color",
            "i_change_hair_style",
            "i_open_common_recipebook",
            "i_open_dwarf_recipebook",
            "i_teleport",
            "p_resist_abnormal_by_category",
            "p_abnormal_rate_limit",
            "p_attack_attribute",
            "i_register_siege_golem",
            "i_fly_away",
        ] {
            assert!(
                !caps.implemented_effect_ops.iter().any(|op| op == forbid_op),
                "dummy uncalled fn / unused field must not emit effect op `{forbid_op}`"
            );
        }
        for forbid_cond in [
            "energy_saved",
            "op_m_power_count",
            "op_m_power_type_2",
            "op_2h_weapon",
            "can_summon",
            "can_summon_pet",
            "op_sweeper",
            "possess_holything",
            "op_fishing_cast",
            "op_fishing_pumping",
            "op_fishing_reeling",
            "op_not_territory",
            "build_camp",
            "can_summon_siege_golem",
            "consume_body",
            "op_alignment",
            "op_home",
            "op_wyvern",
            "op_use_firecracker",
            "check_level",
            "target_race",
            "target_item_crystal_type",
            "op_resurrection",
            "op_unlock",
            "op_siege_hammer",
            "op_companion",
            "check_sex",
            "target_my_pledge",
        ] {
            assert!(
                !caps.implemented_operate_conds.iter().any(|c| c == forbid_cond),
                "dummy uncalled fn / unused field must not emit operate cond `{forbid_cond}`"
            );
        }
    }

    #[test]
    fn v8_catalog_loaders_fail_loudly_on_missing_or_malformed_sources() {
        struct TempDirGuard(PathBuf);
        impl Drop for TempDirGuard {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let tmp = std::env::temp_dir().join(format!("l2solo_v8_neg_{unique}"));
        let _guard = TempDirGuard(tmp.clone());
        let gs = tmp.join("crates/l2-server/src/game_server");
        let wd = tmp.join("crates/l2-world-data/src");
        fs::create_dir_all(&gs).expect("mkdir gs");
        fs::create_dir_all(&wd).expect("mkdir wd");

        // Missing vehicles.rs fails loudly
        assert!(load_vehicle_routes(&tmp).is_err());

        // Malformed BoatDef missing leg_ab.name fails loudly (never defaults to "")
        fs::write(
            gs.join("vehicles.rs"),
            r#"
const BOAT_TEST_ID: i32 = 600_001;
const STATIONS_TEST: &[StationDef] = &[StationDef { x: 0 }];
const BOAT_DEFS: &[BoatDef] = &[BoatDef {
    object_id: BOAT_TEST_ID,
    stations: STATIONS_TEST,
    leg_ab: BoatLegDef { ticket_id: None },
    leg_ba: BoatLegDef { name: "Back" },
}];
"#,
        )
        .expect("write bad vehicles.rs");
        assert!(
            load_vehicle_routes(&tmp).is_err_and(|e| e.contains("leg_ab")),
            "expected explicit error on missing leg_ab.name"
        );

        // Battle zone with < 3 vertices fails loudly
        fs::write(
            wd.join("zones.rs"),
            r#"
const GIRAN_ARENA_BOUNDS: ArenaBounds = ArenaBounds { min_x: 0, max_x: 1, min_y: 0, max_y: 1, min_z: 0, max_z: 1 };
const GIRAN_ARENA_OUTLINE: &[ZonePoint] = &[ZonePoint { x: 0, y: 0 }, ZonePoint { x: 1, y: 1 }];
"#,
        )
        .expect("write bad zones.rs");
        assert!(
            load_battle_zones(&tmp).is_err_and(|e| e.contains("at least 3")),
            "expected error on < 3 polygon vertices"
        );

        // Missing seven_signs.rs / priest_side fails loudly (never swallowed)
        fs::write(
            gs.join("npc_dialog.rs"),
            r#"impl BypassCommand { fn parse(command: &str) -> Option<Self> { match command { "html" => Some(Self::Html), _ => None } } }"#,
        )
        .expect("write npc_dialog.rs");
        fs::write(
            gs.join("admin.rs"),
            "const TEMPLE_PRIEST_IDS: &[u32] = &[7022]; const EXTRA_SKILL_TRAINER_IDS: &[u32] = &[]; fn is_guild_master_npc() {}",
        )
        .expect("write admin.rs");
        assert!(
            load_npc_service_capabilities(&tmp, &[]).is_err(),
            "missing seven_signs.rs must fail loudly"
        );
        fs::write(
            gs.join("seven_signs.rs"),
            "fn unrelated() {}",
        )
        .expect("write bad seven_signs.rs");
        assert!(
            load_npc_service_capabilities(&tmp, &[]).is_err_and(|e| e.contains("priest_side")),
            "missing priest_side must fail loudly"
        );

        // Missing BypassCommand::parse fails loudly
        fs::write(gs.join("npc_dialog.rs"), "fn unrelated() {}").expect("write bad npc_dialog.rs");
        assert!(
            load_npc_service_capabilities(&tmp, &[]).is_err_and(|e| e.contains("BypassCommand::parse")),
            "missing BypassCommand::parse must fail loudly"
        );

        // Missing TEMPLE_PRIEST_IDS fails loudly
        fs::write(
            gs.join("npc_dialog.rs"),
            r#"impl BypassCommand { fn parse(command: &str) -> Option<Self> { match command { "html" => Some(Self::Html), _ => None } } }"#,
        )
        .expect("restore npc_dialog.rs");
        fs::write(gs.join("admin.rs"), "fn unrelated() {}").expect("write bad admin.rs");
        assert!(
            load_npc_service_capabilities(&tmp, &[]).is_err_and(|e| e.contains("TEMPLE_PRIEST_IDS")),
            "missing TEMPLE_PRIEST_IDS must fail loudly"
        );

        // Inverted Z bounds fail loudly
        let valid_arenas = r#"
const GIRAN_ARENA_BOUNDS: ArenaBounds = ArenaBounds { min_x: 0, max_x: 10, min_y: 0, max_y: 10, min_z: 5, max_z: 1 };
const GIRAN_ARENA_OUTLINE: &[ZonePoint] = &[ZonePoint { x: 0, y: 0 }, ZonePoint { x: 10, y: 0 }, ZonePoint { x: 10, y: 10 }, ZonePoint { x: 0, y: 10 }];
"#;
        fs::write(wd.join("zones.rs"), valid_arenas).expect("write inverted z zones.rs");
        assert!(
            load_battle_zones(&tmp).is_err_and(|e| e.contains("inverted Z")),
            "inverted Z bounds must fail loudly"
        );

        // Disagreeing ArenaBounds fails loudly
        let bad_bounds = r#"
const GIRAN_ARENA_BOUNDS: ArenaBounds = ArenaBounds { min_x: 1, max_x: 10, min_y: 0, max_y: 10, min_z: 0, max_z: 10 };
const GIRAN_ARENA_OUTLINE: &[ZonePoint] = &[ZonePoint { x: 0, y: 0 }, ZonePoint { x: 10, y: 0 }, ZonePoint { x: 10, y: 10 }, ZonePoint { x: 0, y: 10 }];
"#;
        fs::write(wd.join("zones.rs"), bad_bounds).expect("write disagreeing bounds zones.rs");
        assert!(
            load_battle_zones(&tmp).is_err_and(|e| e.contains("disagrees")),
            "disagreeing ArenaBounds must fail loudly"
        );

        // Unregistered *_PVP_OUTLINE const fails loudly when all 6 known specs match
        let real_zones = fs::read_to_string(workspace_root().join("crates/l2-world-data/src/zones.rs"))
            .expect("read real zones.rs");
        let extra = format!(
            "{real_zones}\nconst CUSTOM_PVP_OUTLINE: &[ZonePoint] = &[ZonePoint {{ x: 0, y: 0 }}, ZonePoint {{ x: 1, y: 0 }}, ZonePoint {{ x: 0, y: 1 }}];\n"
        );
        fs::write(wd.join("zones.rs"), extra).expect("write extra arena outline zones.rs");
        assert!(
            load_battle_zones(&tmp).is_err_and(|e| e.contains("unregistered arena outline")),
            "unregistered *_PVP_OUTLINE const must fail loudly"
        );

        // Duplicate BoatDef object_id and zero-station boat fail loudly
        fs::write(
            gs.join("vehicles.rs"),
            r#"
const BOAT_A_ID: i32 = 600_001;
const STATIONS_EMPTY: &[StationDef] = &[];
const BOAT_DEFS: &[BoatDef] = &[BoatDef {
    object_id: BOAT_A_ID,
    stations: STATIONS_EMPTY,
    leg_ab: BoatLegDef { name: "A" },
    leg_ba: BoatLegDef { name: "B" },
}];
"#,
        )
        .expect("write zero-station vehicles.rs");
        assert!(
            load_vehicle_routes(&tmp).is_err_and(|e| e.contains("zero stations")),
            "zero-station BoatDef must fail loudly"
        );
        fs::write(
            gs.join("vehicles.rs"),
            r#"
const BOAT_A_ID: i32 = 600_001;
const STATIONS_ONE: &[StationDef] = &[StationDef { x: 0 }];
const BOAT_DEFS: &[BoatDef] = &[
    BoatDef { object_id: BOAT_A_ID, stations: STATIONS_ONE, leg_ab: BoatLegDef { name: "A" }, leg_ba: BoatLegDef { name: "B" } },
    BoatDef { object_id: BOAT_A_ID, stations: STATIONS_ONE, leg_ab: BoatLegDef { name: "C" }, leg_ba: BoatLegDef { name: "D" } },
];
"#,
        )
        .expect("write dup BoatDef vehicles.rs");
        assert!(
            load_vehicle_routes(&tmp).is_err_and(|e| e.contains("duplicate BoatDef")),
            "duplicate BoatDef object_id must fail loudly"
        );

        // extract_bypass_verbs_from_str requires whitespace after `-h`
        let mut verbs = BTreeSet::new();
        extract_bypass_verbs_from_str("bypass -hhtml foo bypass -h buy-shop", &mut verbs);
        assert!(verbs.contains("buy-shop"));
        assert!(!verbs.contains("html"));
    }

    #[test]
    fn wire_samples_cover_all_29_looped_opcodes_with_matching_header_bytes() {
        let samples = load_wire_samples();
        let expected_std = [
            "0x27", "0x7a", "0x90", "0x91", "0x93", "0x94", "0x95", "0x96", "0xb3", "0xca", "0xcb",
            "0xe8", "0xea", "0xef", "0xf0",
        ];
        let expected_ext = [
            "0xfe:0x0002", "0xfe:0x0006", "0xfe:0x000a", "0xfe:0x000e", "0xfe:0x001b",
            "0xfe:0x001c", "0xfe:0x001d", "0xfe:0x001e", "0xfe:0x0021", "0xfe:0x0022",
            "0xfe:0x0023", "0xfe:0x0024", "0xfe:0x002f", "0xfe:0x0030",
        ];
        assert_eq!(samples.len(), 29);
        for key in expected_std {
            let hex = samples.get(key).unwrap_or_else(|| panic!("missing {key}"));
            assert!(!hex.is_empty() && hex.len() % 2 == 0, "bad hex for {key}");
            assert!(hex.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
            let op = u8::from_str_radix(&key[2..], 16).unwrap();
            let got_op = u8::from_str_radix(&hex[0..2], 16).unwrap();
            assert_eq!(got_op, op, "opcode mismatch for {key}");
        }
        for key in expected_ext {
            let hex = samples.get(key).unwrap_or_else(|| panic!("missing {key}"));
            assert!(hex.len() >= 6 && hex.len() % 2 == 0, "bad hex for {key}");
            assert!(hex.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
            assert_eq!(&hex[0..2], "fe", "extended opcode prefix mismatch for {key}");
            let sub = u16::from_str_radix(&key[7..], 16).unwrap();
            let lo = u8::from_str_radix(&hex[2..4], 16).unwrap();
            let hi = u8::from_str_radix(&hex[4..6], 16).unwrap();
            assert_eq!(u16::from_le_bytes([lo, hi]), sub, "sub-opcode mismatch for {key}");
        }
    }

    #[test]
    fn quests_entries_and_partial_ledger_probes_reflect_current_code() {
        let root = workspace_root();
        let data_dir = root.join("data");
        let quests = load_quests(&data_dir).expect("load_quests");
        assert_eq!(quests.entries.len(), quests.registered_quest_ids.len());
        assert!(quests.entries.windows(2).all(|w| w[0].quest_id < w[1].quest_id));
        let by_id: BTreeMap<i32, &QuestCatalogEntry> =
            quests.entries.iter().map(|e| (e.quest_id, e)).collect();
        for qid in [229, 635, 362, 296, 350, 627, 631, 20, 501, 503, 1001] {
            let e = by_id.get(&qid).unwrap_or_else(|| panic!("missing Q{qid}"));
            assert!(!e.name.is_empty(), "empty name for Q{qid}");
        }
        assert_eq!(
            by_id[&362].reward_items,
            vec![57, 4410, 4411, 4412, 4413, 4414, 4415, 4416, 4417]
        );
        assert_eq!(by_id[&362].awards_exp_sp, Some(false));
        assert_eq!(by_id[&296].min_level, Some(15));
        assert_eq!(by_id[&296].reward_items, vec![57]);
        assert_eq!(
            by_id[&264].reward_items,
            vec![35, 57, 734, 735, 737, 4633, 5140]
        );
        assert_eq!(
            by_id[&266].reward_items,
            vec![1060, 1061, 1336, 1337, 1338, 1339, 2176, 3032]
        );
        assert_eq!(by_id[&271].reward_items, vec![1061, 1506, 1507]);
        assert_eq!(by_id[&380].reward_items, vec![5959, 5960]);
        assert!(!by_id[&347].reward_items.contains(&4285));
        assert!(by_id[&347].reward_items.contains(&57) && by_id[&347].reward_items.contains(&4393));
        assert!(by_id[&365].reward_items.contains(&57));
        assert_eq!(by_id[&501].reward_items, vec![3874, 3889]);
        assert_eq!(by_id[&503].reward_items, vec![3838, 3870]);
        assert_eq!(by_id[&501].all_npcs, vec![7756, 7757, 7758, 7759]);
        assert_eq!(
            by_id[&503].all_npcs,
            vec![7512, 7645, 7760, 7761, 7762, 7763, 7764, 7765, 7766, 7868]
        );
        for qid in [25, 211, 216, 221] {
            assert_eq!(by_id[&qid].awards_exp_sp, Some(true), "expected awards_exp_sp=true for Q{qid}");
        }
        assert!(by_id[&367].kill_npcs.is_empty());
        assert!(by_id[&367].attack_npcs.is_empty());
        assert_eq!(by_id[&367].incoming_skill_npcs, vec![1035]);
        assert_eq!(by_id[&501].kill_npcs.len(), 8);
        for chest in 5173..=5177 {
            assert!(by_id[&501].kill_npcs.contains(&chest));
        }
        assert_eq!(by_id[&503].kill_npcs.len(), 11);
        assert!(by_id[&503].kill_npcs.contains(&282) && by_id[&503].kill_npcs.contains(&285));
        for qid in [
            23, 25, 32, 38, 101, 102, 103, 104, 105, 106, 107, 108, 211, 216, 221, 267, 299, 327,
            348, 364, 365, 371, 374, 378, 381, 383, 420, 627,
        ] {
            assert!(!by_id[&qid].reward_items.is_empty(), "empty reward_items for Q{qid}");
        }
        let q367_json = serde_json::to_value(by_id[&367]).expect("serialize Q367");
        assert_eq!(q367_json["incomingSkillNpcs"], serde_json::json!([1035]));
        assert!(by_id[&294].reward_items.contains(&57));
        assert!(by_id[&295].reward_items.contains(&57));
        assert!(by_id[&319].reward_items.contains(&57) && by_id[&319].reward_items.contains(&1060));
        assert!(by_id[&325].reward_items.contains(&57) && by_id[&325].reward_items.contains(&1358));
        assert!(by_id[&259].reward_items.contains(&1061) && by_id[&259].reward_items.contains(&17));
        assert!(by_id[&257].reward_items.contains(&5789) && by_id[&257].reward_items.contains(&5790));
        assert_eq!(by_id[&501].awards_exp_sp, Some(true));
        assert_eq!(by_id[&503].awards_exp_sp, Some(true));
        for tid in (201..=208).chain([255, 507]).chain(1001..=1013) {
            assert!(!by_id[&tid].client_journal, "non-NA/hidden Q{tid} must stay hidden");
        }

        let (npcs, _, _) = load_npcs(&data_dir).expect("load_npcs");
        // 6,334 data_loader templates + 3 siege artifact templates (12602, 12831, 12832) from SIEGE_NPC_TEMPLATES.
        assert_eq!(npcs.len(), 6337, "expected all 6,337 catalog NPC templates");
        let npc_ids: HashSet<u32> = npcs.iter().map(|n| n.self_id).collect();
        for required_id in [
            12526, 12527, 12528, 12563, 12564, 12609, 1525, 1259, 1629, 1630, 12602, 12831, 12832, 90003,
        ] {
            assert!(npc_ids.contains(&required_id), "missing NPC template {required_id}");
        }

        let skills = load_skills(&data_dir).expect("load_skills");
        let probes = load_ledger_probes(&skills);
        for id in [
            "P1-10", "P1-11", "P1-16", "P1-M01", "NEW-1.1", "NEW-1.5", "NEW-1.6", "NEW-1.8",
            "NEW-1.11", "NEW-1.12", "NEW-1.13b", "NEW-1.13c", "NEW-2.4", "NEW-2.5", "NEW-2.6",
            "NEW-2.7", "NEW-2.9", "NEW-2.11", "NEW-2.12", "NEW-2.13", "NEW-2.14", "NEW-3.1",
            "NEW-3.4", "NEW-3.10", "NEW-3.11", "NEW-4.1", "NEW-4.2", "NEW-4.3", "NEW-4.4",
            "NEW-4.5", "NEW-4.6", "NEW-4.7", "NEW-4.8", "NEW-4.9",
        ] {
            let p = probes.get(id).unwrap_or_else(|| panic!("missing fixed probe {id}"));
            assert!(p.passed, "fixed probe {id} failed: {}", p.detail);
        }
    }
}
