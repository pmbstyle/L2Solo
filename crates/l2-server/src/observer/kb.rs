//! Lazy, cached reader for `data/KnowledgeBase/{items,mobs,skills,spawns}.json`.
//!
//! Nothing in this module touches the filesystem until a knowledge endpoint
//! is requested. Each file is parsed into compact rows with serde and kept in
//! a `OnceLock`, so the ~50 MB source data is never loaded for non-knowledge
//! observer endpoints.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use serde::Deserialize;
use serde_json::{json, Map, Value};

use super::icons::IconCache;

const DEFAULT_PAGE_SIZE: usize = 60;
const MAX_PAGE_SIZE: usize = 100;
const ITEM_GRADES: [&str; 6] = ["no-grade", "d", "c", "b", "a", "s"];
const ITEM_GRADE_ORDER: [&str; 6] = ["no-grade", "d", "c", "b", "a", "s"];
const NPC_WEAKNESSES: [(&str, &str, &str); 8] = [
    ("blunt", "Blunt Weapon", "bluntWpnVuln"),
    ("holy", "Holy", "holyVuln"),
    ("bow", "Bow Weapon", "bowWpnVuln"),
    ("fire", "Fire", "fireVuln"),
    ("water", "Water", "waterVuln"),
    ("wind", "Wind", "windVuln"),
    ("earth", "Earth", "earthVuln"),
    ("dark", "Dark", "darkVuln"),
];
const ITEM_DIRECTORY: [(&str, &str, &str); 8] = [
    ("weapons", "Weapons", "Swords, bows, magic weapons and specialist arms"),
    ("armor", "Armor", "Head, chest, legs, gloves, boots and shields"),
    ("jewelry", "Jewelry", "Rings, earrings and necklaces"),
    ("consumables", "Consumables", "Shots, potions, scrolls and arrows"),
    ("recipes", "Recipes", "Crafting recipes for equipment and supplies"),
    ("materials", "Materials", "Crafting ingredients and upgrade materials"),
    ("quest", "Quest items", "Quest, event and progression items"),
    ("other", "Other items", "Miscellaneous items from the server datapack"),
];

pub struct KnowledgeBase {
    dir: PathBuf,
    items: OnceLock<Result<Arc<Vec<ItemRow>>, String>>,
    mobs: OnceLock<Result<Arc<Vec<MobRow>>, String>>,
    skills: OnceLock<Result<Arc<SkillIndex>, String>>,
    spawns: OnceLock<Result<Arc<HashMap<String, SpawnRow>>, String>>,
    manifest: OnceLock<Result<Arc<Value>, String>>,
}

#[derive(Clone, Debug)]
pub struct ItemSourceRef {
    pub mob_id: u32,
    pub mob_name: String,
    pub mob_level: f64,
    pub chance_percent: f64,
    pub expected_per_kill: f64,
}

#[derive(Clone, Debug)]
pub struct ItemTemplateRow {
    pub mass: f64,
    pub price: f64,
    pub slot: f64,
    pub crystals: f64,
    pub soulshot: f64,
    pub spiritshot: f64,
}

#[derive(Clone, Debug)]
pub struct ItemRow {
    pub id: u32,
    pub name: String,
    pub kind: String,
    pub category: &'static str,
    pub grade: String,
    pub price: f64,
    pub player_facing: bool,
    pub template: ItemTemplateRow,
    pub stats: Value,
    pub drops: Vec<ItemSourceRef>,
    pub spoils: Vec<ItemSourceRef>,
}

#[derive(Clone, Debug, Default)]
pub struct RewardItemRow {
    pub item_id: u32,
    pub name: String,
    pub min_amount: f64,
    pub max_amount: f64,
    pub chance_percent: f64,
    pub expected_per_kill: f64,
}

#[derive(Clone, Debug, Default)]
pub struct RewardGroupRow {
    pub group_index: u32,
    pub overall_chance_percent: f64,
    pub items: Vec<RewardItemRow>,
}

#[derive(Clone, Debug, Default)]
pub struct MobRow {
    pub id: u32,
    pub name: String,
    pub level: f64,
    pub kind: String,
    pub ai_type: String,
    pub raid_boss: bool,
    pub direct_spawn: bool,
    pub known_reachable: bool,
    pub weaknesses: Vec<&'static str>,
    pub hp_multiplier: f64,
    pub spawn_count: usize,
    pub drop_count: usize,
    pub spoil_count: usize,
    pub title: String,
    pub race: String,
    pub undead: bool,
    pub hostile: bool,
    pub stats: Value,
    pub progression: Value,
    pub collision: Value,
    pub drops: Vec<RewardGroupRow>,
    pub spoils: Vec<RewardGroupRow>,
    pub skill_ids: Vec<String>,
    pub spawn_ids: Vec<String>,
    pub minion_ids: Vec<u32>,
    pub minion_of_ids: Vec<u32>,
}

#[derive(Clone, Debug, Default)]
pub struct SkillRow {
    pub key: String,
    pub id: u32,
    pub level: u32,
    pub name: String,
    pub passive: bool,
    pub semantic: Value,
}

#[derive(Default)]
pub struct SkillIndex {
    by_key: HashMap<String, SkillRow>,
}

#[derive(Clone, Debug, Default)]
pub struct SpawnRow {
    pub id: String,
    pub period: String,
    pub total: f64,
    pub respawn_seconds: f64,
    pub random_bias_seconds: f64,
    pub zone_id: Option<String>,
    pub map_points: Vec<Value>,
}

// ---------------------------------------------------------------------------
// Raw serde shapes (only fields used by the observer).
// ---------------------------------------------------------------------------

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct RawItem {
    id: u32,
    name: String,
    kind: String,
    grade: String,
    sources: RawSources,
    template: RawItemTemplate,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct RawSources {
    drops: Vec<RawItemSource>,
    spoils: Vec<RawItemSource>,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct RawItemSource {
    mob_id: u32,
    mob_name: String,
    mob_level: f64,
    rate_profiles: RawRateProfiles,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct RawRateProfiles {
    x1: RawRateProfile,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct RawRateProfile {
    chance_percent: f64,
    expected_amount_per_kill: f64,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct RawItemTemplate {
    template: RawTemplateFields,
    etc: RawEtc,
    stats: Option<Value>,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct RawTemplateFields {
    mass: f64,
    price: f64,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct RawEtc {
    cristals: f64,
    slot: f64,
    soulshot: f64,
    spiritshot: f64,
    rank: String,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct RawMob {
    id: u32,
    name: String,
    level: f64,
    kind: String,
    ai_type: String,
    raid_boss: bool,
    availability: RawAvailability,
    default_effective_stats: Value,
    progression: Value,
    skill_ids: Vec<String>,
    spawn_ids: Vec<String>,
    minions: Vec<Value>,
    minion_of: Vec<Value>,
    drops: Vec<RawRewardGroup>,
    spoils: Vec<RawRewardGroup>,
    template: RawMobTemplate,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct RawAvailability {
    direct_spawn: bool,
    known_reachable: bool,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct RawRewardGroup {
    group_index: u32,
    overall_chance_percent: f64,
    items: Vec<RawRewardItem>,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct RawRewardItem {
    item_id: u32,
    min_amount: f64,
    max_amount: f64,
    source_name: String,
    rate_profiles: RawRateProfiles,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct RawMobTemplate {
    template: RawMobTemplateInner,
    traits: RawMobTraits,
    collision: Value,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct RawMobTemplateInner {
    title: String,
    hostile: bool,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct RawMobTraits {
    race: String,
    undead: bool,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct RawSkill {
    key: String,
    id: u32,
    level: u32,
    name: String,
    passive: bool,
    semantic: Option<Value>,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct RawSpawn {
    id: String,
    period: String,
    total: f64,
    respawn_seconds: f64,
    random_bias_seconds: f64,
    possible_locations: Vec<RawSpawnLocation>,
    zone: Option<RawSpawnZone>,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct RawSpawnLocation {
    loc_x: f64,
    loc_y: f64,
    loc_z: f64,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct RawSpawnZone {
    id: Option<String>,
    bounds: Vec<RawSpawnBound>,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct RawSpawnBound {
    loc_x: f64,
    loc_y: f64,
    min_z: f64,
    max_z: f64,
}

// ---------------------------------------------------------------------------
// Loading
// ---------------------------------------------------------------------------

impl KnowledgeBase {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            items: OnceLock::new(),
            mobs: OnceLock::new(),
            skills: OnceLock::new(),
            spawns: OnceLock::new(),
            manifest: OnceLock::new(),
        }
    }

    fn read_json<T: for<'de> Deserialize<'de>>(&self, file: &str) -> Result<T, String> {
        let path = self.dir.join(file);
        let text = std::fs::read_to_string(&path)
            .map_err(|err| format!("failed to read {}: {err}", path.display()))?;
        serde_json::from_str::<T>(&text)
            .map_err(|err| format!("failed to parse {}: {err}", path.display()))
    }

    pub fn items(&self) -> Result<Arc<Vec<ItemRow>>, String> {
        self.items
            .get_or_init(|| load_items(&self.dir).map(Arc::new))
            .clone()
    }

    pub fn skills(&self) -> Result<Arc<SkillIndex>, String> {
        self.skills
            .get_or_init(|| load_skills(&self.dir).map(Arc::new))
            .clone()
    }

    pub fn mobs(&self) -> Result<Arc<Vec<MobRow>>, String> {
        self.mobs
            .get_or_init(|| {
                let skills = self.skills()?;
                load_mobs(&self.dir, &skills).map(Arc::new)
            })
            .clone()
    }

    pub fn spawns(&self) -> Result<Arc<HashMap<String, SpawnRow>>, String> {
        self.spawns
            .get_or_init(|| load_spawns(&self.dir).map(Arc::new))
            .clone()
    }

    pub fn manifest(&self) -> Result<Arc<Value>, String> {
        self.manifest
            .get_or_init(|| self.read_json::<Value>("manifest.json").map(Arc::new))
            .clone()
    }
}

fn load_items(dir: &Path) -> Result<Vec<ItemRow>, String> {
    let path = dir.join("items.json");
    let text =
        std::fs::read_to_string(&path).map_err(|err| format!("failed to read {}: {err}", path.display()))?;
    let raw: Vec<RawItem> = serde_json::from_str(&text)
        .map_err(|err| format!("failed to parse {}: {err}", path.display()))?;
    Ok(raw
        .into_iter()
        .map(|item| {
            let player_facing = player_facing_item(&item.name);
            let category = item_category(&item.kind);
            let raw_grade = if item.grade.trim().is_empty() {
                item.template.etc.rank.as_str()
            } else {
                item.grade.as_str()
            };
            let grade = normalize_grade(raw_grade);
            let template = ItemTemplateRow {
                mass: item.template.template.mass,
                price: item.template.template.price,
                slot: item.template.etc.slot,
                crystals: item.template.etc.cristals,
                soulshot: item.template.etc.soulshot,
                spiritshot: item.template.etc.spiritshot,
            };
            let source = |entry: RawItemSource| ItemSourceRef {
                mob_id: entry.mob_id,
                mob_name: entry.mob_name,
                mob_level: entry.mob_level,
                chance_percent: entry.rate_profiles.x1.chance_percent,
                expected_per_kill: entry.rate_profiles.x1.expected_amount_per_kill,
            };
            ItemRow {
                id: item.id,
                name: item.name,
                kind: item.kind,
                category,
                grade,
                price: item.template.template.price.max(0.0),
                player_facing,
                template,
                stats: item
                    .template
                    .stats
                    .filter(Value::is_object)
                    .unwrap_or_else(|| json!({})),
                drops: item.sources.drops.into_iter().map(source).collect(),
                spoils: item.sources.spoils.into_iter().map(source).collect(),
            }
        })
        .collect())
}

fn load_skills(dir: &Path) -> Result<SkillIndex, String> {
    let path = dir.join("skills.json");
    let text =
        std::fs::read_to_string(&path).map_err(|err| format!("failed to read {}: {err}", path.display()))?;
    let raw: Vec<RawSkill> = serde_json::from_str(&text)
        .map_err(|err| format!("failed to parse {}: {err}", path.display()))?;
    let mut by_key = HashMap::with_capacity(raw.len());
    for skill in raw {
        let key = if skill.key.trim().is_empty() {
            format!("{}:{}", skill.id, skill.level)
        } else {
            skill.key.clone()
        };
        by_key.insert(
            key.clone(),
            SkillRow {
                key,
                id: skill.id,
                level: skill.level,
                name: skill.name,
                passive: skill.passive,
                semantic: skill.semantic.filter(Value::is_object).unwrap_or(Value::Null),
            },
        );
    }
    Ok(SkillIndex { by_key })
}

fn load_mobs(dir: &Path, skills: &SkillIndex) -> Result<Vec<MobRow>, String> {
    let path = dir.join("mobs.json");
    let text =
        std::fs::read_to_string(&path).map_err(|err| format!("failed to read {}: {err}", path.display()))?;
    let raw: Vec<RawMob> = serde_json::from_str(&text)
        .map_err(|err| format!("failed to parse {}: {err}", path.display()))?;
    Ok(raw
        .into_iter()
        .map(|mob| {
            let (weaknesses, hp_multiplier) = npc_combat_traits(&mob.skill_ids, skills);
            let reward_group = |group: RawRewardGroup| RewardGroupRow {
                group_index: group.group_index,
                overall_chance_percent: group.overall_chance_percent,
                items: group
                    .items
                    .into_iter()
                    .map(|item| RewardItemRow {
                        item_id: item.item_id,
                        name: item.source_name,
                        min_amount: item.min_amount,
                        max_amount: item.max_amount,
                        chance_percent: item.rate_profiles.x1.chance_percent,
                        expected_per_kill: item.rate_profiles.x1.expected_amount_per_kill,
                    })
                    .collect(),
            };
            let drops: Vec<RewardGroupRow> = mob.drops.into_iter().map(reward_group).collect();
            let spoils: Vec<RewardGroupRow> = mob.spoils.into_iter().map(reward_group).collect();
            let drop_count: usize = drops.iter().map(|g| g.items.len()).sum();
            let spoil_count: usize = spoils.iter().map(|g| g.items.len()).sum();
            let stats = effective_stats(&mob.default_effective_stats);
            let progression = progression_json(&mob.progression);
            let collision = collision_json(&mob.template.collision);
            MobRow {
                id: mob.id,
                name: mob.name,
                level: mob.level,
                kind: mob.kind,
                ai_type: mob.ai_type,
                raid_boss: mob.raid_boss,
                direct_spawn: mob.availability.direct_spawn,
                known_reachable: mob.availability.known_reachable,
                weaknesses,
                hp_multiplier,
                spawn_count: mob.spawn_ids.len(),
                drop_count,
                spoil_count,
                title: mob.template.template.title,
                race: mob.template.traits.race,
                undead: mob.template.traits.undead,
                hostile: mob.template.template.hostile,
                stats,
                progression,
                collision,
                drops,
                spoils,
                skill_ids: mob.skill_ids,
                spawn_ids: mob.spawn_ids,
                minion_ids: relation_ids(&mob.minions, "minionId"),
                minion_of_ids: relation_ids(&mob.minion_of, "bossId"),
            }
        })
        .collect())
}

fn load_spawns(dir: &Path) -> Result<HashMap<String, SpawnRow>, String> {
    let path = dir.join("spawns.json");
    let text =
        std::fs::read_to_string(&path).map_err(|err| format!("failed to read {}: {err}", path.display()))?;
    let raw: Vec<RawSpawn> = serde_json::from_str(&text)
        .map_err(|err| format!("failed to parse {}: {err}", path.display()))?;
    let mut out = HashMap::with_capacity(raw.len());
    for spawn in raw {
        let mut points = Vec::new();
        let direct: Vec<Value> = spawn
            .possible_locations
            .iter()
            .filter(|loc| loc.loc_x.is_finite() && loc.loc_y.is_finite())
            .map(|loc| {
                json!({
                    "locX": loc.loc_x,
                    "locY": loc.loc_y,
                    "locZ": if loc.loc_z.is_finite() { loc.loc_z } else { 0.0 },
                    "source": "location"
                })
            })
            .collect();
        if !direct.is_empty() {
            points = direct;
        } else if let Some(zone) = &spawn.zone {
            let bounds: Vec<&RawSpawnBound> = zone
                .bounds
                .iter()
                .filter(|b| b.loc_x.is_finite() && b.loc_y.is_finite())
                .collect();
            if !bounds.is_empty() {
                let count = bounds.len() as f64;
                let loc_x = bounds.iter().map(|b| b.loc_x).sum::<f64>() / count;
                let loc_y = bounds.iter().map(|b| b.loc_y).sum::<f64>() / count;
                let loc_z = bounds
                    .iter()
                    .map(|b| (b.min_z + b.max_z) / 2.0)
                    .sum::<f64>()
                    / count;
                points.push(json!({
                    "locX": round_digits(loc_x, 2),
                    "locY": round_digits(loc_y, 2),
                    "locZ": round_digits(loc_z, 2),
                    "source": "zone",
                    "zoneId": zone.id.clone()
                }));
            }
        }
        let id = spawn.id;
        out.insert(
            id.clone(),
            SpawnRow {
                id,
                period: if spawn.period.is_empty() {
                    "always".to_string()
                } else {
                    spawn.period
                },
                total: spawn.total.max(0.0),
                respawn_seconds: spawn.respawn_seconds.max(0.0),
                random_bias_seconds: spawn.random_bias_seconds.max(0.0),
                zone_id: spawn.zone.and_then(|z| z.id),
                map_points: points,
            },
        );
    }
    Ok(out)
}

fn npc_combat_traits(skill_ids: &[String], skills: &SkillIndex) -> (Vec<&'static str>, f64) {
    let mut weaknesses = Vec::new();
    let mut hp_multiplier = 1.0f64;
    for skill_id in skill_ids {
        let Some(skill) = skills.by_key.get(skill_id) else {
            continue;
        };
        if !skill.passive {
            continue;
        }
        let Some(semantic) = skill.semantic.as_object() else {
            continue;
        };
        if semantic.get("target").and_then(Value::as_str) != Some("self") {
            continue;
        }
        let Some(stats) = semantic.get("stats").and_then(Value::as_object) else {
            continue;
        };
        for (key, _, stat) in NPC_WEAKNESSES {
            let value = stats
                .get(stat)
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            if value > 1.0 && !weaknesses.contains(&key) {
                weaknesses.push(key);
            }
        }
        if let Some(multiplier) = stats.get("maxHpMul").and_then(Value::as_f64) {
            if multiplier.is_finite() && multiplier > 0.0 {
                hp_multiplier *= multiplier;
            }
        }
    }
    (weaknesses, round_digits(hp_multiplier, 8))
}

fn relation_ids(values: &[Value], field: &str) -> Vec<u32> {
    let mut out = Vec::new();
    for value in values {
        let id = match value {
            Value::Number(n) => n.as_u64(),
            Value::Object(map) => map
                .get(field)
                .or_else(|| map.get("id"))
                .and_then(Value::as_u64),
            _ => None,
        };
        if let Some(id) = id.and_then(|n| u32::try_from(n).ok()) {
            out.push(id);
        }
    }
    out
}

fn effective_stats(raw: &Value) -> Value {
    let number = |key: &str| -> Value {
        Value::Number(
            raw.get(key)
                .and_then(Value::as_f64)
                .and_then(serde_json::Number::from_f64)
                .unwrap_or_else(|| serde_json::Number::from(0)),
        )
    };
    json!({
        "accuracy": number("accuracy"),
        "attackSpeed": number("attackSpeed"),
        "castSpeed": number("castSpeed"),
        "evasion": number("evasion"),
        "mAtk": number("mAtk"),
        "mDef": number("mDef"),
        "maxHp": number("maxHp"),
        "maxMp": number("maxMp"),
        "pAtk": number("pAtk"),
        "pDef": number("pDef"),
        "runSpeed": number("runSpeed"),
        "walkSpeed": number("walkSpeed")
    })
}

fn progression_json(raw: &Value) -> Value {
    let number = |key: &str| -> Value {
        Value::Number(
            raw.get(key)
                .and_then(Value::as_f64)
                .and_then(serde_json::Number::from_f64)
                .unwrap_or_else(|| serde_json::Number::from(0)),
        )
    };
    json!({
        "baseExp": number("baseExp"),
        "baseSp": number("baseSp"),
        "expModifier": number("expModifier")
    })
}

fn collision_json(raw: &Value) -> Value {
    let number = |key: &str| -> Value {
        Value::Number(
            raw.get(key)
                .and_then(Value::as_f64)
                .and_then(serde_json::Number::from_f64)
                .unwrap_or_else(|| serde_json::Number::from(0)),
        )
    };
    json!({"radius": number("radius"), "size": number("size")})
}

pub fn round_digits(value: f64, digits: i32) -> f64 {
    if !value.is_finite() {
        return 0.0;
    }
    let factor = 10f64.powi(digits.clamp(0, 15));
    (value * factor).round() / factor
}

// ---------------------------------------------------------------------------
// Shared helpers
// ---------------------------------------------------------------------------

pub fn item_category(kind: &str) -> &'static str {
    let value = kind.trim().to_ascii_lowercase();
    if value.starts_with("weapon.") {
        "weapons"
    } else if value == "armor.jewel" {
        "jewelry"
    } else if value.starts_with("armor.") {
        "armor"
    } else if value == "other.recipe" {
        "recipes"
    } else if value == "other.material" {
        "materials"
    } else if matches!(
        value.as_str(),
        "other.potion" | "other.scroll" | "other.shot" | "other.arrow"
    ) {
        "consumables"
    } else if value == "other.quest" {
        "quest"
    } else {
        "other"
    }
}

pub fn normalize_grade(value: &str) -> String {
    let trimmed = value.trim().to_ascii_lowercase().replace('_', "-");
    if trimmed.is_empty() || matches!(trimmed.as_str(), "none" | "no-grade" | "nograde" | "0") {
        "no-grade".to_string()
    } else {
        trimmed
    }
}

fn player_facing_item(name: &str) -> bool {
    let trimmed = name.trim();
    if !trimmed.chars().any(|c| c.is_ascii_alphabetic()) {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("(not used)") {
        return false;
    }
    if let Some(rest) = lower.strip_prefix("unused") {
        if rest.is_empty() || rest.starts_with(|c: char| !c.is_alphanumeric()) {
            return false;
        }
    }
    true
}

pub fn rate_profile() -> Value {
    json!({
        "preset": "x1",
        "multiplier": 1,
        "adena": 1,
        "drop": 1,
        "spoil": 1,
        "assumption": "same-level solo kill; Deep Blue penalty is not applied"
    })
}

fn page_result(total: usize, page: Option<usize>, limit: Option<usize>) -> (usize, usize, usize, usize, usize) {
    let limit = limit
        .filter(|v| *v > 0)
        .map(|v| v.min(MAX_PAGE_SIZE))
        .unwrap_or(DEFAULT_PAGE_SIZE);
    let pages = ((total + limit - 1) / limit).max(1);
    let page = page.filter(|v| *v > 0).unwrap_or(1).min(pages);
    let start = (page - 1) * limit;
    (page, pages, limit, start, total)
}

fn icon_url(icons: &IconCache, id: u32, name: &str, kind: &str) -> Value {
    icons
        .icon_for(id, name, kind)
        .map(|icon| Value::String(icon.url))
        .unwrap_or(Value::Null)
}

// ---------------------------------------------------------------------------
// Response builders
// ---------------------------------------------------------------------------

pub struct ItemListParams {
    pub q: String,
    pub category: String,
    pub grade: String,
    pub page: Option<usize>,
    pub limit: Option<usize>,
    pub exact_first: bool,
}

pub struct NpcListParams {
    pub q: String,
    pub min_level: Option<f64>,
    pub max_level: Option<f64>,
    pub raid: String,
    pub weaknesses: Vec<String>,
    pub hp_multipliers: Vec<f64>,
    pub page: Option<usize>,
    pub limit: Option<usize>,
}

pub fn item_summary(row: &ItemRow, icons: &IconCache) -> Value {
    json!({
        "id": row.id,
        "name": if row.name.is_empty() { format!("Item {}", row.id) } else { row.name.clone() },
        "kind": if row.kind.is_empty() { "Other".to_string() } else { row.kind.clone() },
        "category": row.category,
        "grade": row.grade,
        "price": row.price,
        "iconUrl": icon_url(icons, row.id, &row.name, &row.kind),
        "hasDropSources": !row.drops.is_empty(),
        "hasSpoilSources": !row.spoils.is_empty(),
        "sourceCount": row.drops.len() + row.spoils.len()
    })
}

fn npc_summary(row: &MobRow) -> Value {
    json!({
        "id": row.id,
        "name": if row.name.is_empty() { format!("NPC {}", row.id) } else { row.name.clone() },
        "level": row.level,
        "kind": if row.kind.is_empty() { "Monster".to_string() } else { row.kind.clone() },
        "aiType": row.ai_type,
        "raidBoss": row.raid_boss,
        "directSpawn": row.direct_spawn,
        "knownReachable": row.known_reachable,
        "weaknesses": row.weaknesses,
        "hpMultiplier": row.hp_multiplier,
        "spawnCount": row.spawn_count,
        "dropCount": row.drop_count,
        "spoilCount": row.spoil_count
    })
}

fn placeholder_npc_summary(id: u32) -> Value {
    json!({
        "id": id,
        "name": format!("NPC {id}"),
        "level": 0,
        "kind": "Monster",
        "aiType": "",
        "raidBoss": false,
        "directSpawn": false,
        "knownReachable": false,
        "weaknesses": [],
        "hpMultiplier": 1,
        "spawnCount": 0,
        "dropCount": 0,
        "spoilCount": 0
    })
}

impl KnowledgeBase {
    pub fn meta_json(&self, icons: &IconCache) -> Result<Value, String> {
        let items = self.items()?;
        let mobs = self.mobs()?;
        let manifest = self.manifest()?;

        let counts_src = manifest.get("counts");
        let count = |key: &str| -> u64 {
            counts_src
                .and_then(|c| c.get(key))
                .and_then(Value::as_u64)
                .unwrap_or(0)
        };
        let counts = json!({
            "dropEntries": count("dropEntries"),
            "items": count("items"),
            "knownReachableMobs": count("knownReachableMobs"),
            "knownReachableSourcedItems": count("knownReachableSourcedItems"),
            "mobs": count("mobs"),
            "mobsWithDirectSpawns": count("mobsWithDirectSpawns"),
            "skills": count("skills"),
            "sourcedItems": count("sourcedItems"),
            "spawnDefinitions": count("spawnDefinitions"),
            "spawnLocations": count("spawnLocations"),
            "spoilEntries": count("spoilEntries"),
            "unresolvedMobAvailability": count("unresolvedMobAvailability")
        });

        let categories: Vec<Value> = [
            ("all", "All items"),
            ("weapons", "Weapons"),
            ("armor", "Armor"),
            ("jewelry", "Jewelry"),
            ("consumables", "Consumables"),
            ("recipes", "Recipes"),
            ("materials", "Materials"),
            ("quest", "Quest"),
            ("other", "Other"),
        ]
        .into_iter()
        .map(|(key, label)| json!({"key": key, "label": label}))
        .collect();

        let mut directory: Vec<Value> = ITEM_DIRECTORY
            .iter()
            .map(|(key, label, description)| {
                let mut grade_counts: Vec<(&str, usize)> = Vec::new();
                for grade in ITEM_GRADE_ORDER {
                    let total = items
                        .iter()
                        .filter(|item| item.player_facing && item.category == *key && item.grade == grade)
                        .count();
                    if total > 0 {
                        grade_counts.push((grade, total));
                    }
                }
                let total: usize = grade_counts.iter().map(|(_, count)| *count).sum();
                json!({
                    "key": key,
                    "label": label,
                    "description": description,
                    "total": total,
                    "grades": grade_counts.into_iter().map(|(grade, count)| json!({"key": grade, "count": count})).collect::<Vec<_>>()
                })
            })
            .collect();
        directory.sort_by(|a, b| {
            a.get("key")
                .and_then(Value::as_str)
                .cmp(&b.get("key").and_then(Value::as_str))
        });
        // Keep the canonical directory order defined above.
        directory = ITEM_DIRECTORY
            .iter()
            .map(|(key, _, _)| {
                let found = directory
                    .iter()
                    .find(|entry| entry.get("key").and_then(Value::as_str) == Some(*key))
                    .cloned();
                found.unwrap_or_else(|| json!({"key": key, "total": 0, "grades": []}))
            })
            .collect();

        let mut weakness_counts: Vec<(&str, usize)> = Vec::new();
        for (key, _, _) in NPC_WEAKNESSES {
            let total = mobs
                .iter()
                .filter(|mob| mob.weaknesses.contains(&key))
                .count();
            if total > 0 {
                weakness_counts.push((key, total));
            }
        }
        let weaknesses: Vec<Value> = NPC_WEAKNESSES
            .iter()
            .filter_map(|(key, label, _)| {
                weakness_counts
                    .iter()
                    .find(|(found, _)| found == key)
                    .map(|(_, count)| json!({"key": key, "label": label, "count": count}))
            })
            .collect();

        let mut hp_counts: Vec<(u64, usize)> = Vec::new();
        for mob in mobs.iter() {
            if (mob.hp_multiplier - 1.0).abs() < 1e-9 {
                continue;
            }
            let key = mob.hp_multiplier.to_bits();
            if let Some((_, count)) = hp_counts
                .iter_mut()
                .find(|(bits, _)| *bits == key)
            {
                *count += 1;
            } else {
                hp_counts.push((key, 1));
            }
        }
        hp_counts.sort_by(|a, b| {
            f64::from_bits(a.0)
                .partial_cmp(&f64::from_bits(b.0))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let hp_multipliers: Vec<Value> = hp_counts
            .into_iter()
            .map(|(bits, count)| {
                let value = f64::from_bits(bits);
                let label = if (value - 0.5).abs() < 1e-9 {
                    "x\u{bd}".to_string()
                } else {
                    format!("x{}", value)
                };
                json!({"value": value, "label": label, "count": count})
            })
            .collect();

        let _ = icons;
        Ok(json!({
            "schemaVersion": manifest.get("schemaVersion").and_then(Value::as_u64).unwrap_or(1),
            "counts": counts,
            "rateProfile": rate_profile(),
            "itemCategories": categories,
            "grades": std::iter::once("all").chain(ITEM_GRADES.iter().copied()).collect::<Vec<_>>(),
            "itemDirectory": directory,
            "npcFilters": {"weaknesses": weaknesses, "hpMultipliers": hp_multipliers}
        }))
    }

    pub fn list_items_json(&self, icons: &IconCache, params: &ItemListParams) -> Result<Value, String> {
        let items = self.items()?;
        let needle = params.q.trim().to_lowercase();
        let category = params.category.trim().to_lowercase();
        let grade = params.grade.trim().to_lowercase();
        let mut filtered: Vec<&ItemRow> = items
            .iter()
            .filter(|item| item.player_facing)
            .filter(|item| {
                if needle.is_empty() {
                    true
                } else {
                    format!("{} {} {}", item.name, item.id, item.kind)
                        .to_lowercase()
                        .contains(&needle)
                }
            })
            .filter(|item| category.is_empty() || category == "all" || item.category == category)
            .filter(|item| grade.is_empty() || grade == "all" || item.grade == grade)
            .collect();
        if !needle.is_empty() && params.exact_first {
            filtered.sort_by(|left, right| {
                let left_lower = left.name.to_lowercase();
                let right_lower = right.name.to_lowercase();
                let rank = |item: &ItemRow, lower: &str| -> u8 {
                    if lower == needle || item.id.to_string() == needle {
                        0
                    } else if lower.starts_with(&needle) {
                        1
                    } else {
                        2
                    }
                };
                rank(left, &left_lower)
                    .cmp(&rank(right, &right_lower))
                    .then_with(|| left_lower.cmp(&right_lower))
                    .then_with(|| left.id.cmp(&right.id))
            });
        } else {
            filtered.sort_by(|left, right| {
                left.name
                    .to_lowercase()
                    .cmp(&right.name.to_lowercase())
                    .then_with(|| left.id.cmp(&right.id))
            });
        }
        let (page, pages, limit, start, total) =
            page_result(filtered.len(), params.page, params.limit);
        let rows: Vec<Value> = filtered
            .into_iter()
            .skip(start)
            .take(limit)
            .map(|item| item_summary(item, icons))
            .collect();
        Ok(json!({
            "page": page,
            "pages": pages,
            "limit": limit,
            "total": total,
            "items": rows,
            "rateProfile": rate_profile()
        }))
    }

    pub fn item_detail_json(&self, icons: &IconCache, id: u32) -> Result<Option<Value>, String> {
        let items = self.items()?;
        let Some(item) = items.iter().find(|item| item.id == id) else {
            return Ok(None);
        };
        let mobs = self.mobs()?;
        let mob_by_id: HashMap<u32, &MobRow> = mobs.iter().map(|mob| (mob.id, mob)).collect();
        let source_rows = |sources: &[ItemSourceRef]| -> Vec<Value> {
            let mut rows: Vec<Value> = sources
                .iter()
                .map(|source| {
                    let mut summary = mob_by_id
                        .get(&source.mob_id)
                        .map(|mob| npc_summary(mob))
                        .unwrap_or_else(|| {
                            json!({
                                "id": source.mob_id,
                                "name": if source.mob_name.is_empty() { format!("NPC {}", source.mob_id) } else { source.mob_name.clone() },
                                "level": source.mob_level,
                                "kind": "Monster",
                                "aiType": "",
                                "raidBoss": false,
                                "directSpawn": false,
                                "knownReachable": false,
                                "weaknesses": [],
                                "hpMultiplier": 1,
                                "spawnCount": 0,
                                "dropCount": 0,
                                "spoilCount": 0
                            })
                        });
                    if let Some(object) = summary.as_object_mut() {
                        object.insert(
                            "chancePercent".to_string(),
                            json!(round_digits(source.chance_percent, 8)),
                        );
                        object.insert(
                            "expectedAmountPerKill".to_string(),
                            json!(round_digits(source.expected_per_kill, 8)),
                        );
                    }
                    summary
                })
                .collect();
            rows.sort_by(|left, right| {
                let level = |v: &Value| v.get("level").and_then(Value::as_f64).unwrap_or(0.0);
                let name = |v: &Value| {
                    v.get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_lowercase()
                };
                let id = |v: &Value| v.get("id").and_then(Value::as_u64).unwrap_or(0);
                level(left)
                    .partial_cmp(&level(right))
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| name(left).cmp(&name(right)))
                    .then_with(|| id(left).cmp(&id(right)))
            });
            rows
        };
        Ok(Some(json!({
            "id": item.id,
            "name": item.name,
            "kind": item.kind,
            "category": item.category,
            "grade": item.grade,
            "price": item.price,
            "iconUrl": icon_url(icons, item.id, &item.name, &item.kind),
            "hasDropSources": !item.drops.is_empty(),
            "hasSpoilSources": !item.spoils.is_empty(),
            "sourceCount": item.drops.len() + item.spoils.len(),
            "template": {
                "mass": item.template.mass,
                "price": item.template.price,
                "slot": item.template.slot,
                "crystals": item.template.crystals,
                "soulshot": item.template.soulshot,
                "spiritshot": item.template.spiritshot
            },
            "stats": item.stats,
            "sources": {
                "drops": source_rows(&item.drops),
                "spoils": source_rows(&item.spoils)
            },
            "rateProfile": rate_profile()
        })))
    }

    pub fn list_npcs_json(&self, icons: &IconCache, params: &NpcListParams) -> Result<Value, String> {
        let mobs = self.mobs()?;
        let needle = params.q.trim().to_lowercase();
        let minimum = params
            .min_level
            .filter(|v| v.is_finite() && *v >= 1.0)
            .unwrap_or(1.0);
        let maximum = params
            .max_level
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or(99.0)
            .max(minimum);
        let raid = params.raid.trim().to_lowercase();
        let mut filtered: Vec<&MobRow> = mobs
            .iter()
            .filter(|mob| {
                needle.is_empty()
                    || format!("{} {} {}", mob.name, mob.id, mob.kind)
                        .to_lowercase()
                        .contains(&needle)
            })
            .filter(|mob| mob.level >= minimum && mob.level <= maximum)
            .filter(|mob| {
                raid.is_empty()
                    || raid == "all"
                    || mob.raid_boss == (raid == "raid")
            })
            .filter(|mob| {
                params.weaknesses.is_empty()
                    || mob
                        .weaknesses
                        .iter()
                        .any(|key| params.weaknesses.iter().any(|wanted| wanted == key))
            })
            .filter(|mob| {
                params.hp_multipliers.is_empty()
                    || params
                        .hp_multipliers
                        .iter()
                        .any(|wanted| (mob.hp_multiplier - *wanted).abs() < 1e-9)
            })
            .collect();
        filtered.sort_by(|left, right| {
            left.level
                .partial_cmp(&right.level)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
                .then_with(|| left.id.cmp(&right.id))
        });
        let (page, pages, limit, start, total) =
            page_result(filtered.len(), params.page, params.limit);
        let rows: Vec<Value> = filtered
            .into_iter()
            .skip(start)
            .take(limit)
            .map(npc_summary)
            .collect();
        let _ = icons;
        Ok(json!({
            "page": page,
            "pages": pages,
            "limit": limit,
            "total": total,
            "items": rows,
            "rateProfile": rate_profile()
        }))
    }

    pub fn npc_detail_json(&self, icons: &IconCache, id: u32) -> Result<Option<Value>, String> {
        let mobs = self.mobs()?;
        let Some(mob) = mobs.iter().find(|mob| mob.id == id) else {
            return Ok(None);
        };
        let skills = self.skills()?;
        let spawns = self.spawns()?;
        let mob_by_id: HashMap<u32, &MobRow> = mobs.iter().map(|mob| (mob.id, mob)).collect();
        let scaled_groups = |groups: &[RewardGroupRow]| -> Vec<Value> {
            groups
                .iter()
                .map(|group| {
                    let items: Vec<Value> = group
                        .items
                        .iter()
                        .map(|item| {
                            json!({
                                "itemId": item.item_id,
                                "name": if item.name.is_empty() { format!("Item {}", item.item_id) } else { item.name.clone() },
                                "minAmount": item.min_amount,
                                "maxAmount": item.max_amount,
                                "chancePercent": round_digits(item.chance_percent, 8),
                                "expectedAmountPerKill": round_digits(item.expected_per_kill, 8),
                                "iconUrl": icon_url(icons, item.item_id, &item.name, "")
                            })
                        })
                        .collect();
                    json!({
                        "groupIndex": group.group_index,
                        "chancePercent": round_digits(group.overall_chance_percent, 8),
                        "items": items
                    })
                })
                .collect()
        };
        let related = |ids: &[u32]| -> Vec<Value> {
            ids.iter()
                .map(|id| {
                    mob_by_id
                        .get(id)
                        .map(|row| npc_summary(row))
                        .unwrap_or_else(|| placeholder_npc_summary(*id))
                })
                .collect()
        };
        let skill_rows: Vec<Value> = mob
            .skill_ids
            .iter()
            .map(|skill_id| match skills.by_key.get(skill_id) {
                Some(skill) => json!({
                    "key": skill.key,
                    "id": skill.id,
                    "level": skill.level,
                    "name": if skill.name.is_empty() { format!("Skill {}", skill.id) } else { skill.name.clone() },
                    "semantic": skill.semantic
                }),
                None => json!({"key": skill_id, "name": format!("Skill {skill_id}")}),
            })
            .collect();
        let spawn_rows: Vec<Value> = mob
            .spawn_ids
            .iter()
            .filter_map(|spawn_id| spawns.get(spawn_id))
            .map(|spawn| {
                json!({
                    "id": spawn.id,
                    "period": spawn.period,
                    "total": spawn.total,
                    "respawnSeconds": spawn.respawn_seconds,
                    "randomBiasSeconds": spawn.random_bias_seconds,
                    "zoneId": spawn.zone_id,
                    "mapPoints": spawn.map_points
                })
            })
            .collect();
        let mut summary = npc_summary(mob);
        if let Some(object) = summary.as_object_mut() {
            object.insert("title".to_string(), json!(mob.title));
            object.insert("race".to_string(), json!(mob.race));
            object.insert("undead".to_string(), json!(mob.undead));
            object.insert("hostile".to_string(), json!(mob.hostile));
            object.insert("stats".to_string(), mob.stats.clone());
            object.insert("progression".to_string(), mob.progression.clone());
            object.insert("collision".to_string(), mob.collision.clone());
            object.insert("drops".to_string(), json!(scaled_groups(&mob.drops)));
            object.insert("spoils".to_string(), json!(scaled_groups(&mob.spoils)));
            object.insert("minions".to_string(), json!(related(&mob.minion_ids)));
            object.insert("minionOf".to_string(), json!(related(&mob.minion_of_ids)));
            object.insert("skills".to_string(), json!(skill_rows));
            object.insert("spawns".to_string(), json!(spawn_rows));
            object.insert("rateProfile".to_string(), rate_profile());
        }
        Ok(Some(summary))
    }
}

// Keep this import used even when features are compile-time optimized.
#[allow(dead_code)]
fn _map_is_used(_: Map<String, Value>) {}
