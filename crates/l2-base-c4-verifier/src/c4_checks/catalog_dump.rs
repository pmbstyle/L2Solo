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

use serde::Serialize;
use serde_json::Value;

use l2_c4_protocol::game_requests::{decode_game_request, GameRequest, RequestDecodeError};
use l2_c4_rules_core::{
    condition_flags_hold, COND_HP_PCT_AT_MOST, COND_MOVING, COND_NIGHT, COND_NOT_SEATED,
    COND_SEATED, COND_WALKING,
};
use l2_clan_core::clan_hall::clan_hall_teleport_destinations;
use l2_hot_combat_core::effects::{EffectImpairments, EffectStatModifiers};
use l2_items_core::dual_swords;
use l2_items_core::eligibility::{is_destroyable_item, is_droppable_item, is_tradeable_item};
use l2_items_core::fishing::{
    FISHING_ROD_IDS, FISHING_SHOT_IDS, FISHING_SHOT_SKILL_IDS, SKILL_FISHING,
    SKILL_FISHING_EXPERTISE, SKILL_PUMPING, SKILL_REELING,
};
use l2_items_core::multisell::{
    self, ALEXANDRIA_NPC_ID, BLACKSMITH_D_EXCHANGE_LIST_ID, GALLADUCCI_NPC_ID, SANTA_NPC_ID,
};
use l2_items_core::npc_shop_buy_lists_data::{ALL_LISTS, NPC_SHOPS};
use l2_items_core::recipe_items::parse_recipes_csv;
use l2_quest_core::beginner_defs;
use l2_quest_core::forest_watch;
use l2_quest_core::low_level_defs;
use l2_quest_core::mid_quest;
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
];

const NPC_SPAWN_FILES: &[&str] = &[
    "spawns.json",
    "c4_mobius_monsters.json",
    "c4_low_level_raid_bosses.json",
    "c4_raid_bosses.json",
    "c4_quest_content.json",
    "c4_quest_600_spawns.json",
    "clan_halls.json",
    "c4_heine.json",
    "c4_goddard_rune.json",
    "c4_symbol_makers.json",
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
    (8101, 82688, 209216, -5432),
    (8109, 83440, 209216, -5432),
    (8102, 171936, -17600, -4896),
    (8110, 172649, -17599, -4896),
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

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuestsDump {
    pub registered_quest_ids: Vec<i32>,
    pub disabled_quest_ids: Vec<i32>,
    pub disabled_reasons: BTreeMap<i32, String>,
    pub recipe_quest_catalog_ids: Vec<i32>,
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
                magic_level: sem.magic_level.or(raw_magic_level),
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
        radius: 8.0,
        height: 25.0,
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

    let mut ingest_areas = |areas: &[Value]| {
        for area in areas {
            area_count += 1;
            let area_id = val_str(area.get("selfId"));
            let Some(spawns) = area.get("spawns").and_then(Value::as_array) else {
                continue;
            };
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
                total_spawned += count_add;
                by_npc.entry(npc_id).or_default().push(NpcSpawnEntryDump {
                    area_id: area_id.clone(),
                    total,
                    respawn_sec,
                    period,
                    coords,
                });
            }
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
            respawn_sec: 15,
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
    if let Some(gb) =
        read_json_value_optional(&data_dir.join("RaidBoss").join("c4_grand_bosses.json"))?
    {
        if let Some(ambient) = gb.get("ambientSpawns").and_then(Value::as_array) {
            if !ambient.is_empty() {
                area_count += 1;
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
                }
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
                if range.is_finite() {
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
                        synthetic_npc_dump(
                            npc_id,
                            &name,
                            &title,
                            npc_kind,
                            &spawns_map,
                            &rewards_map,
                        )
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
    let mut list_ids: BTreeSet<u32> = BTreeSet::new();
    list_ids.insert(BLACKSMITH_D_EXCHANGE_LIST_ID);
    list_ids.insert(GALLADUCCI_NPC_ID);
    list_ids.insert(ALEXANDRIA_NPC_ID);
    list_ids.insert(SANTA_NPC_ID);
    for st in dual_swords::STATIONS {
        if let Ok(id) = u32::try_from(st.npc_id) {
            list_ids.insert(id);
        }
    }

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

pub(crate) fn load_quests(data_dir: &Path) -> Result<QuestsDump, String> {
    let mut registered: BTreeSet<i32> = BTreeSet::new();
    for def in beginner_defs::definitions()
        .iter()
        .chain(low_level_defs::definitions().iter())
    {
        if disabled_reason(def.id).is_none() {
            registered.insert(def.id);
        }
    }
    for ch in forest_watch::CHAPTERS {
        if disabled_reason(ch.id).is_none() {
            registered.insert(ch.id);
        }
    }
    for &id in CLAN_QUEST_IDS {
        if disabled_reason(id).is_none() {
            registered.insert(id);
        }
    }
    for id in scripted::all_ids()
        .into_iter()
        .chain(mid_quest::all_ids())
        .chain(second_prof::all_ids())
    {
        if disabled_reason(id).is_none() {
            registered.insert(id);
        }
    }
    for &id in RECIPE_CONTRACT_QUEST_IDS {
        if disabled_reason(id).is_none() {
            registered.insert(id);
        }
    }
    if disabled_reason(third_profession::QUEST_ID).is_none() {
        registered.insert(third_profession::QUEST_ID);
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
    let peace_zones = town_doc
        .as_ref()
        .and_then(|v| v.get("peaceZones").and_then(Value::as_array).cloned())
        .unwrap_or_default();

    let read_zones_key = |fname: &str| -> Result<Vec<Value>, String> {
        Ok(read_json_value_optional(&world_dir.join(fname))?
            .and_then(|v| v.get("zones").and_then(Value::as_array).cloned())
            .unwrap_or_default())
    };

    Ok(ZonesDump {
        towns,
        peace_zones,
        water_zones: read_zones_key("c4_water_zones.json")?,
        damage_zones: read_zones_key("c4_damage_zones.json")?,
        poison_zones: read_zones_key("c4_poison_zones.json")?,
        swamp_zones: read_zones_key("c4_swamp_zones.json")?,
        mother_tree_zones: read_zones_key("c4_mother_tree_zones.json")?,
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

fn syn_expr_u32(expr: &syn::Expr) -> Option<u32> {
    syn_expr_i64(expr).and_then(|v| u32::try_from(v).ok())
}

fn syn_expr_i32(expr: &syn::Expr) -> Option<i32> {
    syn_expr_i64(expr).and_then(|v| i32::try_from(v).ok())
}

fn syn_expr_bool(expr: &syn::Expr) -> Option<bool> {
    match unwrap_syn_expr(expr) {
        syn::Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Bool(lb),
            ..
        }) => Some(lb.value),
        _ => None,
    }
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
    field_names: BTreeSet<String>,
}

/// Parses a full Rust source file with `syn::parse_file` and collects matched string
/// literals, identifiers, and field names strictly from non-`#[cfg(test)]` AST nodes.
fn extract_non_test_ast_symbols(path: &Path) -> Result<NonTestAstSymbols, String> {
    let raw = fs::read_to_string(path)
        .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    let parsed = syn::parse_file(&raw)
        .map_err(|e| format!("failed to parse {}: {e}", path.display()))?;
    let mut out = NonTestAstSymbols::default();
    struct AstCollector<'a>(&'a mut NonTestAstSymbols);
    impl<'ast> syn::visit::Visit<'ast> for AstCollector<'_> {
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
            syn::visit::visit_item(self, item);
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
            syn::visit::visit_impl_item(self, item);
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

        fn visit_item_fn(&mut self, f: &'ast syn::ItemFn) {
            self.0.idents.insert(f.sig.ident.to_string());
            syn::visit::visit_item_fn(self, f);
        }

        fn visit_impl_item_fn(&mut self, f: &'ast syn::ImplItemFn) {
            self.0.idents.insert(f.sig.ident.to_string());
            syn::visit::visit_impl_item_fn(self, f);
        }

        fn visit_field(&mut self, field: &'ast syn::Field) {
            if let Some(ident) = &field.ident {
                let s = ident.to_string();
                self.0.field_names.insert(s.clone());
                self.0.idents.insert(s);
            }
            syn::visit::visit_field(self, field);
        }

        fn visit_member(&mut self, member: &'ast syn::Member) {
            if let syn::Member::Named(ident) = member {
                let s = ident.to_string();
                self.0.field_names.insert(s.clone());
                self.0.idents.insert(s);
            }
            syn::visit::visit_member(self, member);
        }

        fn visit_path_segment(&mut self, seg: &'ast syn::PathSegment) {
            self.0.idents.insert(seg.ident.to_string());
            syn::visit::visit_path_segment(self, seg);
        }

        fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
            self.0.idents.insert(call.method.to_string());
            syn::visit::visit_expr_method_call(self, call);
        }

        fn visit_lit_str(&mut self, lit: &'ast syn::LitStr) {
            self.0.all_str_lits.insert(lit.value());
        }

        fn visit_arm(&mut self, arm: &'ast syn::Arm) {
            collect_str_lits_from_pat(&arm.pat, &mut self.0.matched_str_lits);
            syn::visit::visit_arm(self, arm);
        }

        fn visit_expr_binary(&mut self, node: &'ast syn::ExprBinary) {
            if matches!(node.op, syn::BinOp::Eq(_) | syn::BinOp::Ne(_)) {
                if let Some(s) = syn_expr_str(&node.right) {
                    self.0.matched_str_lits.insert(s);
                }
                if let Some(s) = syn_expr_str(&node.left) {
                    self.0.matched_str_lits.insert(s);
                }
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
                            self.0.matched_str_lits.insert(val.to_string());
                            self.0.all_str_lits.insert(val.to_string());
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
    let mut collector = AstCollector(&mut out);
    syn::visit::visit_file(&mut collector, &parsed);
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
    let mut ast = NonTestAstSymbols::default();
    for file_name in [
        "skills.rs",
        "effects.rs",
        "blow_skills.rs",
        "toggle_skills.rs",
        "skill_requirements.rs",
        "spoil_sweep.rs",
        "summon.rs",
        "siege.rs",
    ] {
        let sym = extract_non_test_ast_symbols(&server_gs.join(file_name))?;
        ast.matched_str_lits.extend(sym.matched_str_lits);
        ast.all_str_lits.extend(sym.all_str_lits);
        ast.idents.extend(sym.idents);
        ast.field_names.extend(sym.field_names);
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
        ("balanceLife", &["i_balance_life"]),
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

    // Verified special active/toggle handlers wired in l2-server (exact AST idents/fields/literals).
    if ast.field_names.contains("turn_back") {
        effect_ops.insert("i_bluff".to_string());
    }
    if ast.field_names.contains("remove_target") {
        effect_ops.insert("i_target_cancel".to_string());
    }
    if ast.idents.contains("lethal_strike") || ast.idents.contains("lethal_strike_with_cp") {
        effect_ops.insert("i_lethal".to_string());
    }
    if ast.field_names.contains("fake_death") || ast.idents.contains("is_fake_dead") {
        effect_ops.insert("i_fake_death".to_string());
        effect_ops.insert("p_passive".to_string());
    }
    if ast.idents.contains("is_silent_moving")
        || ast.field_names.contains("silent_moving")
        || ast.all_str_lits.contains("silentMoving")
    {
        effect_ops.insert("p_avoid_agro".to_string());
    }
    if ast.field_names.contains("relaxing") || ast.idents.contains("is_relaxing") {
        effect_ops.insert("i_rest".to_string());
    }
    if ast.field_names.contains("mana_dot") || ast.field_names.contains("mana_hot") {
        effect_ops.insert("t_mp".to_string());
    }
    if ast.field_names.contains("dot") || ast.field_names.contains("hot") {
        effect_ops.insert("t_hp".to_string());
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
    if ast.idents.contains("weight_penalty_blocks_combat_for") {
        operate_conds.insert("op_encumbered".to_string());
    }
    if ast.field_names.contains("max_charges") {
        operate_conds.insert("op_energy_max".to_string());
    }
    if ast.idents.contains("bow_skill_arrow_item") {
        operate_conds.insert("op_arrow_consume".to_string());
    }
    if ast.idents.contains("is_corpse_target_kind") {
        operate_conds.insert("op_target_corpse".to_string());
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

/// Collects all server teleport definitions across gatekeepers, castles, clan halls,
/// Seven Signs (priest travel, ziggurats, festival), and special teleports (Cruma Tower,
/// Grand Boss lairs, Dimensional Rift, Olympiad stadiums) into one sorted catalog.
fn load_teleports(repo_root: &Path, data_dir: &Path) -> Result<Vec<TeleportDump>, String> {
    const ADENA_ID: u32 = 57;
    const ANCIENT_ADENA_ID: u32 = 5575;
    const NOBLESSE_GATE_PASS_ID: u32 = 6651;

    let mut out: Vec<TeleportDump> = Vec::new();
    let server_gs = repo_root
        .join("crates")
        .join("l2-server")
        .join("src")
        .join("game_server");

    // 1. Parse full `teleport.rs` via `syn::parse_file` (skipping `#[cfg(test)]` items).
    let teleport_rs_path = server_gs.join("teleport.rs");
    let raw_src = fs::read_to_string(&teleport_rs_path)
        .map_err(|e| format!("failed to read {}: {e}", teleport_rs_path.display()))?;
    let file = syn::parse_file(&raw_src)
        .map_err(|e| format!("failed to parse {}: {e}", teleport_rs_path.display()))?;

    // DESTINATIONS: &[(u32, i32, i32, i32, i64)]
    let mut gk_dests: HashMap<u32, (i32, i32, i32, i64)> = HashMap::new();
    let dests_expr = find_const_expr(&file, "DESTINATIONS")
        .ok_or_else(|| format!("missing DESTINATIONS const in {}", teleport_rs_path.display()))?;
    if let syn::Expr::Array(arr) = unwrap_syn_expr(dests_expr) {
        for elem in &arr.elems {
            if let syn::Expr::Tuple(t) = unwrap_syn_expr(elem) {
                if t.elems.len() == 5 {
                    if let (Some(id), Some(x), Some(y), Some(z), Some(price)) = (
                        syn_expr_u32(&t.elems[0]),
                        syn_expr_i32(&t.elems[1]),
                        syn_expr_i32(&t.elems[2]),
                        syn_expr_i32(&t.elems[3]),
                        syn_expr_i64(&t.elems[4]),
                    ) {
                        gk_dests.insert(id, (x, y, z, price));
                    }
                }
            }
        }
    }
    if gk_dests.is_empty() {
        return Err(format!("DESTINATIONS parsed 0 entries in {}", teleport_rs_path.display()));
    }

    // GATEKEEPER_LISTS: &[(u32, &[(u32, &str)])]
    let gk_lists_expr = find_const_expr(&file, "GATEKEEPER_LISTS")
        .ok_or_else(|| format!("missing GATEKEEPER_LISTS const in {}", teleport_rs_path.display()))?;
    if let syn::Expr::Array(arr) = unwrap_syn_expr(gk_lists_expr) {
        for elem in &arr.elems {
            if let syn::Expr::Tuple(t) = unwrap_syn_expr(elem) {
                if t.elems.len() == 2 {
                    if let (Some(npc_id), syn::Expr::Array(rows)) = (
                        syn_expr_i32(&t.elems[0]),
                        unwrap_syn_expr(&t.elems[1]),
                    ) {
                        for row in &rows.elems {
                            if let syn::Expr::Tuple(rt) = unwrap_syn_expr(row) {
                                if rt.elems.len() == 2 {
                                    if let (Some(dest_id), Some(label)) = (
                                        syn_expr_u32(&rt.elems[0]),
                                        syn_expr_str(&rt.elems[1]),
                                    ) {
                                        let &(x, y, z, price) = gk_dests.get(&dest_id).ok_or_else(|| {
                                            format!(
                                                "unresolved gatekeeper dest_id {dest_id} for npc {npc_id} in {}",
                                                teleport_rs_path.display()
                                            )
                                        })?;
                                        out.push(TeleportDump {
                                            source: "gatekeeper".to_string(),
                                            npc_id: Some(npc_id),
                                            list_name: Some(format!("gatekeeper_{npc_id}")),
                                            dest_name: label,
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
            }
        }
    }

    // NOBLESSE_DESTINATIONS: &[(u32, &str, i32, i32, i32, i64)]
    let noblesse_expr = find_const_expr(&file, "NOBLESSE_DESTINATIONS")
        .ok_or_else(|| format!("missing NOBLESSE_DESTINATIONS const in {}", teleport_rs_path.display()))?;
    if let syn::Expr::Array(arr) = unwrap_syn_expr(noblesse_expr) {
        for elem in &arr.elems {
            if let syn::Expr::Tuple(t) = unwrap_syn_expr(elem) {
                if t.elems.len() == 6 {
                    if let (Some(label), Some(x), Some(y), Some(z), Some(cost)) = (
                        syn_expr_str(&t.elems[1]),
                        syn_expr_i32(&t.elems[2]),
                        syn_expr_i32(&t.elems[3]),
                        syn_expr_i32(&t.elems[4]),
                        syn_expr_i64(&t.elems[5]),
                    ) {
                        out.push(TeleportDump {
                            source: "gatekeeper".to_string(),
                            npc_id: None,
                            list_name: Some("noblesse".to_string()),
                            dest_name: label,
                            x,
                            y,
                            z,
                            price: cost,
                            noblesse: true,
                            item_id: Some(NOBLESSE_GATE_PASS_ID),
                        });
                    }
                }
            }
        }
    }

    // CRUMA_DESTINATIONS + CRUMA_ROUTES
    let mut cruma_dests: HashMap<u32, (i32, i32, i32)> = HashMap::new();
    let cruma_dests_expr = find_const_expr(&file, "CRUMA_DESTINATIONS")
        .ok_or_else(|| format!("missing CRUMA_DESTINATIONS const in {}", teleport_rs_path.display()))?;
    if let syn::Expr::Array(arr) = unwrap_syn_expr(cruma_dests_expr) {
        for elem in &arr.elems {
            if let syn::Expr::Tuple(t) = unwrap_syn_expr(elem) {
                if t.elems.len() == 4 {
                    if let (Some(id), Some(x), Some(y), Some(z)) = (
                        syn_expr_u32(&t.elems[0]),
                        syn_expr_i32(&t.elems[1]),
                        syn_expr_i32(&t.elems[2]),
                        syn_expr_i32(&t.elems[3]),
                    ) {
                        cruma_dests.insert(id, (x, y, z));
                    }
                }
            }
        }
    }
    let cruma_routes_expr = find_const_expr(&file, "CRUMA_ROUTES")
        .ok_or_else(|| format!("missing CRUMA_ROUTES const in {}", teleport_rs_path.display()))?;
    if let syn::Expr::Array(arr) = unwrap_syn_expr(cruma_routes_expr) {
        for elem in &arr.elems {
            if let syn::Expr::Tuple(t) = unwrap_syn_expr(elem) {
                if t.elems.len() == 3 {
                    if let (Some(npc_id), syn::Expr::Array(routes)) = (
                        syn_expr_i32(&t.elems[0]),
                        unwrap_syn_expr(&t.elems[2]),
                    ) {
                        for route in &routes.elems {
                            if let syn::Expr::Tuple(rt) = unwrap_syn_expr(route) {
                                if rt.elems.len() == 2 {
                                    if let (Some(tp_id), Some(label)) = (
                                        syn_expr_u32(&rt.elems[0]),
                                        syn_expr_str(&rt.elems[1]),
                                    ) {
                                        let &(x, y, z) = cruma_dests.get(&tp_id).ok_or_else(|| {
                                            format!(
                                                "unresolved cruma dest_id {tp_id} for npc {npc_id} in {}",
                                                teleport_rs_path.display()
                                            )
                                        })?;
                                        out.push(TeleportDump {
                                            source: "special".to_string(),
                                            npc_id: Some(npc_id),
                                            list_name: Some("cruma_tower".to_string()),
                                            dest_name: label,
                                            x,
                                            y,
                                            z,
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
            }
        }
    }

    // ZIGGURAT_ENDPOINTS: &[ZigguratEndpoint]
    let zigg_expr = find_const_expr(&file, "ZIGGURAT_ENDPOINTS")
        .ok_or_else(|| format!("missing ZIGGURAT_ENDPOINTS const in {}", teleport_rs_path.display()))?;
    if let syn::Expr::Array(arr) = unwrap_syn_expr(zigg_expr) {
        for elem in &arr.elems {
            if let syn::Expr::Struct(st) = unwrap_syn_expr(elem) {
                let mut npc_id = None;
                let mut dungeon_name = None;
                let mut outside = None;
                let mut loc_x = None;
                let mut loc_y = None;
                let mut loc_z = None;
                for field in &st.fields {
                    if let syn::Member::Named(ident) = &field.member {
                        match ident.to_string().as_str() {
                            "npc_id" => npc_id = syn_expr_i32(&field.expr),
                            "dungeon_name" => dungeon_name = syn_expr_str(&field.expr),
                            "outside" => outside = syn_expr_bool(&field.expr),
                            "loc_x" => loc_x = syn_expr_i32(&field.expr),
                            "loc_y" => loc_y = syn_expr_i32(&field.expr),
                            "loc_z" => loc_z = syn_expr_i32(&field.expr),
                            _ => {}
                        }
                    }
                }
                if let (Some(npc_id), Some(name), Some(outside), Some(x), Some(y), Some(z)) =
                    (npc_id, dungeon_name, outside, loc_x, loc_y, loc_z)
                {
                    let (list_name, dir) = if outside {
                        ("ziggurat_enter", "Enter")
                    } else {
                        ("ziggurat_exit", "Exit")
                    };
                    out.push(TeleportDump {
                        source: "seven_signs".to_string(),
                        npc_id: Some(npc_id),
                        list_name: Some(list_name.to_string()),
                        dest_name: format!("{name} ({dir})"),
                        x,
                        y,
                        z,
                        price: 0,
                        noblesse: false,
                        item_id: None,
                    });
                }
            }
        }
    }

    // grand_boss_lair_entry match arms (non-test fn)
    for item in &file.items {
        if let syn::Item::Fn(func) = item {
            if !has_cfg_test_attr(&func.attrs) && func.sig.ident == "grand_boss_lair_entry" {
                for stmt in &func.block.stmts {
                    if let syn::Stmt::Expr(syn::Expr::Match(m), _) = stmt {
                        for arm in &m.arms {
                            let npc_opt = match &arm.pat {
                                syn::Pat::Tuple(pt) if pt.elems.len() == 2 => {
                                    if let syn::Pat::Lit(pl) = &pt.elems[0] {
                                        if let syn::Lit::Int(li) = &pl.lit {
                                            li.base10_parse::<i32>().ok()
                                        } else {
                                            None
                                        }
                                    } else {
                                        None
                                    }
                                }
                                _ => None,
                            };
                            let Some(npc_id) = npc_opt else {
                                continue;
                            };
                            if let syn::Expr::Call(call) = unwrap_syn_expr(&arm.body) {
                                if let Some(arg) = call.args.first() {
                                    if let syn::Expr::Struct(st) = unwrap_syn_expr(arg) {
                                        let mut stone_id = None;
                                        let mut lair_name = None;
                                        let mut dest = None;
                                        for field in &st.fields {
                                            if let syn::Member::Named(ident) = &field.member {
                                                match ident.to_string().as_str() {
                                                    "stone_id" => stone_id = syn_expr_u32(&field.expr),
                                                    "lair_name" => lair_name = syn_expr_str(&field.expr),
                                                    "dest" => {
                                                        if let syn::Expr::Tuple(dt) = unwrap_syn_expr(&field.expr) {
                                                            if dt.elems.len() == 3 {
                                                                if let (Some(x), Some(y), Some(z)) = (
                                                                    syn_expr_i32(&dt.elems[0]),
                                                                    syn_expr_i32(&dt.elems[1]),
                                                                    syn_expr_i32(&dt.elems[2]),
                                                                ) {
                                                                    dest = Some((x, y, z));
                                                                }
                                                            }
                                                        }
                                                    }
                                                    _ => {}
                                                }
                                            }
                                        }
                                        if let (Some(lair_name), Some((x, y, z))) = (lair_name, dest) {
                                            out.push(TeleportDump {
                                                source: "special".to_string(),
                                                npc_id: Some(npc_id),
                                                list_name: Some("grand_boss_lair".to_string()),
                                                dest_name: lair_name,
                                                x,
                                                y,
                                                z,
                                                price: if stone_id.is_some() { 1 } else { 0 },
                                                noblesse: false,
                                                item_id: stone_id,
                                            });
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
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
    for town in ["Gludio", "Gludin", "Dion", "Giran", "Aden", "Goddard"] {
        for dest in clan_hall_teleport_destinations(town, 2) {
            out.push(TeleportDump {
                source: "clan_hall".to_string(),
                npc_id: None,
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

/// Builds the full deterministic runtime catalog snapshot in memory.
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
    let zones_total = zones.towns.len()
        + zones.peace_zones.len()
        + zones.water_zones.len()
        + zones.damage_zones.len()
        + zones.poison_zones.len()
        + zones.swamp_zones.len()
        + zones.mother_tree_zones.len();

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
            res.counts.skills_active >= 1275,
            "expected >= 1275 active skills, got {}",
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
        for want_op in ["i_p_attack", "i_m_attack", "i_fatal_blow", "p_physical_attack", "p_magical_defence", "p_block_act", "p_avoid_agro"] {
            assert!(eff_ops.contains(&want_op), "missing expected effect op `{want_op}`");
        }
        for want_cond in ["equip_weapon", "equip_shield", "op_encumbered", "remain_hp_per"] {
            assert!(op_conds.contains(&want_cond), "missing expected operate cond `{want_cond}`");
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
        for op in ["0x0b", "0x5c", "0x5d", "0x68", "0x74", "0x79", "0x91", "0x96", "0xc5"] {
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
}
