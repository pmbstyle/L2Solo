//! Admin panel (`.admin`), admin bypass commands, and `ChangeClass` (`change-class`).
//!
//! Mirrors `Actor/Generics/AdminPanel.js`,
//! `World/Generics/NpcBypasses/Admin{FullBuff,GiveAdena,SavedLocations,SetLevel,Shop,Teleport,TeleportRandom}.js`,
//! `World/Generics/NpcBypasses/ChangeClass.js`, and `ClassTransfer.js`.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::SystemTime;

use l2_c4_protocol::economy_responses::{encode_purchase_list, PURCHASE_LIST_F64_STRIDE};
use l2_c4_protocol::game_responses::{encode_action_failed, encode_social_action, encode_speak};
use l2_c4_protocol::social_responses::encode_party_spelled;
use l2_hot_combat_core::PARTY_PACKET_LIMIT;
use l2_skills_core::skill_rules::resolve_rule;
use l2_world_data::ADENA_ITEM_ID;

use crate::config::C4_MAX_LEVEL;
use crate::data_loader::LoadedWorldData;
use crate::json::{parse_json, JsonValue};
use crate::persistence::AddItemSpec;

use super::aoi::{broadcast_to_npc_viewers, broadcast_to_player_and_viewers, live_char_info_for_session};
use super::effects::{
    apply_to_store, build_effect_from_semantic, collect_packet_effect_triples, next_expiry_ms,
    refresh_player_after_effect_change, serialize_effects_json, ActiveEffect,
};
use super::items::refresh_actor_equipment_and_stats;
use super::npc_dialog::{html_esc, inject_before_body_end, send_npc_html};
use super::private_store::send_ex_storage_max_count;
use super::progression::{
    award_skills_for_class_and_level, load_actor_record_for_refresh,
    refresh_actor_after_progression_change, send_full_status_update,
    send_skills_and_shortcut_refresh,
};
use super::shop::{total_adena_of, wire_body_part, ActiveNpcShop};
use super::summon::build_pet_status_update_packet;
use super::teleport::{has_nearby_talk_npc, teleport_to};
use super::*;

const ADMIN_SHOP_JSON: &str = include_str!("../../../../data/Admin/Shop/shop.json");
const ADMIN_BUFFS_JSON: &str = include_str!("../../../../data/Admin/buffs.json");
const ADMIN_CONFIG_JSON: &str = include_str!("../../../../data/Admin/config.json");
const PET_GEAR_JSON: &str = include_str!("../../../../data/Pets/c4-gear.json");

const THIRD_PROFESSION_QUEST_ID: i32 = 1001;

pub(super) const TEMPLE_PRIEST_IDS: &[u32] = &[
    7022, 7037, 7375, // Gludin
    7030, 7289, 7293, // Gludio
    7031, 7032, 7036, // Floran
    7067, 7068, 7070, // Dion
    7116, 7117, 7118, 7119, 7120, 7473, // Giran
    7188, 7191, 7680, // Oren
    7857, 7858, 7859, 7860, 7861, // Aden
];

/// Additional Chronicle 4 skill-trainer NPC ids whose template kind/title do not
/// match guild-master or temple-priest predicates (mainland/Dwarven blacksmiths
/// and specialty coaches that offer skill learning without class transfer or clan services).
pub(super) const EXTRA_SKILL_TRAINER_IDS: &[u32] = &[
    7298, // Blacksmith Pinter (Gludio)
    7300, // Blacksmith Pushkin (Giran)
    7317, // Blacksmith Kluto (Gludin)
    7458, // Blacksmith Poitan (Dion)
    7471, // Blacksmith Rupio (Giran)
    7526, // Blacksmith Brunon (Dwarven Village)
    7527, // Blacksmith Silvera (Dwarven Village)
    7678, // Blacksmith Helton (Oren)
    7688, // Blacksmith Duning (Hunters Village)
    7835, // Lich King Icarus (Hardin's Academy)
    7846, // Blacksmith Wilbert (Aden)
    8582, // Dark Knight Mordred (Hardin's Academy)
];

#[inline]
pub(super) fn is_temple_priest(npc_self_id: u32) -> bool {
    TEMPLE_PRIEST_IDS.contains(&npc_self_id)
}

#[inline]
pub(super) fn is_extra_skill_trainer(npc_self_id: u32) -> bool {
    EXTRA_SKILL_TRAINER_IDS.contains(&npc_self_id)
}

#[inline]
pub(super) fn is_skill_trainer_npc(kind: &str, title: &str) -> bool {
    is_guild_master_npc(kind, title)
}

#[inline]
pub(super) fn is_subclass_master_npc(npc_self_id: u32, kind: &str, title: &str) -> bool {
    if is_temple_priest(npc_self_id) {
        return true;
    }
    let tl = title.to_ascii_lowercase();
    matches!(kind, "Guild Master" | "VillageMaster")
        || tl.contains("grand master")
        || tl.contains("grand magister")
        || tl.contains("high priest")
        || tl.contains("high prefect")
        || tl.contains("head blacksmith")
        || tl.contains("warehouse chief")
}

/// Returns the Layer-1 C4 class lineage from starter class to `class_id` (root-to-leaf).
pub(super) fn class_lineage(class_id: i32) -> Vec<i32> {
    let mut chain = vec![class_id];
    let mut cur = class_id;
    for _ in 0..4 {
        let parent = if let Some(r) = l2_quest_core::third_profession::by_third_class(cur) {
            Some(r.parent_class_id)
        } else if let Some(&(p, _)) = SECOND_PROF_MAP
            .iter()
            .find(|&&(_, children)| children.contains(&cur))
        {
            Some(p)
        } else if let Some(&(p, _)) = FIRST_PROF_MAP
            .iter()
            .find(|&&(_, children)| children.contains(&cur))
        {
            Some(p)
        } else {
            None
        };
        let Some(parent) = parent else {
            break;
        };
        if chain.contains(&parent) {
            break;
        }
        chain.push(parent);
        cur = parent;
    }
    chain.reverse();
    chain
}

#[inline]
pub(super) fn is_guild_master_npc(kind: &str, title: &str) -> bool {
    let tl = title.to_ascii_lowercase();
    matches!(
        kind,
        "Guild Master" | "Guild Coach" | "Trainer" | "VillageMaster"
    ) || tl.contains("grand master")
        || tl.contains("grand magister")
        || tl.contains("high priest")
        || tl.contains("high prefect")
        || tl.contains("head blacksmith")
        || tl.contains("warehouse chief")
        || tl.contains("master")
        || tl.contains("magister")
        || tl.contains("prefect")
        || tl.contains("seer")
        || tl.contains("tetrarch")
        || tl.contains("abyssal celebrant")
        || tl.contains("priest of the earth")
        || tl.contains("hierarch")
}

pub(super) const FIRST_PROF_MAP: &[(i32, &[i32])] = &[
    (0, &[1, 4, 7]),
    (10, &[11, 15]),
    (18, &[19, 22]),
    (25, &[26, 29]),
    (31, &[32, 35]),
    (38, &[39, 42]),
    (44, &[45, 47]),
    (49, &[50]),
    (53, &[54, 56]),
];

pub(super) const SECOND_PROF_MAP: &[(i32, &[i32])] = &[
    (1, &[2, 3]),
    (4, &[5, 6]),
    (7, &[8, 9]),
    (11, &[12, 13, 14]),
    (15, &[16, 17]),
    (19, &[20, 21]),
    (22, &[23, 24]),
    (26, &[27, 28]),
    (29, &[30]),
    (32, &[33, 34]),
    (35, &[36, 37]),
    (39, &[40, 41]),
    (42, &[43]),
    (45, &[46]),
    (47, &[48]),
    (50, &[51, 52]),
    (54, &[55]),
    (56, &[57]),
];

enum AdminShopSource {
    ExplicitIds { ids: Vec<u32>, enchant: i16 },
    KindTag { tag: String, enchant: Option<i16> },
}

struct AdminShopCatalog {
    categories: HashMap<String, AdminShopSource>,
    b_grade_armor_ids: HashSet<u32>,
    tattoo_armor_ids: HashSet<u32>,
}

struct AdminConfig {
    saved_locations_page_size: usize,
    pet_food_ids: Vec<u32>,
    pet_summon_ids: Vec<u32>,
    hero_weapon_ids: Vec<u32>,
    hero_weapon_set: HashSet<u32>,
    non_player_cas_armor_ids: HashSet<u32>,
}

struct AdminBuffClassGroup {
    name: String,
    profile: String,
    class_ids: HashSet<i32>,
}

struct AdminBuffConfig {
    duration_ms: u64,
    default_profile: String,
    servitor_profile: String,
    profiles: HashMap<String, Vec<(u32, i32)>>,
    class_groups: Vec<AdminBuffClassGroup>,
}

impl AdminBuffConfig {
    fn profile_for_class(&self, class_id: i32) -> (&str, &[(u32, i32)]) {
        let source = l2_quest_core::third_profession::by_third_class(class_id)
            .map_or(class_id, |r| r.parent_class_id);
        for group in &self.class_groups {
            if group.class_ids.contains(&source)
                && let Some(entries) = self.profiles.get(&group.profile)
            {
                return (group.name.as_str(), entries.as_slice());
            }
        }
        let entries = self
            .profiles
            .get(&self.default_profile)
            .map_or(&[][..], Vec::as_slice);
        (self.default_profile.as_str(), entries)
    }

    fn servitor_buffs(&self) -> &[(u32, i32)] {
        self.profiles
            .get(&self.servitor_profile)
            .map_or(&[][..], Vec::as_slice)
    }
}

struct CachedJsonAsset<T> {
    sig: Option<(Option<SystemTime>, u64)>,
    content_hash: u64,
    last_err_hash: Option<u64>,
    value: Arc<T>,
}

struct CachedAdminHtml {
    sig: (Option<SystemTime>, u64),
    content_hash: u64,
    html: String,
}

#[derive(Default)]
struct AdminHtmlDirCache {
    files: HashMap<String, CachedAdminHtml>,
    last_dir_err_hash: Option<u64>,
    last_entry_err_hash: Option<u64>,
    file_err_hashes: HashMap<String, u64>,
}

const HOT_RELOAD_RECHECK_WINDOW: Duration = Duration::from_secs(2);

/// Skips full file reads and hashing when `(mtime, len)` matches the cached snapshot and `mtime`
/// is older than the same-tick/same-length edit window.
fn should_reread_asset(
    prev_sig: Option<(Option<SystemTime>, u64)>,
    new_sig: (Option<SystemTime>, u64),
    now: SystemTime,
) -> bool {
    if prev_sig != Some(new_sig) {
        return true;
    }
    match new_sig.0 {
        None => true,
        Some(mtime) => now
            .duration_since(mtime)
            .map_or(true, |age| age < HOT_RELOAD_RECHECK_WINDOW),
    }
}

fn io_error_hash(stage: &str, err: &std::io::Error) -> u64 {
    let key = format!("{stage}:{:?}:{err}", err.kind());
    fnv1a_64(key.as_bytes())
}

fn record_json_asset_io_error<T>(
    cache: &Mutex<HashMap<PathBuf, CachedJsonAsset<T>>>,
    data_dir: &Path,
    asset_path: &Path,
    label: &str,
    stage: &str,
    err: &std::io::Error,
    fallback: &Arc<T>,
) {
    let err_hash = io_error_hash(stage, err);
    let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
    let should_log = match guard.get_mut(data_dir) {
        Some(entry) if entry.last_err_hash == Some(err_hash) => false,
        Some(entry) => {
            entry.last_err_hash = Some(err_hash);
            true
        }
        None => {
            guard.insert(
                data_dir.to_path_buf(),
                CachedJsonAsset {
                    sig: None,
                    content_hash: 0,
                    last_err_hash: Some(err_hash),
                    value: Arc::clone(fallback),
                },
            );
            true
        }
    };
    drop(guard);
    if should_log {
        eprintln!(
            "l2-server: {label} {stage} failed ({}): {err}; keeping cached value",
            asset_path.display()
        );
    }
}

fn refresh_json_asset<T, F>(
    cache: &Mutex<HashMap<PathBuf, CachedJsonAsset<T>>>,
    data_dir: &Path,
    asset_path: &Path,
    label: &str,
    now: SystemTime,
    force_recheck: bool,
    fallback: &Arc<T>,
    parse: F,
) where
    F: FnOnce(&str) -> Option<T>,
{
    let meta = match std::fs::metadata(asset_path) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
            guard.remove(data_dir);
            return;
        }
        Err(err) => {
            record_json_asset_io_error(cache, data_dir, asset_path, label, "stat", &err, fallback);
            return;
        }
        Ok(m) => m,
    };
    let new_sig = (meta.modified().ok(), meta.len());
    let prev_state = {
        let guard = cache.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .get(data_dir)
            .map(|entry| (entry.sig, entry.content_hash, entry.last_err_hash))
    };
    let prev_sig = prev_state.and_then(|(sig, _, _)| sig);
    let skip_unchanged = !force_recheck
        && prev_state.is_some_and(|(_, _, err_h)| err_h.is_none())
        && !should_reread_asset(prev_sig, new_sig, now);
    if skip_unchanged {
        return;
    }
    let raw = match std::fs::read_to_string(asset_path) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
            guard.remove(data_dir);
            return;
        }
        Err(err) => {
            record_json_asset_io_error(cache, data_dir, asset_path, label, "read", &err, fallback);
            return;
        }
        Ok(s) => s,
    };
    let hash = fnv1a_64(raw.as_bytes());
    let unchanged_ok = prev_state.is_some_and(|(sig, h, err_h)| {
        h == hash && err_h.is_none() && (force_recheck || sig == Some(new_sig))
    });
    let unchanged_err = prev_state.is_some_and(|(_, _, err_h)| err_h == Some(hash));
    if unchanged_ok || unchanged_err {
        if unchanged_ok && prev_sig != Some(new_sig) {
            let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(entry) = guard.get_mut(data_dir)
                && entry.content_hash == hash
                && entry.last_err_hash.is_none()
            {
                entry.sig = Some(new_sig);
            }
        }
        return;
    }
    let parsed = parse(&raw);
    let mut log_parse_err = false;
    let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
    match parsed {
        Some(value) => {
            guard.insert(
                data_dir.to_path_buf(),
                CachedJsonAsset {
                    sig: Some(new_sig),
                    content_hash: hash,
                    last_err_hash: None,
                    value: Arc::new(value),
                },
            );
        }
        None => {
            log_parse_err = true;
            if let Some(entry) = guard.get_mut(data_dir) {
                entry.sig = Some(new_sig);
                entry.last_err_hash = Some(hash);
            } else {
                guard.insert(
                    data_dir.to_path_buf(),
                    CachedJsonAsset {
                        sig: Some(new_sig),
                        content_hash: 0,
                        last_err_hash: Some(hash),
                        value: Arc::clone(fallback),
                    },
                );
            }
        }
    }
    drop(guard);
    if log_parse_err {
        eprintln!(
            "l2-server: {label} hot-reload parse failed ({}); keeping previous value for this data_dir",
            asset_path.display()
        );
    }
}

#[inline]
fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

fn normalize_newlines(raw: &str) -> String {
    if raw.contains('\r') {
        raw.replace("\r\n", "\n").replace('\r', "\n")
    } else {
        raw.to_string()
    }
}

fn admin_shop_cache() -> &'static Mutex<HashMap<PathBuf, CachedJsonAsset<AdminShopCatalog>>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, CachedJsonAsset<AdminShopCatalog>>>> =
        OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn admin_buff_cache() -> &'static Mutex<HashMap<PathBuf, CachedJsonAsset<AdminBuffConfig>>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, CachedJsonAsset<AdminBuffConfig>>>> =
        OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn admin_config_cache() -> &'static Mutex<HashMap<PathBuf, CachedJsonAsset<AdminConfig>>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, CachedJsonAsset<AdminConfig>>>> =
        OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn admin_pet_gear_cache() -> &'static Mutex<HashMap<PathBuf, CachedJsonAsset<HashSet<u32>>>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, CachedJsonAsset<HashSet<u32>>>>> =
        OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn admin_html_cache() -> &'static Mutex<HashMap<PathBuf, AdminHtmlDirCache>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, AdminHtmlDirCache>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn parse_u32_array(val: Option<&JsonValue>) -> Option<Vec<u32>> {
    let arr = val?.as_array()?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        out.push(item.as_u32()?);
    }
    Some(out)
}

fn parse_pet_gear_ids(raw: &str) -> Option<HashSet<u32>> {
    let root = parse_json(raw).ok()?;
    let gear = root.get("gear")?.as_object()?;
    let mut out = HashSet::with_capacity(gear.len());
    for key in gear.keys() {
        if let Ok(id) = key.parse::<u32>() {
            out.insert(id);
        }
    }
    Some(out)
}

fn parse_admin_config(raw: &str) -> Option<AdminConfig> {
    let JsonValue::Object(obj) = parse_json(raw).ok()? else {
        return None;
    };
    const ALLOWED: &[&str] = &[
        "savedLocationsPageSize",
        "petFoodIds",
        "petSummonIds",
        "heroWeaponIds",
        "nonPlayerCasArmorIds",
    ];
    if obj.keys().any(|k| !ALLOWED.contains(&k.as_str())) {
        return None;
    }
    let page_raw = obj.get("savedLocationsPageSize")?.as_i64()?;
    if !(1..=50).contains(&page_raw) {
        return None;
    }
    let saved_locations_page_size = usize::try_from(page_raw).ok()?;
    let pet_food_ids = parse_u32_array(obj.get("petFoodIds"))?;
    let pet_summon_ids = parse_u32_array(obj.get("petSummonIds"))?;
    let hero_weapon_ids = parse_u32_array(obj.get("heroWeaponIds"))?;
    let hero_weapon_set = hero_weapon_ids.iter().copied().collect();
    let non_player_cas_armor_ids = parse_u32_array(obj.get("nonPlayerCasArmorIds"))?
        .into_iter()
        .collect();
    Some(AdminConfig {
        saved_locations_page_size,
        pet_food_ids,
        pet_summon_ids,
        hero_weapon_ids,
        hero_weapon_set,
        non_player_cas_armor_ids,
    })
}

fn parse_admin_buff_config(raw: &str) -> Option<AdminBuffConfig> {
    let JsonValue::Object(obj) = parse_json(raw).ok()? else {
        return None;
    };
    const ALLOWED: &[&str] = &[
        "durationMs",
        "defaultProfile",
        "servitorProfile",
        "profiles",
        "classGroups",
    ];
    if obj.keys().any(|k| !ALLOWED.contains(&k.as_str())) {
        return None;
    }
    let duration_raw = obj.get("durationMs")?.as_i64()?;
    if !(1..=86_400_000).contains(&duration_raw) {
        return None;
    }
    let duration_ms = u64::try_from(duration_raw).ok()?;
    let default_profile = obj.get("defaultProfile")?.as_str()?.to_string();
    let servitor_profile = obj.get("servitorProfile")?.as_str()?.to_string();
    let profiles_obj = obj.get("profiles")?.as_object()?;
    if profiles_obj.is_empty() {
        return None;
    }
    let mut profiles = HashMap::with_capacity(profiles_obj.len());
    for (name, val) in profiles_obj {
        let arr = val.as_array()?;
        let mut entries = Vec::with_capacity(arr.len());
        for pair in arr {
            let pair_arr = pair.as_array()?;
            if pair_arr.len() != 2 {
                return None;
            }
            let skill_id = pair_arr[0].as_u32()?;
            let level_raw = pair_arr[1].as_i64()?;
            if skill_id == 0 || level_raw <= 0 {
                return None;
            }
            let level = i32::try_from(level_raw).ok()?;
            entries.push((skill_id, level));
        }
        profiles.insert(name.clone(), entries);
    }
    if !profiles.contains_key(&default_profile) || !profiles.contains_key(&servitor_profile) {
        return None;
    }
    let groups_arr = obj.get("classGroups")?.as_array()?;
    let mut seen_class_ids: HashSet<i32> = HashSet::new();
    let mut class_groups = Vec::with_capacity(groups_arr.len());
    for group_val in groups_arr {
        let group_obj = group_val.as_object()?;
        if group_obj
            .keys()
            .any(|k| k != "name" && k != "profile" && k != "classIds")
        {
            return None;
        }
        let name = group_obj.get("name")?.as_str()?.to_string();
        let profile = group_obj.get("profile")?.as_str()?.to_string();
        if name.is_empty() || !profiles.contains_key(&profile) {
            return None;
        }
        let ids_arr = group_obj.get("classIds")?.as_array()?;
        let mut class_ids = HashSet::with_capacity(ids_arr.len());
        for id_val in ids_arr {
            let id_raw = id_val.as_i64()?;
            if id_raw < 0 {
                return None;
            }
            let cid = i32::try_from(id_raw).ok()?;
            if !seen_class_ids.insert(cid) {
                return None;
            }
            class_ids.insert(cid);
        }
        class_groups.push(AdminBuffClassGroup {
            name,
            profile,
            class_ids,
        });
    }
    Some(AdminBuffConfig {
        duration_ms,
        default_profile,
        servitor_profile,
        profiles,
        class_groups,
    })
}

fn admin_config() -> Arc<AdminConfig> {
    static EMBEDDED: OnceLock<Arc<AdminConfig>> = OnceLock::new();
    Arc::clone(EMBEDDED.get_or_init(|| {
        Arc::new(parse_admin_config(ADMIN_CONFIG_JSON).unwrap_or(AdminConfig {
            saved_locations_page_size: 8,
            pet_food_ids: Vec::new(),
            pet_summon_ids: Vec::new(),
            hero_weapon_ids: Vec::new(),
            hero_weapon_set: HashSet::new(),
            non_player_cas_armor_ids: HashSet::new(),
        }))
    }))
}

fn admin_config_for(data_dir: &Path) -> Arc<AdminConfig> {
    let guard = admin_config_cache().lock().unwrap_or_else(|e| e.into_inner());
    guard
        .get(data_dir)
        .map(|entry| Arc::clone(&entry.value))
        .unwrap_or_else(admin_config)
}

fn admin_buff_config() -> Arc<AdminBuffConfig> {
    static EMBEDDED: OnceLock<Arc<AdminBuffConfig>> = OnceLock::new();
    Arc::clone(EMBEDDED.get_or_init(|| {
        Arc::new(
            parse_admin_buff_config(ADMIN_BUFFS_JSON).unwrap_or(AdminBuffConfig {
                duration_ms: 20 * 60 * 1000,
                default_profile: "melee".to_string(),
                servitor_profile: "servitor".to_string(),
                profiles: HashMap::new(),
                class_groups: Vec::new(),
            }),
        )
    }))
}

fn admin_buff_config_for(data_dir: &Path) -> Arc<AdminBuffConfig> {
    let guard = admin_buff_cache().lock().unwrap_or_else(|e| e.into_inner());
    guard
        .get(data_dir)
        .map(|entry| Arc::clone(&entry.value))
        .unwrap_or_else(admin_buff_config)
}

fn admin_pet_gear_ids() -> Arc<HashSet<u32>> {
    static EMBEDDED: OnceLock<Arc<HashSet<u32>>> = OnceLock::new();
    Arc::clone(EMBEDDED.get_or_init(|| {
        Arc::new(parse_pet_gear_ids(PET_GEAR_JSON).unwrap_or_default())
    }))
}

fn admin_pet_gear_ids_for(data_dir: &Path) -> Arc<HashSet<u32>> {
    let guard = admin_pet_gear_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    guard
        .get(data_dir)
        .map(|entry| Arc::clone(&entry.value))
        .unwrap_or_else(admin_pet_gear_ids)
}

fn parse_admin_shop_source(val: JsonValue) -> Option<AdminShopSource> {
    match val {
        JsonValue::Array(arr) => Some(AdminShopSource::ExplicitIds {
            ids: arr.iter().filter_map(JsonValue::as_u32).collect(),
            enchant: 0,
        }),
        JsonValue::String(tag) => Some(AdminShopSource::KindTag { tag, enchant: None }),
        JsonValue::Object(mut obj) => {
            if obj.keys().any(|k| k != "items" && k != "enchant") {
                return None;
            }
            let enchant = match obj.remove("enchant") {
                None => None,
                Some(ev) => Some(i16::try_from(ev.as_i64()?).ok().filter(|&v| v >= 0)?),
            };
            match obj.remove("items")? {
                JsonValue::Array(arr) => {
                    let mut ids = Vec::with_capacity(arr.len());
                    for item in &arr {
                        ids.push(item.as_u32()?);
                    }
                    Some(AdminShopSource::ExplicitIds {
                        ids,
                        enchant: enchant.unwrap_or(0),
                    })
                }
                JsonValue::String(tag) => Some(AdminShopSource::KindTag { tag, enchant }),
                _ => None,
            }
        }
        _ => None,
    }
}

fn parse_admin_shop_catalog(
    shop_json_raw: &str,
    fallback_b_grade: Option<&HashSet<u32>>,
    fallback_tattoo_armor: Option<&HashSet<u32>>,
) -> Option<AdminShopCatalog> {
    let JsonValue::Object(map) = parse_json(shop_json_raw).ok()? else {
        return None;
    };
    let mut categories = HashMap::new();
    for (k, v) in map {
        if matches!(v, JsonValue::Object(_)) {
            let source = parse_admin_shop_source(v)?;
            categories.insert(k, source);
        } else if let Some(source) = parse_admin_shop_source(v) {
            categories.insert(k, source);
        }
    }
    let b_grade_armor_ids = match categories.get("armor-b") {
        Some(AdminShopSource::ExplicitIds { ids, .. }) if !ids.is_empty() => {
            ids.iter().copied().collect()
        }
        _ => fallback_b_grade.cloned().unwrap_or_default(),
    };
    let tattoo_armor_ids = match categories.get("tattoo-armor") {
        Some(AdminShopSource::ExplicitIds { ids, .. }) => ids.iter().copied().collect(),
        _ => fallback_tattoo_armor.cloned().unwrap_or_default(),
    };
    Some(AdminShopCatalog {
        categories,
        b_grade_armor_ids,
        tattoo_armor_ids,
    })
}

fn admin_shop_catalog() -> Arc<AdminShopCatalog> {
    static EMBEDDED: OnceLock<Arc<AdminShopCatalog>> = OnceLock::new();
    Arc::clone(EMBEDDED.get_or_init(|| {
        Arc::new(
            parse_admin_shop_catalog(ADMIN_SHOP_JSON, None, None).unwrap_or(AdminShopCatalog {
                categories: HashMap::new(),
                b_grade_armor_ids: HashSet::new(),
                tattoo_armor_ids: HashSet::new(),
            }),
        )
    }))
}

#[allow(clippy::too_many_arguments)]
fn refresh_single_html_file(
    path: &Path,
    key: &str,
    now: SystemTime,
    force_recheck: bool,
    prev_sigs: &HashMap<String, ((Option<SystemTime>, u64), u64)>,
    prev_file_errs: &HashMap<String, u64>,
    seen_keys: &mut HashSet<String>,
    clear_err_keys: &mut Vec<String>,
    file_errs: &mut Vec<(String, u64, String)>,
    updates: &mut Vec<(String, CachedAdminHtml)>,
) {
    let meta = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            clear_err_keys.push(key.to_string());
            return;
        }
        Err(err) => {
            seen_keys.insert(key.to_string());
            file_errs.push((
                key.to_string(),
                io_error_hash("html_stat", &err),
                format!("stat failed ({}): {err}", path.display()),
            ));
            return;
        }
    };
    let sig = (meta.modified().ok(), meta.len());
    let prev = prev_sigs.get(key).copied();
    if !force_recheck
        && !prev_file_errs.contains_key(key)
        && !should_reread_asset(prev.map(|(ps, _)| ps), sig, now)
    {
        seen_keys.insert(key.to_string());
        return;
    }
    let raw = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            clear_err_keys.push(key.to_string());
            return;
        }
        Err(err) => {
            seen_keys.insert(key.to_string());
            file_errs.push((
                key.to_string(),
                io_error_hash("html_read", &err),
                format!("read failed ({}): {err}", path.display()),
            ));
            return;
        }
    };
    seen_keys.insert(key.to_string());
    if prev_file_errs.contains_key(key) {
        clear_err_keys.push(key.to_string());
    }
    let hash = fnv1a_64(raw.as_bytes());
    if prev.is_some_and(|(ps, ph)| ph == hash && (force_recheck || ps == sig)) {
        return;
    }
    updates.push((
        key.to_string(),
        CachedAdminHtml {
            sig,
            content_hash: hash,
            html: normalize_newlines(&raw),
        },
    ));
}

/// Refreshes `<data_dir>/Admin/Shop/shop.json`, `<data_dir>/Admin/buffs.json`,
/// `<data_dir>/Admin/config.json`, `<data_dir>/Pets/c4-gear.json`,
/// `<data_dir>/Html/Admin/*.html`, and `<data_dir>/Html/7070.html` caches outside the
/// `WorldState` lock and without holding any cache mutex during file I/O or parsing.
pub(super) fn refresh_admin_assets_from_disk(data_dir: &Path) {
    refresh_admin_assets_from_disk_inner(data_dir, false);
}

fn refresh_admin_assets_from_disk_inner(data_dir: &Path, force_recheck: bool) {
    let now = SystemTime::now();

    let embedded_shop = admin_shop_catalog();
    let shop_path = data_dir.join("Admin").join("Shop").join("shop.json");
    refresh_json_asset(
        admin_shop_cache(),
        data_dir,
        &shop_path,
        "admin shop",
        now,
        force_recheck,
        &embedded_shop,
        |raw| {
            parse_admin_shop_catalog(
                raw,
                Some(&embedded_shop.b_grade_armor_ids),
                Some(&embedded_shop.tattoo_armor_ids),
            )
        },
    );

    let embedded_buffs = admin_buff_config();
    let buffs_path = data_dir.join("Admin").join("buffs.json");
    refresh_json_asset(
        admin_buff_cache(),
        data_dir,
        &buffs_path,
        "admin buffs",
        now,
        force_recheck,
        &embedded_buffs,
        parse_admin_buff_config,
    );

    let embedded_config = admin_config();
    let config_path = data_dir.join("Admin").join("config.json");
    refresh_json_asset(
        admin_config_cache(),
        data_dir,
        &config_path,
        "admin config",
        now,
        force_recheck,
        &embedded_config,
        parse_admin_config,
    );

    let embedded_pet_gear = admin_pet_gear_ids();
    let pet_gear_path = data_dir.join("Pets").join("c4-gear.json");
    refresh_json_asset(
        admin_pet_gear_cache(),
        data_dir,
        &pet_gear_path,
        "admin pet gear",
        now,
        force_recheck,
        &embedded_pet_gear,
        parse_pet_gear_ids,
    );

    // Refresh Html/Admin/*.html and Html/7070.html (outside WorldState and cache mutexes).
    let (prev_sigs, prev_file_errs): (
        HashMap<String, ((Option<SystemTime>, u64), u64)>,
        HashMap<String, u64>,
    ) = {
        let guard = admin_html_cache().lock().unwrap_or_else(|e| e.into_inner());
        guard
            .get(data_dir)
            .map(|c| {
                let sigs = c
                    .files
                    .iter()
                    .map(|(k, v)| (k.clone(), (v.sig, v.content_hash)))
                    .collect();
                (sigs, c.file_err_hashes.clone())
            })
            .unwrap_or_default()
    };
    let mut updates: Vec<(String, CachedAdminHtml)> = Vec::new();
    let mut seen_keys: HashSet<String> = HashSet::new();
    let mut clear_err_keys: Vec<String> = Vec::new();
    let mut file_errs: Vec<(String, u64, String)> = Vec::new();
    let mut first_entry_err: Option<(u64, String)> = None;
    let mut had_entry_err = false;
    let mut admin_dir_missing = false;
    let mut admin_dir_err: Option<(u64, String)> = None;

    let html_dir = data_dir.join("Html").join("Admin");
    match std::fs::read_dir(&html_dir) {
        Ok(entries) => {
            for entry_res in entries {
                let entry = match entry_res {
                    Ok(e) => e,
                    Err(err) => {
                        had_entry_err = true;
                        if first_entry_err.is_none() {
                            first_entry_err =
                                Some((io_error_hash("html_entry", &err), format!("{err}")));
                        }
                        continue;
                    }
                };
                let path = entry.path();
                if path.extension().and_then(|s| s.to_str()) != Some("html") {
                    continue;
                }
                let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                    continue;
                };
                let key = format!("Admin/{stem}");
                if !super::npc_dialog::is_safe_html_target(&key) {
                    continue;
                }
                refresh_single_html_file(
                    &path,
                    &key,
                    now,
                    force_recheck,
                    &prev_sigs,
                    &prev_file_errs,
                    &mut seen_keys,
                    &mut clear_err_keys,
                    &mut file_errs,
                    &mut updates,
                );
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            admin_dir_missing = true;
        }
        Err(err) => {
            had_entry_err = true;
            admin_dir_err = Some((
                io_error_hash("html_dir", &err),
                format!(
                    "l2-server: admin html dir read failed ({}): {err}; keeping cached pages",
                    html_dir.display()
                ),
            ));
        }
    }

    // Class-transfer dialog linked from Admin/main.html (`bypass -h html 7070`).
    let class_html_path = data_dir.join("Html").join("7070.html");
    refresh_single_html_file(
        &class_html_path,
        "7070",
        now,
        force_recheck,
        &prev_sigs,
        &prev_file_errs,
        &mut seen_keys,
        &mut clear_err_keys,
        &mut file_errs,
        &mut updates,
    );

    let mut logs_to_emit: Vec<String> = Vec::new();
    let mut guard = admin_html_cache().lock().unwrap_or_else(|e| e.into_inner());
    if admin_dir_missing && seen_keys.is_empty() && updates.is_empty() && file_errs.is_empty() {
        guard.remove(data_dir);
        return;
    }
    let dir_cache = guard.entry(data_dir.to_path_buf()).or_default();
    match admin_dir_err {
        Some((err_hash, msg)) => {
            if dir_cache.last_dir_err_hash != Some(err_hash) {
                dir_cache.last_dir_err_hash = Some(err_hash);
                logs_to_emit.push(msg);
            }
        }
        None => {
            dir_cache.last_dir_err_hash = None;
        }
    }
    match first_entry_err {
        Some((err_hash, msg)) => {
            if dir_cache.last_entry_err_hash != Some(err_hash) {
                dir_cache.last_entry_err_hash = Some(err_hash);
                logs_to_emit.push(format!(
                    "l2-server: admin html dir entry failed ({}): {msg}; keeping cached pages",
                    html_dir.display()
                ));
            }
        }
        None => {
            dir_cache.last_entry_err_hash = None;
        }
    }
    if admin_dir_missing {
        dir_cache
            .files
            .retain(|k, _| !k.starts_with("Admin/") && seen_keys.contains(k));
        dir_cache
            .file_err_hashes
            .retain(|k, _| !k.starts_with("Admin/") && seen_keys.contains(k));
    } else if !had_entry_err {
        dir_cache.files.retain(|k, _| seen_keys.contains(k));
        dir_cache.file_err_hashes.retain(|k, _| seen_keys.contains(k));
    } else if !seen_keys.contains("7070") {
        dir_cache.files.remove("7070");
        dir_cache.file_err_hashes.remove("7070");
    }
    for k in clear_err_keys {
        dir_cache.file_err_hashes.remove(&k);
    }
    for (k, err_hash, msg) in file_errs {
        if dir_cache.file_err_hashes.get(&k).copied() != Some(err_hash) {
            dir_cache.file_err_hashes.insert(k, err_hash);
            logs_to_emit.push(format!(
                "l2-server: admin html hot-reload {msg}; keeping cached page"
            ));
        }
    }
    for (k, v) in updates {
        dir_cache.file_err_hashes.remove(&k);
        dir_cache.files.insert(k, v);
    }
    drop(guard);
    for line in logs_to_emit {
        eprintln!("{line}");
    }
}

/// Returns the cached admin shop catalog snapshot with zero disk I/O inside `WorldState` lock.
fn admin_shop_catalog_for(data_dir: &Path) -> Arc<AdminShopCatalog> {
    let guard = admin_shop_cache().lock().unwrap_or_else(|e| e.into_inner());
    guard
        .get(data_dir)
        .map(|entry| Arc::clone(&entry.value))
        .unwrap_or_else(admin_shop_catalog)
}

/// Returns an `Admin/*` (or `7070` class-transfer) HTML snapshot from the per-`data_dir`
/// hot-reload cache (zero disk I/O under `WorldState` lock), falling back to
/// `world_data.html_pages` with zero allocation for other targets.
pub(super) fn load_admin_html_live<'a>(
    data_dir: &Path,
    world_data: &'a LoadedWorldData,
    target: &str,
) -> Option<Cow<'a, str>> {
    if !super::npc_dialog::is_safe_html_target(target) {
        return None;
    }
    if target.starts_with("Admin/") || target == "7070" {
        let guard = admin_html_cache().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(html) = guard
            .get(data_dir)
            .and_then(|c| c.files.get(target))
            .map(|entry| entry.html.clone())
        {
            return Some(Cow::Owned(html));
        }
    }
    world_data
        .html_pages
        .get(target)
        .map(|s| Cow::Borrowed(s.as_str()))
}

const ADMIN_WATCHER_DEBOUNCE: Duration = Duration::from_millis(100);

const ADMIN_RELOAD_COOLDOWN: Duration = Duration::from_secs(1);

#[derive(Default)]
struct AdminWatcherState {
    shutdown: bool,
    reload: bool,
    rewatch: bool,
}

type AdminWatcherSignal = Arc<(Mutex<AdminWatcherState>, Condvar)>;
type WatcherRegistryEntry = (u64, AdminWatcherSignal);
type WatcherRegistryMap = HashMap<PathBuf, Vec<WatcherRegistryEntry>>;

struct AdminReloadSlot {
    last_request: Instant,
    in_flight: bool,
}

fn next_admin_watcher_id() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT_ID: AtomicU64 = AtomicU64::new(1);
    NEXT_ID.fetch_add(1, Ordering::Relaxed)
}

fn admin_watcher_registry() -> &'static Mutex<WatcherRegistryMap> {
    static REG: OnceLock<Mutex<WatcherRegistryMap>> = OnceLock::new();
    REG.get_or_init(|| Mutex::new(HashMap::new()))
}

fn admin_reload_slots() -> &'static Mutex<HashMap<PathBuf, AdminReloadSlot>> {
    static SLOTS: OnceLock<Mutex<HashMap<PathBuf, AdminReloadSlot>>> = OnceLock::new();
    SLOTS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn unregister_admin_watcher(data_dir: &Path, id: u64) {
    let mut guard = admin_watcher_registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if let Some(entries) = guard.get_mut(data_dir) {
        entries.retain(|(entry_id, _)| *entry_id != id);
        if entries.is_empty() {
            guard.remove(data_dir);
        }
    }
}

fn signal_admin_watcher(signal: &AdminWatcherSignal, reload: bool, rewatch: bool, shutdown: bool) {
    let (lock, cvar) = &**signal;
    let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
    if reload {
        st.reload = true;
    }
    if rewatch {
        st.rewatch = true;
    }
    if shutdown {
        st.shutdown = true;
    }
    drop(st);
    cvar.notify_all();
}

fn try_signal_watchers_reload_and_rewatch(data_dir: &Path) -> bool {
    let signals: Vec<AdminWatcherSignal> = {
        let guard = admin_watcher_registry()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        guard
            .get(data_dir)
            .map(|entries| entries.iter().map(|(_, sig)| Arc::clone(sig)).collect())
            .unwrap_or_default()
    };
    if signals.is_empty() {
        return false;
    }
    for sig in &signals {
        signal_admin_watcher(sig, true, true, false);
    }
    true
}

fn admin_watched_dirs(data_dir: &Path) -> [PathBuf; 5] {
    [
        data_dir.join("Admin"),
        data_dir.join("Admin").join("Shop"),
        data_dir.join("Pets"),
        data_dir.join("Html").join("Admin"),
        data_dir.join("Html"),
    ]
}

fn is_relevant_admin_event(data_dir: &Path, event: &notify::Event) -> bool {
    if matches!(event.kind, notify::EventKind::Access(_)) {
        return false;
    }
    if event.paths.is_empty() {
        return true;
    }
    let admin_dir = data_dir.join("Admin");
    let shop_dir = admin_dir.join("Shop");
    let pets_dir = data_dir.join("Pets");
    let html_dir = data_dir.join("Html");
    let html_admin_dir = html_dir.join("Admin");
    event.paths.iter().any(|p| {
        let Some(parent) = p.parent() else {
            return false;
        };
        let Some(name) = p.file_name().and_then(|s| s.to_str()) else {
            return false;
        };
        if parent == shop_dir {
            name == "shop.json"
        } else if parent == admin_dir {
            matches!(name, "buffs.json" | "config.json" | "Shop")
        } else if parent == pets_dir {
            name == "c4-gear.json"
        } else if parent == html_admin_dir {
            name.ends_with(".html")
        } else if parent == html_dir {
            matches!(name, "7070.html" | "Admin")
        } else {
            false
        }
    })
}

fn ensure_admin_watches(
    watcher: &mut notify::RecommendedWatcher,
    data_dir: &Path,
    watched: &mut HashSet<PathBuf>,
    force_rewatch: bool,
) -> bool {
    use notify::Watcher;
    if force_rewatch {
        for p in watched.drain() {
            let _ = watcher.unwatch(&p);
        }
    } else {
        watched.retain(|p| {
            if p.is_dir() {
                true
            } else {
                let _ = watcher.unwatch(p);
                false
            }
        });
    }
    let mut added_any = false;
    for dir in admin_watched_dirs(data_dir) {
        if watched.contains(&dir) || !dir.is_dir() {
            continue;
        }
        if let Err(err) = watcher.watch(&dir, notify::RecursiveMode::NonRecursive) {
            eprintln!(
                "l2-server: admin watcher failed to watch ({}): {err}",
                dir.display()
            );
            continue;
        }
        watched.insert(dir);
        added_any = true;
    }
    added_any
}

/// Kernel event-driven watcher (`inotify` on Linux, `FSEvents` on macOS, `ReadDirectoryChangesW`
/// on Windows) that keeps admin panel JSON/HTML caches fresh with zero tick-loop polling.
pub(super) struct AdminAssetWatcher {
    data_dir: PathBuf,
    registry_id: Option<u64>,
    signal: AdminWatcherSignal,
    thread: Option<thread::JoinHandle<()>>,
}

impl AdminAssetWatcher {
    pub(super) fn spawn(data_dir: PathBuf) -> io::Result<Self> {
        let signal: AdminWatcherSignal = Arc::new((Mutex::new(AdminWatcherState::default()), Condvar::new()));
        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<bool>(1);
        let event_signal = Arc::clone(&signal);
        let worker_signal = Arc::clone(&signal);
        let filter_dir = data_dir.clone();
        let reg_signal = Arc::clone(&signal);
        let thread_dir = data_dir.clone();
        let thread = thread::Builder::new()
            .name("l2-admin-watch".to_string())
            .spawn(move || {
                let err_dir = filter_dir.clone();
                let mut watcher = match notify::recommended_watcher(
                    move |res: notify::Result<notify::Event>| match res {
                        Ok(event) if is_relevant_admin_event(&filter_dir, &event) => {
                            signal_admin_watcher(&event_signal, true, false, false);
                        }
                        Ok(_) => {}
                        Err(err) => {
                            eprintln!(
                                "l2-server: admin watcher error ({}): {err}",
                                err_dir.display()
                            );
                        }
                    },
                ) {
                    Ok(w) => w,
                    Err(err) => {
                        eprintln!(
                            "l2-server: admin file watcher disabled ({}): {err}; use admin-reload",
                            thread_dir.display()
                        );
                        let _ = ready_tx.send(false);
                        return;
                    }
                };
                let mut watched = HashSet::new();
                let _ = ensure_admin_watches(&mut watcher, &thread_dir, &mut watched, false);
                // Signal readiness only after OS watches are registered so no write right after
                // `spawn()` returns can race ahead of `inotify_add_watch`.
                let _ = ready_tx.send(true);

                let (lock, cvar) = &*worker_signal;
                loop {
                    let (mut should_reload, mut should_rewatch) = {
                        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
                        while !st.shutdown && !st.reload && !st.rewatch {
                            st = cvar.wait(st).unwrap_or_else(|e| e.into_inner());
                        }
                        if st.shutdown {
                            break;
                        }
                        let pair = (st.reload, st.rewatch);
                        st.reload = false;
                        st.rewatch = false;
                        pair
                    };

                    // Coalesce event bursts (e.g. editor write -> rename -> chmod) while allowing
                    // immediate `shutdown` preemption.
                    let deadline = Instant::now() + ADMIN_WATCHER_DEBOUNCE;
                    let mut should_shutdown = false;
                    {
                        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
                        while !st.shutdown {
                            let Some(wait) = deadline.checked_duration_since(Instant::now()) else {
                                break;
                            };
                            let (next_st, wait_res) = cvar
                                .wait_timeout(st, wait)
                                .unwrap_or_else(|e| e.into_inner());
                            st = next_st;
                            if st.shutdown {
                                should_shutdown = true;
                                break;
                            }
                            if wait_res.timed_out() {
                                break;
                            }
                        }
                        if !should_shutdown {
                            should_reload |= st.reload;
                            should_rewatch |= st.rewatch;
                            st.reload = false;
                            st.rewatch = false;
                        }
                    }
                    if should_shutdown {
                        break;
                    }
                    if (should_reload || should_rewatch)
                        && ensure_admin_watches(&mut watcher, &thread_dir, &mut watched, should_rewatch)
                    {
                        should_reload = true;
                    }
                    if should_reload {
                        refresh_admin_assets_from_disk_inner(&thread_dir, true);
                    }
                }
            })?;

        let started_ok = ready_rx.recv().map_err(|_| {
            io::Error::other("admin watcher thread exited before signaling readiness")
        })?;
        let registry_id = if started_ok {
            let id = next_admin_watcher_id();
            let mut guard = admin_watcher_registry()
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            guard
                .entry(data_dir.clone())
                .or_default()
                .push((id, reg_signal));
            Some(id)
        } else {
            None
        };

        Ok(Self {
            data_dir,
            registry_id,
            signal,
            thread: Some(thread),
        })
    }

    pub(super) fn stop(&mut self) {
        if let Some(id) = self.registry_id.take() {
            unregister_admin_watcher(&self.data_dir, id);
        }
        signal_admin_watcher(&self.signal, false, false, true);
        if let Some(jh) = self.thread.take() {
            let _ = jh.join();
        }
    }
}

impl Drop for AdminAssetWatcher {
    fn drop(&mut self) {
        self.stop();
    }
}

struct AdminReloadInFlightGuard {
    data_dir: PathBuf,
}

impl Drop for AdminReloadInFlightGuard {
    fn drop(&mut self) {
        let mut guard = admin_reload_slots()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(slot) = guard.get_mut(&self.data_dir) {
            slot.in_flight = false;
        }
    }
}

/// Handles `bypass -h admin-reload` by scheduling a coalesced, rate-limited forced disk reload
/// and watch re-registration outside the `WorldState` lock.
pub(super) fn handle_bypass_admin_reload(
    _runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    _parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(char_id) = state.sessions.get(&conn_id).and_then(|s| {
        if s.phase != ConnPhase::InWorld || !s.active_admin_panel {
            return None;
        }
        Some(s.actor.as_ref()?.char_id)
    }) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let data_dir = state.sim.config.data_dir.clone();
    let now = Instant::now();
    let has_watcher = {
        let guard = admin_watcher_registry()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        guard.get(&data_dir).is_some_and(|e| !e.is_empty())
    };
    let throttled = {
        let mut guard = admin_reload_slots()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        guard.retain(|_, slot| {
            slot.in_flight || now.duration_since(slot.last_request) < Duration::from_secs(60)
        });
        if let Some(slot) = guard.get_mut(&data_dir) {
            if slot.in_flight || now.duration_since(slot.last_request) < ADMIN_RELOAD_COOLDOWN {
                true
            } else {
                slot.last_request = now;
                slot.in_flight = !has_watcher;
                false
            }
        } else {
            guard.insert(
                data_dir.clone(),
                AdminReloadSlot {
                    last_request: now,
                    in_flight: !has_watcher,
                },
            );
            false
        }
    };
    let text = if throttled {
        "Admin reload already requested."
    } else if try_signal_watchers_reload_and_rewatch(&data_dir) {
        let mut guard = admin_reload_slots()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(slot) = guard.get_mut(&data_dir) {
            slot.in_flight = false;
        }
        "Admin reload scheduled."
    } else {
        let bg_dir = data_dir.clone();
        match thread::Builder::new()
            .name("l2-admin-reload".to_string())
            .spawn(move || {
                let _guard = AdminReloadInFlightGuard {
                    data_dir: bg_dir.clone(),
                };
                refresh_admin_assets_from_disk_inner(&bg_dir, true);
            }) {
            Ok(_) => "Admin reload scheduled.",
            Err(err) => {
                let mut guard = admin_reload_slots()
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                if let Some(slot) = guard.get_mut(&data_dir) {
                    slot.in_flight = false;
                }
                eprintln!("l2-server: failed to spawn admin reload thread: {err}");
                "Admin reload failed to start."
            }
        }
    };
    let msg = encode_speak(
        i32::try_from(char_id).unwrap_or(0),
        10,
        "Admin",
        text,
    );
    queue_send(&mut state.sessions, conn_id, &msg, outbound);
}

/// Opens the `.admin` panel (`Actor/Generics/AdminPanel.js`).
pub(super) fn open_admin_panel(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(char_id) = state.sessions.get_mut(&conn_id).and_then(|s| {
        if s.phase != ConnPhase::InWorld {
            return None;
        }
        let char_id = s.actor.as_ref()?.char_id;
        s.active_admin_panel = true;
        s.active_npc_talk = None;
        s.active_npc_shop = None;
        s.active_npc_sell_shop = None;
        s.active_warehouse = None;
        Some(char_id)
    }) else {
        return;
    };

    let html = load_admin_html_live(&state.sim.config.data_dir, world_data, "Admin/main")
        .unwrap_or(Cow::Borrowed("<html><body>Admin panel unavailable.</body></html>"));
    send_npc_html(&mut state.sessions, conn_id, char_id as u32, &html, outbound);
}

pub(super) fn broadcast_char_info_to_viewers(
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let neighbors: Vec<i64> = state
        .sessions
        .get(&conn_id)
        .map(|s| s.known_actors.iter().copied().collect())
        .unwrap_or_default();
    if let Some((_, ci_pkt)) = live_char_info_for_session(state, conn_id) {
        for other_id in neighbors {
            if let Some(&other_conn) = state.char_to_conn.get(&other_id) {
                queue_send(&mut state.sessions, other_conn, &ci_pkt, outbound);
            }
        }
    }
}

/// Handles `bypass -h admin-set-level <level>` (`AdminSetLevel.js`).
pub(super) fn handle_bypass_admin_set_level(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((char_id, actor_name, class_id, prev_level)) = state.sessions.get(&conn_id).and_then(|s| {
        if s.phase != ConnPhase::InWorld {
            return None;
        }
        let actor = s.actor.as_ref()?;
        Some((actor.char_id, actor.name.clone(), actor.class_id, actor.level))
    }) else {
        return;
    };

    let exp_table = runtime.world_data.static_world.experience();
    let max_level = state
        .sim
        .config
        .effective_max_level()
        .min(C4_MAX_LEVEL)
        .min(exp_table.max_level().max(1) as u32)
        .max(1) as i32;
    let parsed_level = parts
        .get(1)
        .and_then(|s| s.trim().parse::<f64>().ok())
        .filter(|v| v.is_finite())
        .map(|v| (v.floor() as i32).clamp(1, max_level));
    let Some(level) = parsed_level else {
        let speak = encode_speak(char_id as i32, CHAT_ALL, &actor_name, "Invalid level.");
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &speak, outbound);
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };

    let exp = exp_table.exp_for_level(level as u32).unwrap_or(0) as i64;

    let skip_auto_learn = parts
        .get(2)
        .is_some_and(|s| s.trim().eq_ignore_ascii_case("nolearn"));
    let skills = {
        let Ok(mut st) = runtime.store.lock() else {
            return;
        };
        let Some(existing) = st.character_by_id(char_id) else {
            return;
        };
        if st.record_experience(char_id, level, exp, existing.sp, true).is_err() {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        if skip_auto_learn {
            st.skills_for_character(char_id)
        } else {
            award_skills_for_class_and_level(
                &mut st,
                &runtime.world_data,
                char_id,
                class_id,
                level,
            )
        }
    };

    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.known_skills.clear();
        for &(sid, lv, passive) in &skills {
            session.known_skills.insert(sid, (lv, passive));
        }
    }

    let Some(ch) = load_actor_record_for_refresh(&runtime.store, state, conn_id, char_id) else {
        return;
    };
    let Some((ch, view, user_info_pkt, max_hp, max_mp, max_cp)) =
        refresh_actor_after_progression_change(
            &runtime.world_data,
            &runtime.store,
            state,
            conn_id,
            ch,
            outbound,
        )
    else {
        return;
    };
    if super::progression::is_pending_appear(state, conn_id) {
        super::progression::mark_pending_skills_list(state, conn_id);
        super::progression::mark_pending_shortcut_refresh(state, conn_id);
        super::progression::mark_pending_status_update(state, conn_id, true);
    } else {
        queue_send(&mut state.sessions, conn_id, &user_info_pkt, outbound);

        if let Ok(st) = runtime.store.lock() {
            send_skills_and_shortcut_refresh(&st, state, conn_id, char_id, &skills, outbound);
        }

        if level > prev_level {
            let social = encode_social_action(char_id as i32, 15);
            broadcast_to_player_and_viewers(state, conn_id, &social, outbound);
        }

        send_full_status_update(
            state,
            conn_id,
            &ch,
            &view,
            max_hp,
            max_hp,
            max_mp,
            max_mp,
            max_cp,
            max_cp,
            true,
            outbound,
        );
        broadcast_char_info_to_viewers(state, conn_id, outbound);
    }

    let msg = format!(
        "Level set to {level}. HP {}/{}, MP {}/{}, skills {}.",
        max_hp.round() as i64,
        max_hp.round() as i64,
        max_mp.round() as i64,
        max_mp.round() as i64,
        skills.len(),
    );
    let speak = encode_speak(char_id as i32, CHAT_ALL, &actor_name, &msg);
    queue_send(&mut state.sessions, conn_id, &speak, outbound);
}

fn parse_positive_int32(raw: Option<&str>) -> Option<i64> {
    let trimmed = raw?.trim();
    if trimmed.is_empty() || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let val = trimmed.parse::<i64>().ok()?;
    if (1..=i64::from(i32::MAX)).contains(&val) {
        Some(val)
    } else {
        None
    }
}

/// Handles `bypass -h admin-give-sp <targetName> <amount>`.
pub(super) fn handle_bypass_admin_give_sp(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(admin_name) = state.sessions.get(&conn_id).and_then(|s| {
        if s.phase != ConnPhase::InWorld {
            return None;
        }
        Some(s.actor.as_ref()?.name.clone())
    }) else {
        return;
    };
    let target_name = parts.get(1).map(|s| s.trim()).unwrap_or("");
    let Some(amount) = parse_positive_int32(parts.get(2).copied()) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    if target_name.is_empty() {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    let online_target = state.sessions.iter().find_map(|(&cid, s)| {
        if s.phase == ConnPhase::InWorld {
            let a = s.actor.as_ref()?;
            if a.name.eq_ignore_ascii_case(target_name) {
                return Some((cid, a.char_id, a.name.clone()));
            }
        }
        None
    });
    let Some((target_conn, target_char_id, target_real_name)) = online_target else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let updated_ok = {
        let Ok(mut st) = runtime.store.lock() else {
            return;
        };
        let Some(ch) = st.character_by_id(target_char_id) else {
            return;
        };
        let next_sp = ch.sp.saturating_add(amount).min(i64::from(i32::MAX));
        st.record_experience(target_char_id, ch.level, ch.exp, next_sp, true)
            .is_ok()
    };
    if !updated_ok {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    if let Some(ch) = load_actor_record_for_refresh(&runtime.store, state, target_conn, target_char_id)
        && let Some((_, _, ui_pkt, _, _, _)) = refresh_actor_after_progression_change(
            &runtime.world_data,
            &runtime.store,
            state,
            target_conn,
            ch,
            outbound,
        )
    {
        if !super::progression::is_pending_appear(state, target_conn) {
            queue_send(&mut state.sessions, target_conn, &ui_pkt, outbound);
        }
    }
    let speak = encode_speak(
        i32::try_from(target_char_id).unwrap_or(0),
        CHAT_ALL,
        &admin_name,
        &format!("Gave {amount} SP to {target_real_name}."),
    );
    queue_send(&mut state.sessions, conn_id, &speak, outbound);
}

/// Handles `bypass -h admin-give-adena <targetName> <amount>` (`AdminGiveAdena.js`).
pub(super) fn handle_bypass_admin_give_adena(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((admin_char_id, admin_name)) = state.sessions.get(&conn_id).and_then(|s| {
        if s.phase != ConnPhase::InWorld {
            return None;
        }
        let actor = s.actor.as_ref()?;
        Some((actor.char_id, actor.name.clone()))
    }) else {
        return;
    };

    let target_name = parts.get(1).map(|s| s.trim()).unwrap_or("");
    let Some(amount) = parse_positive_int32(parts.get(2).copied()) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    if target_name.is_empty() {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }

    let online_target = state.sessions.iter().find_map(|(&cid, s)| {
        if s.phase == ConnPhase::InWorld {
            let a = s.actor.as_ref()?;
            if a.name.eq_ignore_ascii_case(target_name) {
                return Some((cid, a.char_id, a.name.clone()));
            }
        }
        None
    });

    if let Some((target_conn, target_char_id, target_real_name)) = online_target {
        let overflow = {
            let mut st = match runtime.store.lock() {
                Ok(g) => g,
                Err(_) => return,
            };
            let Some(ch) = st.character_by_id(target_char_id) else {
                return;
            };
            let (current, _) = total_adena_of(&ch.items);
            if current < 0 || current >= i64::from(i32::MAX) || current + amount > i64::from(i32::MAX) {
                true
            } else {
                if st
                    .add_item(
                        target_char_id,
                        AddItemSpec {
                            self_id: ADENA_ITEM_ID,
                            name: "Adena".to_string(),
                            amount,
                            enchant: 0,
                            slot: 0,
                            stackable: true,
                        },
                    )
                    .is_err()
                {
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    return;
                }
                false
            }
        };

        if overflow {
            let msg = format!(
                "Cannot give {amount} Adena: total would exceed C4 limit ({}).",
                i32::MAX
            );
            let speak = encode_speak(admin_char_id as i32, CHAT_ALL, &admin_name, &msg);
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &speak, outbound);
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        refresh_actor_equipment_and_stats(
            &runtime.world_data,
            &runtime.store,
            state,
            target_conn,
            true,
            false,
            true,
            outbound,
        );
        let recv_msg = format!("Received {amount} Adena from Admin.");
        let recv_pkt = encode_speak(
            target_char_id as i32,
            CHAT_ALL,
            &target_real_name,
            &recv_msg,
        );
        queue_send(&mut state.sessions, target_conn, &recv_pkt, outbound);

        if target_conn != conn_id {
            let ok_msg = format!("Successfully gave {amount} Adena to {target_real_name}.");
            let ok_pkt = encode_speak(admin_char_id as i32, CHAT_ALL, &admin_name, &ok_msg);
            queue_send(&mut state.sessions, conn_id, &ok_pkt, outbound);
        }
        return;
    }

    let offline_result: Result<Option<String>, Option<()>> = {
        let Ok(mut st) = runtime.store.lock() else {
            return;
        };
        let Some(ch) = st.character_by_name(target_name) else {
            drop(st);
            let msg = format!("Character with name \"{target_name}\" does not exist.");
            let speak = encode_speak(admin_char_id as i32, CHAT_ALL, &admin_name, &msg);
            queue_send(&mut state.sessions, conn_id, &speak, outbound);
            return;
        };
        let (current, _) = total_adena_of(&ch.items);
        if current < 0 || current >= i64::from(i32::MAX) || current + amount > i64::from(i32::MAX) {
            Err(Some(()))
        } else if st
            .add_item(
                ch.id,
                AddItemSpec {
                    self_id: ADENA_ITEM_ID,
                    name: "Adena".to_string(),
                    amount,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .is_err()
        {
            Err(None)
        } else {
            Ok(Some(ch.name))
        }
    };

    match offline_result {
        Ok(Some(real_name)) => {
            let msg = format!("Successfully gave {amount} Adena to offline character {real_name}.");
            let speak = encode_speak(admin_char_id as i32, CHAT_ALL, &admin_name, &msg);
            queue_send(&mut state.sessions, conn_id, &speak, outbound);
        }
        Ok(None) | Err(None) => {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
        }
        Err(Some(())) => {
            let msg = format!(
                "Cannot give {amount} Adena: total would exceed C4 limit ({}).",
                i32::MAX
            );
            let speak = encode_speak(admin_char_id as i32, CHAT_ALL, &admin_name, &msg);
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &speak, outbound);
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
        }
    }
}

/// Handles `bypass -h admin-teleport <x> <y> <z>` (`AdminTeleport.js`).
pub(super) fn handle_bypass_admin_teleport(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(head) = state
        .sessions
        .get(&conn_id)
        .filter(|s| s.phase == ConnPhase::InWorld)
        .and_then(|s| s.actor.as_ref().map(|a| a.head))
    else {
        return;
    };

    let parse_coord = |idx: usize| -> Option<i32> {
        parts.get(idx)?.trim().parse::<i32>().ok()
    };
    let (Some(loc_x), Some(loc_y), Some(loc_z)) = (parse_coord(1), parse_coord(2), parse_coord(3))
    else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };

    if !teleport_to(
        runtime,
        state,
        conn_id,
        loc_x,
        loc_y,
        loc_z,
        head,
        false,
        outbound,
    ) {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
    }
}

fn point_in_polygon(px: f64, py: f64, poly: &[(i32, i32)]) -> bool {
    let mut inside = false;
    let n = poly.len();
    if n < 3 {
        return false;
    }
    let mut j = n - 1;
    for i in 0..n {
        let (xi, yi) = (f64::from(poly[i].0), f64::from(poly[i].1));
        let (xj, yj) = (f64::from(poly[j].0), f64::from(poly[j].1));
        let intersect = ((yi > py) != (yj > py))
            && (px < (xj - xi) * (py - yi) / ((yj - yi) + f64::EPSILON) + xi);
        if intersect {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Handles `bypass admin-teleport-random` (`AdminTeleportRandom.js`).
pub(super) fn handle_bypass_admin_spawn(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((px, py, pz, head)) = state
        .sessions
        .get(&conn_id)
        .filter(|s| s.phase == ConnPhase::InWorld && s.active_admin_panel)
        .and_then(|s| {
            let a = s.actor.as_ref()?;
            let snap = state.hot_world.get_entity(a.char_id as u32)?;
            Some((
                f64_to_i32(f64::from(snap.x)),
                f64_to_i32(f64::from(snap.y)),
                f64_to_i32(f64::from(snap.z)),
                a.head,
            ))
        })
    else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let Some(npc_id) = parts
        .get(1)
        .and_then(|v| v.trim().parse::<u32>().ok())
        .filter(|&id| id > 0)
    else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let parse_coord = |idx: usize, fallback: i32| -> Option<i32> {
        match parts.get(idx) {
            None => Some(fallback),
            Some(v) => v.trim().parse::<i32>().ok(),
        }
    };
    let (Some(x), Some(y), Some(z)) = (parse_coord(2, px), parse_coord(3, py), parse_coord(4, pz))
    else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    if !super::coords_within_world_bounds(x, y, z) {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    if super::npc_world::spawn_admin_npc(
        &runtime.world_data,
        state,
        npc_id,
        x,
        y,
        z,
        head,
        outbound,
    )
    .is_none()
    {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
    }
}

pub(super) fn handle_bypass_admin_teleport_random(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    _parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(class_id) = state
        .sessions
        .get(&conn_id)
        .filter(|s| s.phase == ConnPhase::InWorld)
        .and_then(|s| s.actor.as_ref().map(|a| a.class_id))
    else {
        return;
    };

    let head = (state.npc_world.rng.next_f64() * 65536.0).floor() as i32 & 0xFFFF;
    let spawns = &runtime.world_data.npc_spawns;
    let candidates: Vec<usize> = spawns
        .iter()
        .enumerate()
        .filter(|(_, a)| {
            !a.bounds.is_empty() || a.spawns.iter().any(|s| !s.coords.is_empty())
        })
        .map(|(i, _)| i)
        .collect();

    let (loc_x, loc_y, loc_z) = if candidates.is_empty() {
        let sp = runtime
            .world_data
            .default_spawn_for_class(class_id.max(0) as u32);
        (sp.loc_x, sp.loc_y, sp.loc_z)
    } else {
        let pick_idx = (state.npc_world.rng.next_f64() * (candidates.len() as f64))
            .floor()
            .min((candidates.len() - 1) as f64) as usize;
        let area = &spawns[candidates[pick_idx]];
        if area.bounds.len() >= 3 {
            let poly: Vec<(i32, i32)> = area.bounds.iter().map(|b| (b.loc_x, b.loc_y)).collect();
            let min_x = poly.iter().map(|p| p.0).min().unwrap_or(0);
            let max_x = poly.iter().map(|p| p.0).max().unwrap_or(0);
            let min_y = poly.iter().map(|p| p.1).min().unwrap_or(0);
            let max_y = poly.iter().map(|p| p.1).max().unwrap_or(0);
            let z = area.bounds[0].max_z;
            let mut chosen = None;
            for _ in 0..32 {
                let rx = f64::from(min_x)
                    + state.npc_world.rng.next_f64() * f64::from(max_x - min_x);
                let ry = f64::from(min_y)
                    + state.npc_world.rng.next_f64() * f64::from(max_y - min_y);
                if point_in_polygon(rx, ry, &poly) {
                    chosen = Some((rx.round() as i32, ry.round() as i32, z));
                    break;
                }
            }
            chosen.unwrap_or((area.bounds[0].loc_x, area.bounds[0].loc_y, z))
        } else if let Some(b) = area.bounds.first() {
            (b.loc_x, b.loc_y, b.max_z)
        } else {
            let pt = area
                .spawns
                .iter()
                .flat_map(|s| s.coords.iter())
                .next()
                .expect("candidate guaranteed coords");
            (pt.loc_x, pt.loc_y, pt.loc_z)
        }
    };

    if !teleport_to(
        runtime,
        state,
        conn_id,
        loc_x,
        loc_y,
        loc_z,
        head,
        false,
        outbound,
    ) {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
    }
}

fn render_saved_locations(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    char_id: i64,
    requested_page: usize,
    notice: &str,
    outbound: &mut Vec<OutboundCmd>,
) {
    let locations = {
        let Ok(st) = runtime.store.lock() else {
            return;
        };
        match st.fetch_saved_locations(char_id) {
            Ok(list) => list,
            Err(_) => {
                drop(st);
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
        }
    };

    let page_size = admin_config_for(&state.sim.config.data_dir).saved_locations_page_size;
    let pages = locations.len().div_ceil(page_size).max(1);
    let page = requested_page.min(pages - 1);
    let mut body = String::from(
        r#"<html><body><a action="bypass -h html Admin/teleport">Back to Teleports</a><br><center><font color="LEVEL">My Saved Locations</font></center><br>"#,
    );
    if !notice.is_empty() {
        body.push_str(&format!("{}<br><br>", html_esc(notice)));
    }
    body.push_str(
        r#"Save current position (optional name):<br><edit var="location_name" width=240 height=15 length=40><br><button value="Save" action="bypass -h admin-saved-locations save $location_name" width=75 height=21 back="L2UI_ch3.Btn1_normalOn" fore="L2UI_ch3.Btn1_normal"><br><br>"#,
    );
    if locations.is_empty() {
        body.push_str("No saved locations yet.<br>");
    } else {
        let start = page * page_size;
        let end = (start + page_size).min(locations.len());
        for loc in &locations[start..end] {
            body.push_str(&format!(
                r#"<font color="LEVEL">{}</font><br1>{}, {}, {}<br1><a action="bypass -h admin-saved-locations go {} {}">Teleport</a>&nbsp;&nbsp;<a action="bypass -h admin-saved-locations delete {} {}">Delete</a><br><br>"#,
                html_esc(&loc.name),
                loc.loc_x,
                loc.loc_y,
                loc.loc_z,
                loc.id,
                page,
                loc.id,
                page,
            ));
        }
    }
    body.push_str(&format!("Page {} / {}", page + 1, pages));
    if page > 0 {
        body.push_str(&format!(
            r#" <a action="bypass -h admin-saved-locations page {}">Previous</a>"#,
            page - 1
        ));
    }
    if page + 1 < pages {
        body.push_str(&format!(
            r#" <a action="bypass -h admin-saved-locations page {}">Next</a>"#,
            page + 1
        ));
    }
    body.push_str("</body></html>");

    send_npc_html(&mut state.sessions, conn_id, char_id as u32, &body, outbound);
}

/// Handles `bypass -h admin-saved-locations [save|go|delete|page]` (`AdminSavedLocations.js`).
pub(super) fn handle_bypass_admin_saved_locations(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((char_id, actor_name, head)) = state.sessions.get(&conn_id).and_then(|s| {
        if s.phase != ConnPhase::InWorld {
            return None;
        }
        let a = s.actor.as_ref()?;
        Some((a.char_id, a.name.clone(), a.head))
    }) else {
        return;
    };

    let action = parts.get(1).copied().unwrap_or("page");
    if action == "save" {
        let Some(snap) = state.hot_world.get_entity(char_id as u32) else {
            render_saved_locations(
                runtime,
                state,
                conn_id,
                char_id,
                0,
                "Current position is unavailable.",
                outbound,
            );
            return;
        };
        let lx = f64_to_i32(f64::from(snap.x));
        let ly = f64_to_i32(f64::from(snap.y));
        let lz = f64_to_i32(f64::from(snap.z));
        let raw_name: String = parts
            .get(2..)
            .map(|rest| rest.join(" "))
            .unwrap_or_default()
            .chars()
            .filter(|&c| !c.is_ascii_control())
            .collect();
        let trimmed: String = raw_name.trim().chars().take(40).collect();
        let name = if trimmed.is_empty() {
            format!("Location {lx}, {ly}, {lz}")
        } else {
            trimmed
        };
        let save_res = runtime
            .store
            .lock()
            .ok()
            .map(|mut st| st.save_location(char_id, &name, lx, ly, lz, head));
        if let Some(Err(err)) = save_res {
            if err.kind() == std::io::ErrorKind::InvalidInput {
                let notice = "Saved location limit reached (max 100).";
                let speak = encode_speak(char_id as i32, CHAT_ALL, &actor_name, notice);
                queue_send(&mut state.sessions, conn_id, &speak, outbound);
                render_saved_locations(runtime, state, conn_id, char_id, 0, notice, outbound);
            } else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
            }
            return;
        }
        render_saved_locations(runtime, state, conn_id, char_id, 0, "Location saved.", outbound);
        return;
    }

    if action == "go" || action == "delete" {
        let page = parts
            .get(3)
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(0);
        let Some(id) = parts.get(2).and_then(|s| s.parse::<i64>().ok()).filter(|&v| v > 0) else {
            render_saved_locations(runtime, state, conn_id, char_id, page, "Invalid location.", outbound);
            return;
        };
        if action == "delete" {
            let deleted = {
                let Ok(mut st) = runtime.store.lock() else {
                    return;
                };
                st.delete_saved_location(char_id, id).unwrap_or(false)
            };
            let notice = if deleted {
                "Location deleted."
            } else {
                "Location no longer exists."
            };
            render_saved_locations(runtime, state, conn_id, char_id, page, notice, outbound);
            return;
        }
        let loc_opt = {
            let Ok(st) = runtime.store.lock() else {
                return;
            };
            st.fetch_saved_location(char_id, id).ok().flatten()
        };
        let Some(loc) = loc_opt else {
            render_saved_locations(
                runtime,
                state,
                conn_id,
                char_id,
                page,
                "Location no longer exists.",
                outbound,
            );
            return;
        };
        if !teleport_to(
            runtime,
            state,
            conn_id,
            loc.loc_x,
            loc.loc_y,
            loc.loc_z,
            loc.head,
            false,
            outbound,
        ) {
            render_saved_locations(
                runtime,
                state,
                conn_id,
                char_id,
                page,
                "Cannot teleport right now.",
                outbound,
            );
        }
        return;
    }

    let page = parts
        .get(2)
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(0);
    render_saved_locations(runtime, state, conn_id, char_id, page, "", outbound);
}

#[inline]
fn is_valid_shop_rank(rank: &str) -> bool {
    matches!(rank, "none" | "d" | "c" | "b" | "a" | "s")
}

#[inline]
fn shop_rank_order(rank: &str) -> u8 {
    match rank {
        "none" => 0,
        "d" => 1,
        "c" => 2,
        "b" => 3,
        "a" => 4,
        "s" => 5,
        _ => 99,
    }
}

#[inline]
fn stat_bits(v: f64) -> u64 {
    if v == 0.0 {
        0.0f64.to_bits()
    } else {
        v.to_bits()
    }
}

fn is_magic_weapon(rank: &str, kind: &str, slot: u32, p_atk: f64, m_atk: f64) -> bool {
    if kind == "Weapon.Etc" && slot == 7 {
        return true;
    }
    if kind == "Weapon.Blunt" && slot == 14 {
        return m_atk * 100.0 >= p_atk * 55.0;
    }
    if matches!(kind, "Weapon.Blunt" | "Weapon.Sword") && slot == 7 {
        return if rank == "none" {
            m_atk > p_atk
        } else {
            m_atk * 100.0 >= p_atk * 70.0
        };
    }
    if kind == "Weapon.Knife" && slot == 7 {
        return if rank == "none" {
            m_atk > p_atk
        } else {
            m_atk * 100.0 >= p_atk * 95.0
        };
    }
    false
}

fn classify_weapon_type(
    rank: &str,
    kind: &str,
    slot: u32,
    p_atk: f64,
    m_atk: f64,
) -> Option<&'static str> {
    if is_magic_weapon(rank, kind, slot, p_atk, m_atk) {
        return if slot == 14 {
            Some("magic2h")
        } else {
            Some("magic1h")
        };
    }
    match kind {
        "Weapon.Sword" => Some("sword"),
        "Weapon.GreatSword" => Some("greatsword"),
        "Weapon.Blunt" => Some("blunt"),
        "Weapon.Knife" => Some("dagger"),
        "Weapon.Bow" => Some("bow"),
        "Weapon.Pole" => Some("pole"),
        "Weapon.DualFist" => Some("fist"),
        "Weapon.Dual" => Some("dual"),
        _ => None,
    }
}

fn parse_weapon_bucket(bucket: &str) -> Option<(bool, &'static str)> {
    let (is_sa, base) = match bucket.strip_prefix("sa:") {
        Some(rest) => (true, rest),
        None => (false, bucket),
    };
    let canonical = match base {
        "magic1h" => "magic1h",
        "magic2h" => "magic2h",
        "sword" => "sword",
        "greatsword" => "greatsword",
        "blunt" => "blunt",
        "blunt1h" => "blunt1h",
        "blunt2h" => "blunt2h",
        "dagger" => "dagger",
        "bow" => "bow",
        "pole" => "pole",
        "fist" => "fist",
        "dual" => "dual",
        _ => return None,
    };
    Some((is_sa, canonical))
}

fn classify_armor_bucket(kind: &str, slot: u32) -> Option<&'static str> {
    match kind {
        "Armor.Chain" => Some("heavy"),
        "Armor.Leather" => Some("light"),
        "Armor.Fabric" => Some("robe"),
        "Armor.Shield" => Some("shield"),
        "Armor.Jewel" => Some("jewel"),
        "Armor.Wear" => match slot {
            6 => Some("helm"),
            9 => Some("gloves"),
            12 => Some("boots"),
            13 => Some("cloak"),
            0 => Some("underwear"),
            _ => None,
        },
        "Armor.None" if slot == 16 => Some("accessory"),
        _ => None,
    }
}

#[inline]
fn armor_slot_order(is_jewel: bool, slot: u32) -> u8 {
    if is_jewel {
        match slot {
            3 => 0,
            1 => 1,
            4 => 2,
            _ => 99,
        }
    } else {
        match slot {
            15 => 0,
            10 => 1,
            11 => 2,
            6 => 3,
            9 => 4,
            12 => 5,
            8 => 6,
            13 => 7,
            0 => 8,
            17 => 9,
            16 => 10,
            _ => 99,
        }
    }
}

fn is_excluded_weapon_name(name: &str, name_lower: &str) -> bool {
    name.is_empty()
        || matches!(name, "0" | "_")
        || name_lower.contains("monster only")
        || name_lower.starts_with("chrono ")
        || name_lower.ends_with(" - for beginners")
}

fn resolve_weapon_fishing(
    world_data: &LoadedWorldData,
    config: &AdminConfig,
    pet_gear_ids: &HashSet<u32>,
) -> Vec<u32> {
    let mut rows: Vec<(u8, u32)> = world_data
        .item_wire
        .keys()
        .copied()
        .filter_map(|id| {
            if pet_gear_ids.contains(&id)
                || (5791..=5802).contains(&id)
                || config.hero_weapon_set.contains(&id)
            {
                return None;
            }
            let meta = world_data.static_world.get_item_meta(id)?;
            if meta.kind != "Weapon.FishingRod" {
                return None;
            }
            let name_lower = meta.name.to_ascii_lowercase();
            if is_excluded_weapon_name(&meta.name, &name_lower) {
                return None;
            }
            let rank_lower = meta.rank.to_ascii_lowercase();
            Some((shop_rank_order(&rank_lower), id))
        })
        .collect();
    rows.sort_unstable();
    rows.into_iter().map(|(_, id)| id).collect()
}

#[cfg(test)]
const ADMIN_SHOP_DIVIDER_ID: u32 = 4036;

fn dual_has_plus4_bonus(world_data: &LoadedWorldData, id: u32) -> bool {
    world_data.weapon_sa.get(&id).is_some_and(|sa| {
        sa.conditional_stats
            .iter()
            .any(|c| c.min_enchant_level == 4 && !c.stats.is_empty())
    })
}

fn admin_shop_tag_enchant(tag: &str) -> i16 {
    if let Some(rest) = tag.strip_prefix("weapon:")
        && let Some((rank, bucket)) = rest.split_once(':')
        && is_valid_shop_rank(rank)
        && parse_weapon_bucket(bucket) == Some((true, "dual"))
    {
        return 4;
    }
    0
}

fn resolve_weapon_bucket(
    world_data: &LoadedWorldData,
    config: &AdminConfig,
    pet_gear_ids: &HashSet<u32>,
    rank: &str,
    bucket: &str,
) -> Option<Vec<u32>> {
    if !is_valid_shop_rank(rank) {
        return None;
    }
    let (is_sa, target_type) = parse_weapon_bucket(bucket)?;

    struct WeaponRow<'a> {
        id: u32,
        name: &'a str,
        kind: &'a str,
        slot: u32,
        p_atk: f64,
        m_atk: f64,
    }

    let mut candidates: Vec<WeaponRow<'_>> = world_data
        .item_wire
        .keys()
        .copied()
        .filter_map(|id| {
            if pet_gear_ids.contains(&id)
                || (5791..=5802).contains(&id)
                || config.hero_weapon_set.contains(&id)
            {
                return None;
            }
            let meta = world_data.static_world.get_item_meta(id)?;
            if !meta.kind.starts_with("Weapon.")
                || meta.kind.ends_with(".Pet")
                || meta.kind == "Weapon.Fist"
                || meta.kind == "Weapon.FishingRod"
                || !meta.rank.eq_ignore_ascii_case(rank)
            {
                return None;
            }
            let tpl = world_data.static_world.get_item(id)?;
            if meta.kind == "Weapon.Etc" && tpl.slot != 7 {
                return None;
            }
            let name_lower = meta.name.to_ascii_lowercase();
            if is_excluded_weapon_name(&meta.name, &name_lower) {
                return None;
            }
            if tpl.p_atk <= 1.0 || tpl.p_atk >= 1000.0 {
                return None;
            }
            if tpl.m_atk == 6.0 && tpl.price >= 66600.0 {
                return None;
            }
            if tpl.p_atk == 5.0 && tpl.m_atk == 5.0 && tpl.price >= 409000.0 {
                return None;
            }
            let sa_matches = if is_sa && target_type == "dual" {
                !meta.name.contains(" - ") && dual_has_plus4_bonus(world_data, id)
            } else {
                meta.name.contains(" - ") == is_sa
            };
            if !sa_matches {
                return None;
            }
            let classified = classify_weapon_type(rank, &meta.kind, tpl.slot, tpl.p_atk, tpl.m_atk);
            let bucket_matches = match target_type {
                "blunt1h" => classified == Some("blunt") && tpl.slot == 7,
                "blunt2h" => classified == Some("blunt") && tpl.slot == 14,
                _ => classified == Some(target_type),
            };
            if !bucket_matches {
                return None;
            }
            Some(WeaponRow {
                id,
                name: &meta.name,
                kind: &meta.kind,
                slot: tpl.slot,
                p_atk: tpl.p_atk,
                m_atk: tpl.m_atk,
            })
        })
        .collect();

    // Sort ascending before deduplicating so the lowest self_id wins ties.
    candidates.sort_unstable_by_key(|row| row.id);
    let mut seen: HashSet<(&str, &str, u32, u64, u64)> = HashSet::with_capacity(candidates.len());
    candidates.retain(|row| {
        seen.insert((
            row.name,
            row.kind,
            row.slot,
            stat_bits(row.p_atk),
            stat_bits(row.m_atk),
        ))
    });

    if matches!(target_type, "magic1h" | "magic2h") {
        candidates.sort_by(|a, b| {
            b.m_atk
                .total_cmp(&a.m_atk)
                .then_with(|| b.p_atk.total_cmp(&a.p_atk))
                .then_with(|| a.id.cmp(&b.id))
        });
    } else {
        candidates.sort_by(|a, b| {
            b.p_atk
                .total_cmp(&a.p_atk)
                .then_with(|| b.m_atk.total_cmp(&a.m_atk))
                .then_with(|| a.id.cmp(&b.id))
        });
    }
    Some(candidates.into_iter().map(|row| row.id).collect())
}

fn resolve_armor_bucket(
    world_data: &LoadedWorldData,
    catalog: &AdminShopCatalog,
    config: &AdminConfig,
    pet_gear_ids: &HashSet<u32>,
    rank: &str,
    bucket: &str,
) -> Option<Vec<u32>> {
    if !is_valid_shop_rank(rank)
        || !matches!(
            bucket,
            "heavy" | "light" | "robe" | "helm" | "gloves" | "boots" | "shield" | "jewel" | "cloak" | "underwear" | "accessory"
        )
    {
        return None;
    }

    let is_jewel = bucket == "jewel";
    let mut candidates: Vec<(u8, f64, u32)> = world_data
        .item_wire
        .keys()
        .copied()
        .filter_map(|id| {
            if pet_gear_ids.contains(&id)
                || (7839..=7849).contains(&id)
                || catalog.tattoo_armor_ids.contains(&id)
                || (1308..=1332).contains(&id)
                || (5791..=5802).contains(&id)
                || config.non_player_cas_armor_ids.contains(&id)
            {
                return None;
            }
            if rank == "b" && !catalog.b_grade_armor_ids.contains(&id) {
                return None;
            }
            let meta = world_data.static_world.get_item_meta(id)?;
            if !meta.kind.starts_with("Armor.")
                || meta.kind.ends_with(".Pet")
                || !meta.rank.eq_ignore_ascii_case(rank)
            {
                return None;
            }
            let name_lower = meta.name.to_ascii_lowercase();
            if name_lower.contains("monster only")
                || name_lower.contains("sound test")
                || name_lower.starts_with("sealed ")
            {
                return None;
            }
            let tpl = world_data.static_world.get_item(id)?;
            if classify_armor_bucket(&meta.kind, tpl.slot) != Some(bucket) {
                return None;
            }
            let primary_stat = if is_jewel { tpl.m_def } else { tpl.p_def };
            Some((armor_slot_order(is_jewel, tpl.slot), primary_stat, id))
        })
        .collect();

    candidates.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| b.1.total_cmp(&a.1))
            .then_with(|| a.2.cmp(&b.2))
    });
    Some(candidates.into_iter().map(|(_, _, id)| id).collect())
}

#[cfg(test)]
fn resolve_admin_shop_items(world_data: &LoadedWorldData, category: &str) -> Option<Vec<u32>> {
    let catalog = admin_shop_catalog();
    let config = admin_config();
    let pet_gear = admin_pet_gear_ids();
    resolve_admin_shop_items_with_catalog(&catalog, &config, &pet_gear, world_data, category)
}

#[cfg(test)]
fn resolve_admin_shop_items_from(
    data_dir: &Path,
    world_data: &LoadedWorldData,
    category: &str,
) -> Option<Vec<u32>> {
    resolve_admin_shop_listing_from(data_dir, world_data, category).map(|(ids, _)| ids)
}

fn resolve_admin_shop_listing_from(
    data_dir: &Path,
    world_data: &LoadedWorldData,
    category: &str,
) -> Option<(Vec<u32>, i16)> {
    let catalog = admin_shop_catalog_for(data_dir);
    let config = admin_config_for(data_dir);
    let pet_gear = admin_pet_gear_ids_for(data_dir);
    resolve_admin_shop_listing_with_catalog(&catalog, &config, &pet_gear, world_data, category)
}

fn resolve_admin_shop_listing_with_catalog(
    catalog: &AdminShopCatalog,
    config: &AdminConfig,
    pet_gear_ids: &HashSet<u32>,
    world_data: &LoadedWorldData,
    category: &str,
) -> Option<(Vec<u32>, i16)> {
    let default_enchant = match catalog.categories.get(category)? {
        AdminShopSource::ExplicitIds { enchant, .. } => *enchant,
        AdminShopSource::KindTag { tag, enchant } => {
            enchant.unwrap_or_else(|| admin_shop_tag_enchant(tag))
        }
    };
    let items = resolve_admin_shop_items_with_catalog(
        catalog,
        config,
        pet_gear_ids,
        world_data,
        category,
    )?;
    Some((items, default_enchant))
}

fn resolve_admin_shop_items_with_catalog(
    catalog: &AdminShopCatalog,
    config: &AdminConfig,
    pet_gear_ids: &HashSet<u32>,
    world_data: &LoadedWorldData,
    category: &str,
) -> Option<Vec<u32>> {
    let source = catalog.categories.get(category)?;
    let available = |ids: &[u32]| -> Vec<u32> {
        ids.iter()
            .copied()
            .filter(|id| world_data.item_wire.contains_key(id))
            .collect()
    };

    match source {
        AdminShopSource::ExplicitIds { ids, .. } => Some(ids.clone()),
        AdminShopSource::KindTag { tag, .. } => match tag.as_str() {
            "pet:food" => Some(available(&config.pet_food_ids)),
            "pet:equipment" => {
                let mut ids: Vec<u32> = pet_gear_ids
                    .iter()
                    .copied()
                    .filter(|id| world_data.item_wire.contains_key(id))
                    .collect();
                ids.sort_unstable();
                Some(ids)
            }
            "pet:summons" => Some(available(&config.pet_summon_ids)),
            "tattoo:dyes" => {
                let mut ids: Vec<u32> = world_data
                    .item_wire
                    .keys()
                    .copied()
                    .filter(|id| {
                        world_data
                            .static_world
                            .get_item_meta(*id)
                            .is_some_and(|m| m.kind == "Other.Tattoo")
                    })
                    .collect();
                ids.sort_unstable();
                Some(ids)
            }
            "tattoo:dyes:normal" | "tattoo:dyes:greater" => {
                let want_greater = tag == "tattoo:dyes:greater";
                let mut ids: Vec<u32> = world_data
                    .item_wire
                    .keys()
                    .copied()
                    .filter(|id| {
                        world_data.static_world.get_item_meta(*id).is_some_and(|m| {
                            if m.kind != "Other.Tattoo" {
                                return false;
                            }
                            let nl = m.name.to_ascii_lowercase();
                            let is_greater = nl.contains("greater") || nl.contains("+4");
                            is_greater == want_greater
                        })
                    })
                    .collect();
                ids.sort_unstable();
                Some(ids)
            }
            "weapon:hero" => Some(available(&config.hero_weapon_ids)),
            "weapon:fishing" => Some(resolve_weapon_fishing(world_data, config, pet_gear_ids)),
            other => {
                if let Some(rest) = other.strip_prefix("armor:") {
                    if let Some((rank, bucket)) = rest.split_once(':') {
                        return resolve_armor_bucket(
                            world_data,
                            catalog,
                            config,
                            pet_gear_ids,
                            rank,
                            bucket,
                        );
                    }
                    if !is_valid_shop_rank(rest) {
                        return None;
                    }
                    let mut ids: Vec<u32> = world_data
                        .item_wire
                        .keys()
                        .copied()
                        .filter(|id| {
                            if pet_gear_ids.contains(id) {
                                return false;
                            }
                            let Some(meta) = world_data.static_world.get_item_meta(*id) else {
                                return false;
                            };
                            meta.kind.starts_with("Armor.")
                                && !meta.kind.ends_with(".Pet")
                                && meta.rank.eq_ignore_ascii_case(rest)
                        })
                        .collect();
                    ids.sort_unstable();
                    return Some(ids);
                }
                if let Some(rest) = other.strip_prefix("weapon:") {
                    if let Some((rank, bucket)) = rest.split_once(':') {
                        return resolve_weapon_bucket(
                            world_data,
                            config,
                            pet_gear_ids,
                            rank,
                            bucket,
                        );
                    }
                    if !is_valid_shop_rank(rest) {
                        return None;
                    }
                    let mut ids: Vec<u32> = world_data
                        .item_wire
                        .keys()
                        .copied()
                        .filter(|id| {
                            if pet_gear_ids.contains(id) {
                                return false;
                            }
                            let Some(meta) = world_data.static_world.get_item_meta(*id) else {
                                return false;
                            };
                            meta.kind.starts_with("Weapon.")
                                && !meta.kind.ends_with(".Pet")
                                && meta.rank.eq_ignore_ascii_case(rest)
                        })
                        .collect();
                    ids.sort_unstable();
                    return Some(ids);
                }
                if let Some(rest) = other.strip_prefix("armorset:") {
                    let idx: usize = rest.parse().ok()?;
                    let set = l2_items_core::armor_sets::ARMOR_SETS.get(idx)?;
                    let ids = [set.chest, set.legs, set.head, set.gloves, set.feet, set.shield]
                        .into_iter()
                        .filter(|&id| id > 0)
                        .map(|id| id as u32)
                        .filter(|id| world_data.item_wire.contains_key(id))
                        .collect();
                    return Some(ids);
                }
                if let Some(rest) = other.strip_prefix("nonplayer:") {
                    return resolve_nonplayer_items(world_data, catalog, config, pet_gear_ids, rest);
                }
                None
            }
        },
    }
}

/// Resolves non-player, monster, placeholder, unused-prototype, cloak, and underwear buckets.
fn resolve_nonplayer_items(
    world_data: &LoadedWorldData,
    catalog: &AdminShopCatalog,
    config: &AdminConfig,
    pet_gear_ids: &HashSet<u32>,
    selector: &str,
) -> Option<Vec<u32>> {
    let mut rows: Vec<(u8, u32)> = world_data
        .item_wire
        .keys()
        .copied()
        .filter_map(|id| {
            if pet_gear_ids.contains(&id) {
                return None;
            }
            let meta = world_data.static_world.get_item_meta(id)?;
            if meta.kind.ends_with(".Pet") {
                return None;
            }
            let rank_lower = meta.rank.to_ascii_lowercase();
            let name_lower = meta.name.to_ascii_lowercase();
            let tpl = world_data.static_world.get_item(id)?;
            let matched = match selector {
                "weapons:npc" => {
                    meta.kind.starts_with("Weapon.")
                        && (name_lower.contains("monster only")
                            || name_lower.contains("sound test")
                            || (5791..=5802).contains(&id)
                            || meta.name.is_empty()
                            || matches!(meta.name.as_str(), "0" | "_"))
                }
                "weapons:misc" => {
                    meta.kind.starts_with("Weapon.")
                        && meta.kind != "Weapon.FishingRod"
                        && !(name_lower.contains("monster only")
                            || name_lower.contains("sound test")
                            || (5791..=5802).contains(&id)
                            || meta.name.is_empty()
                            || matches!(meta.name.as_str(), "0" | "_"))
                        && (meta.kind == "Weapon.Fist"
                            || (meta.kind == "Weapon.Etc" && tpl.slot != 7)
                            || name_lower.starts_with("chrono ")
                            || name_lower.ends_with(" - for beginners")
                            || tpl.p_atk <= 1.0
                            || tpl.p_atk >= 1000.0
                            || (tpl.m_atk == 6.0 && tpl.price >= 66600.0)
                            || (tpl.p_atk == 5.0 && tpl.m_atk == 5.0 && tpl.price >= 409000.0))
                }
                "armor:npc" => {
                    meta.kind.starts_with("Armor.")
                        && (name_lower.contains("monster only")
                            || name_lower.contains("sound test")
                            || (5791..=5802).contains(&id)
                            || (7839..=7849).contains(&id)
                            || (1308..=1332).contains(&id))
                }
                "armor:b-unused" => {
                    meta.kind.starts_with("Armor.")
                        && rank_lower == "b"
                        && !catalog.b_grade_armor_ids.contains(&id)
                        && !catalog.tattoo_armor_ids.contains(&id)
                        && !name_lower.starts_with("sealed ")
                        && !name_lower.contains("monster only")
                        && !name_lower.contains("sound test")
                        && tpl.slot != 0
                        && tpl.slot != 13
                }
                "armor:cas-unused" => {
                    meta.kind.starts_with("Armor.")
                        && config.non_player_cas_armor_ids.contains(&id)
                }
                "armor:cloak" => meta.kind == "Armor.Wear" && tpl.slot == 13,
                "armor:underwear" => meta.kind == "Armor.Wear" && tpl.slot == 0,
                "armor:formal" => meta.kind == "Armor.Wear" && tpl.slot == 17,
                _ => return None,
            };
            if !matched {
                return None;
            }
            Some((shop_rank_order(&rank_lower), id))
        })
        .collect();
    rows.sort_unstable();
    Some(rows.into_iter().map(|(_, id)| id).collect())
}

/// Handles `bypass -h admin-give-set <setIndex>` (grants all pieces of `ARMOR_SETS[idx]`).
pub(super) fn handle_bypass_admin_give_set(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(char_id) = state.sessions.get(&conn_id).and_then(|s| {
        if s.phase != ConnPhase::InWorld || !s.active_admin_panel {
            return None;
        }
        Some(s.actor.as_ref()?.char_id)
    }) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let Some(idx) = parts.get(1).and_then(|s| s.parse::<usize>().ok()) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let Some(set) = l2_items_core::armor_sets::ARMOR_SETS.get(idx) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let mut granted = 0usize;
    let mut failed = 0usize;
    {
        let Ok(mut st) = runtime.store.lock() else {
            return;
        };
        for raw_id in [set.chest, set.legs, set.head, set.gloves, set.feet, set.shield] {
            if raw_id <= 0 {
                continue;
            }
            let Ok(self_id) = u32::try_from(raw_id) else {
                continue;
            };
            let Some(wire) = runtime.world_data.item_wire.get(&self_id) else {
                continue;
            };
            match st.add_item(
                char_id,
                AddItemSpec {
                    self_id,
                    name: wire.name.clone(),
                    amount: 1,
                    enchant: 0,
                    slot: 0,
                    stackable: wire.stackable,
                },
            ) {
                Ok(_) => granted += 1,
                Err(err) => {
                    failed += 1;
                    eprintln!(
                        "l2-server: admin-give-set {} failed for item {self_id}: {err}",
                        set.name
                    );
                }
            }
        }
    }
    if granted == 0 {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    refresh_actor_equipment_and_stats(
        &runtime.world_data,
        &runtime.store,
        state,
        conn_id,
        true,
        false,
        true,
        outbound,
    );
    let summary = if failed == 0 {
        format!("Granted {} ({granted} pieces).", set.name)
    } else {
        format!("Granted {} ({granted} pieces, {failed} failed).", set.name)
    };
    let msg = encode_speak(
        i32::try_from(char_id).unwrap_or(0),
        10,
        "Admin",
        &summary,
    );
    queue_send(&mut state.sessions, conn_id, &msg, outbound);
}

/// Handles `bypass -h admin-give-item <targetName> <selfId> <amount>` (requires open `.admin` panel).
pub(super) fn handle_bypass_admin_give_item(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(admin_char_id) = state.sessions.get(&conn_id).and_then(|s| {
        if s.phase != ConnPhase::InWorld || !s.active_admin_panel {
            return None;
        }
        Some(s.actor.as_ref()?.char_id)
    }) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let target_name = parts.get(1).map(|s| s.trim()).unwrap_or("");
    let Some(self_id) = parts.get(2).and_then(|s| s.parse::<u32>().ok()).filter(|&id| id > 0) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let Some(amount) = parse_positive_int32(parts.get(3).copied()) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let Some(wire) = runtime.world_data.item_wire.get(&self_id) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let item_name = wire.name.clone();
    let stackable = wire.stackable;
    let online_target = state.sessions.iter().find_map(|(&cid, s)| {
        if s.phase == ConnPhase::InWorld {
            let a = s.actor.as_ref()?;
            if a.name.eq_ignore_ascii_case(target_name) {
                return Some((cid, a.char_id, a.name.clone()));
            }
        }
        None
    });
    let Some((target_conn, target_char_id, target_real_name)) = online_target else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let granted = {
        let Ok(mut st) = runtime.store.lock() else {
            return;
        };
        let Some(ch) = st.character_by_id(target_char_id) else {
            return;
        };
        let held: i64 = ch
            .items
            .iter()
            .filter(|i| i.self_id == self_id)
            .fold(0i64, |acc, i| acc.saturating_add(i.amount.max(0)));
        if stackable && held.checked_add(amount).is_none_or(|sum| sum > i64::from(i32::MAX)) {
            false
        } else if !stackable && amount != 1 {
            false
        } else {
            st.add_item(
                target_char_id,
                AddItemSpec {
                    self_id,
                    name: item_name.clone(),
                    amount,
                    enchant: 0,
                    slot: 0,
                    stackable,
                },
            )
            .is_ok()
        }
    };
    if !granted {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    refresh_actor_equipment_and_stats(
        &runtime.world_data,
        &runtime.store,
        state,
        target_conn,
        true,
        false,
        true,
        outbound,
    );
    let msg = encode_speak(
        admin_char_id as i32,
        10,
        "Admin",
        &format!("Granted {amount}x {item_name} (#{self_id}) to {target_real_name}."),
    );
    queue_send(&mut state.sessions, conn_id, &msg, outbound);
}

/// Handles `bypass -h admin-grant-noblesse <targetName>` (requires open `.admin` panel).
/// Delegates to `olympiad::grant_noblesse_if_eligible` with GM path-quest override.
pub(super) fn handle_bypass_admin_grant_noblesse(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((admin_char_id, self_level, self_name)) = state.sessions.get(&conn_id).and_then(|s| {
        if s.phase != ConnPhase::InWorld || !s.active_admin_panel {
            return None;
        }
        let a = s.actor.as_ref()?;
        Some((a.char_id, a.level, a.name.clone()))
    }) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let target_name = parts.get(1).map(|s| s.trim()).unwrap_or("");
    let online_target = if target_name.is_empty() {
        Some((conn_id, self_level, self_name))
    } else {
        state.sessions.iter().find_map(|(&cid, s)| {
            if s.phase == ConnPhase::InWorld {
                let a = s.actor.as_ref()?;
                if a.name.eq_ignore_ascii_case(target_name) {
                    return Some((cid, a.level, a.name.clone()));
                }
            }
            None
        })
    };
    let Some((target_conn, target_level, target_real_name)) = online_target else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    match super::olympiad::grant_noblesse_if_eligible(
        &runtime.world_data,
        &runtime.store,
        state,
        target_conn,
        i64::from(target_level),
        true,
        outbound,
    ) {
        Ok((true, true)) => {
            let msg = encode_speak(
                admin_char_id as i32,
                10,
                "Admin",
                &format!("Granted Noblesse status to {target_real_name}."),
            );
            queue_send(&mut state.sessions, conn_id, &msg, outbound);
        }
        _ => {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
        }
    }
}

/// Handles `bypass -h admin-pet-level <level>` (requires zero-auth sandbox + open `.admin` panel).
pub(super) fn handle_bypass_admin_pet_level(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    if !runtime.opts.allow_direct_zero_auth {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    }
    let Some((admin_char_id, pet_oid, pet_self_id, pet_sp)) = state
        .sessions
        .get(&conn_id)
        .filter(|s| s.phase == ConnPhase::InWorld && s.active_admin_panel)
        .and_then(|s| s.actor.as_ref())
        .and_then(|a| {
            let pet_oid = state.npc_world.owner_to_summon.get(&a.char_id).copied()?;
            let summon = state.npc_world.summons.get(&pet_oid).filter(|p| p.is_pet)?;
            let npc = state.npc_world.npcs.get(&pet_oid)?;
            Some((a.char_id, pet_oid, npc.template.self_id, summon.pet_sp))
        })
    else {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    };
    let Some(target_level) = parts
        .get(1)
        .and_then(|s| s.parse::<i32>().ok())
        .filter(|&lvl| (1..=81).contains(&lvl))
    else {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    };
    let Some(stats) = runtime.world_data.pet_catalog.stats_for(pet_self_id, target_level) else {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    };
    let now_ms = state.wall_clock.now_ms();
    super::summon::refresh_pet_after_exp_change(
        &runtime.world_data,
        &runtime.store,
        state,
        pet_oid,
        stats.level,
        stats.exp,
        pet_sp,
        now_ms,
        outbound,
    );
    let msg = encode_speak(
        i32::try_from(admin_char_id).unwrap_or(0),
        10,
        "Admin",
        &format!("Set pet level to {}.", stats.level),
    );
    queue_send(&mut state.sessions, conn_id, &msg, outbound);
}

const ADMIN_SHOP_SEARCH_LIMIT: usize = 200;
const ADMIN_SHOP_SEARCH_MAX_LEN: usize = 64;

fn send_admin_purchase_list(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    char_id: i64,
    item_ids: Vec<u32>,
    default_enchant: i16,
    outbound: &mut Vec<OutboundCmd>,
) {
    let adena = {
        let Ok(st) = runtime.store.lock() else {
            return;
        };
        let Some(ch) = st.character_by_id(char_id) else {
            return;
        };
        total_adena_of(&ch.items).0
    };

    let Some(session) = state.sessions.get_mut(&conn_id) else {
        return;
    };
    session.active_merchant_trade = None;
    session.active_npc_shop = None;
    session.active_npc_sell_shop = None;
    let mut prices = HashMap::with_capacity(item_ids.len());
    let mut base_prices = HashMap::with_capacity(item_ids.len());
    let mut rows = Vec::with_capacity(item_ids.len() * PURCHASE_LIST_F64_STRIDE);
    for self_id in item_ids {
        let Some(wire) = runtime.world_data.item_wire.get(&self_id) else {
            continue;
        };
        prices.insert(self_id, 0);
        base_prices.insert(self_id, 0);
        let temp_id = session.next_shop_item_id;
        session.next_shop_item_id = session.next_shop_item_id.saturating_add(1);
        rows.push(f64::from(wire.class1));
        rows.push(f64::from(temp_id));
        rows.push(f64::from(wire.self_id));
        rows.push(0.0);
        rows.push(f64::from(wire.class2));
        rows.push(wire_body_part(wire));
        let item_enchant = if wire.stackable { 0 } else { default_enchant };
        rows.push(f64::from(item_enchant));
        rows.push(0.0);
    }

    let list_id = (session.next_purchase_list_id % 0x7fff_ffff) + 1;
    session.next_purchase_list_id = list_id;
    session.active_npc_shop = Some(ActiveNpcShop {
        list_id,
        npc_self_id: 0,
        npc_object_id: 0,
        prices,
        base_prices,
        castle_tax: None,
        is_admin: true,
        default_enchant,
    });

    let pkt = encode_purchase_list(adena as f64, f64::from(list_id), &rows);
    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
}

/// Handles `bypass -h admin-shop <category>` (`AdminShop.js`).
pub(super) fn handle_bypass_admin_shop(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(char_id) = state.sessions.get_mut(&conn_id).and_then(|s| {
        if s.phase != ConnPhase::InWorld {
            return None;
        }
        let char_id = s.actor.as_ref()?.char_id;
        s.active_merchant_trade = None;
        s.active_npc_shop = None;
        s.active_npc_sell_shop = None;
        Some(char_id)
    }) else {
        return;
    };

    let category = parts.get(1).copied().unwrap_or("");
    let Some((item_ids, default_enchant)) =
        resolve_admin_shop_listing_from(&state.sim.config.data_dir, &runtime.world_data, category)
    else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };

    send_admin_purchase_list(runtime, state, conn_id, char_id, item_ids, default_enchant, outbound);
}

/// Handles `bypass -h admin-shop-search <name or exact id>` (requires open `.admin` panel).
pub(super) fn handle_bypass_admin_shop_search(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(char_id) = state.sessions.get(&conn_id).and_then(|s| {
        if s.phase != ConnPhase::InWorld || !s.active_admin_panel {
            return None;
        }
        Some(s.actor.as_ref()?.char_id)
    }) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };

    let joined = parts.get(1..).map_or_else(String::new, |rest| rest.join(" "));
    let query = joined.trim();
    if query.is_empty() || query.len() > ADMIN_SHOP_SEARCH_MAX_LEN {
        let msg = encode_speak(
            i32::try_from(char_id).unwrap_or(0),
            10,
            "Admin",
            "Enter an item ID or 2-64 characters to search.",
        );
        queue_send(&mut state.sessions, conn_id, &msg, outbound);
        return;
    }

    let (item_ids, total_found): (Vec<u32>, usize) = if query.bytes().all(|b| b.is_ascii_digit()) {
        match query.parse::<u32>() {
            Ok(id) if runtime.world_data.item_wire.contains_key(&id) => (vec![id], 1),
            _ => (Vec::new(), 0),
        }
    } else if query.chars().count() < 2 {
        let msg = encode_speak(
            i32::try_from(char_id).unwrap_or(0),
            10,
            "Admin",
            "Enter at least 2 characters or an exact item ID.",
        );
        queue_send(&mut state.sessions, conn_id, &msg, outbound);
        return;
    } else {
        let query_lower = query.to_ascii_lowercase();
        let mut matches: Vec<(u8, String, u32)> = runtime
            .world_data
            .item_wire
            .iter()
            .filter_map(|(&id, wire)| {
                let name = runtime
                    .world_data
                    .static_world
                    .get_item_meta(id)
                    .map_or(wire.name.as_str(), |m| m.name.as_str());
                let name_lower = name.to_ascii_lowercase();
                if !name_lower.contains(&query_lower) {
                    return None;
                }
                let tier = if name_lower == query_lower {
                    0
                } else if name_lower.starts_with(&query_lower) {
                    1
                } else {
                    2
                };
                Some((tier, name_lower, id))
            })
            .collect();
        matches.sort_unstable();
        let total = matches.len();
        let ids = matches
            .into_iter()
            .take(ADMIN_SHOP_SEARCH_LIMIT)
            .map(|(_, _, id)| id)
            .collect();
        (ids, total)
    };

    if item_ids.is_empty() {
        let msg = encode_speak(
            i32::try_from(char_id).unwrap_or(0),
            10,
            "Admin",
            &format!("No items found for '{query}'."),
        );
        queue_send(&mut state.sessions, conn_id, &msg, outbound);
        return;
    }

    send_admin_purchase_list(runtime, state, conn_id, char_id, item_ids, 0, outbound);
    if total_found > ADMIN_SHOP_SEARCH_LIMIT {
        let msg = encode_speak(
            i32::try_from(char_id).unwrap_or(0),
            10,
            "Admin",
            &format!("Found {total_found} items for '{query}' (showing first {ADMIN_SHOP_SEARCH_LIMIT})."),
        );
        queue_send(&mut state.sessions, conn_id, &msg, outbound);
    }
}

pub(super) fn build_admin_buff_effect(
    world_data: &LoadedWorldData,
    skill_id: u32,
    level: i32,
    now_ms: u64,
) -> Option<ActiveEffect> {
    let duration_ms = admin_buff_config().duration_ms;
    build_admin_buff_effect_with_duration(world_data, skill_id, level, duration_ms, now_ms)
}

fn build_admin_buff_effect_with_duration(
    world_data: &LoadedWorldData,
    skill_id: u32,
    level: i32,
    duration_ms: u64,
    now_ms: u64,
) -> Option<ActiveEffect> {
    let def = world_data.skill_def(skill_id)?;
    let level_def = def.level_defs.iter().find(|lv| lv.level == level)?;
    let semantic = resolve_rule(
        skill_id as i32,
        level_def.level,
        &def.name,
        level_def.power,
        f64::from(def.buff),
        def.spell,
        f64::from(def.distance),
    );
    build_effect_from_semantic(
        skill_id,
        level_def.level,
        &def.name,
        duration_ms,
        &semantic,
        now_ms,
    )
}

/// Handles `bypass -h admin-settle-olympiad`.
/// Restricted to zero-auth sandbox sessions with `.admin` panel open.
pub(super) fn handle_bypass_admin_settle_olympiad(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    _parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    if !runtime.opts.allow_direct_zero_auth {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    let Some(admin_char_id) = state.sessions.get(&conn_id).and_then(|s| {
        if s.phase != ConnPhase::InWorld || !s.active_admin_panel {
            return None;
        }
        s.actor.as_ref().map(|a| a.char_id)
    }) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    match super::olympiad::settle_olympiad_cycle(
        &runtime.world_data,
        &runtime.store,
        state,
        runtime.opts.aoi_radius,
        runtime.opts.show_monster_level,
        outbound,
    ) {
        Ok(settlement) => {
            let epoch_now = state.epoch_now_ms();
            let (month_start, next_end) =
                l2_siege_core::olympiad::olympiad_month_bounds_utc(epoch_now);
            let next_start = epoch_now.max(month_start);
            state.sim.olympiad.cycle_start_ms = Some(next_start);
            state.sim.olympiad.cycle_end_ms = Some(next_end);
            state.sim.olympiad.weekly_bonus_step = 0;
            if state.sim.config.olympiad.week_seconds > 0 {
                state.sim.olympiad.bonus_origin_ms = Some(epoch_now);
            }
            let speaker_id = i32::try_from(admin_char_id).unwrap_or(0);
            let msg = encode_speak(
                speaker_id,
                10,
                "Admin",
                &format!(
                    "Settled Olympiad cycle {} -> {} (new_heroes={}, cleared={}, impounded={}).",
                    settlement.completed_cycle,
                    settlement.new_cycle,
                    settlement.new_hero_ids.len(),
                    settlement.cleared_hero_ids.len(),
                    settlement.impounded_weapon_chars.len(),
                ),
            );
            queue_send(&mut state.sessions, conn_id, &msg, outbound);
        }
        Err(err) => {
            eprintln!("l2-server: admin-settle-olympiad failed: {err}");
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
        }
    }
}

/// Handles `bypass -h admin-castle-owner <castle_id> [tax_pct]`.
/// Restricted to zero-auth sandbox sessions with `.admin` panel open.
pub(super) fn handle_bypass_admin_castle_owner(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    if !runtime.opts.allow_direct_zero_auth {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    let Some((char_id, clan_id)) = state.sessions.get(&conn_id).and_then(|s| {
        if s.phase != ConnPhase::InWorld || !s.active_admin_panel {
            return None;
        }
        let actor = s.actor.as_ref()?;
        Some((actor.char_id, actor.clan_id))
    }) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let Some(castle_id) = parts.get(1).and_then(|s| s.parse::<u32>().ok()) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let tax_limit = l2_siege_core::tax::tax_limit_pct(state.sim.seven_signs.strife());
    let tax_pct = match parts.get(2) {
        Some(raw) => match raw.parse::<i64>() {
            Ok(v) if (0..=tax_limit).contains(&v) => v,
            _ => {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
        },
        None => l2_siege_core::tax::STARTING_TAX_PCT.min(tax_limit),
    };
    let Some((prev_owner, treasury)) = state
        .sim
        .sieges
        .iter()
        .find(|c| c.id == castle_id)
        .map(|c| (c.owner_clan_id, c.treasury))
    else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    if clan_id <= 0 {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    let mut former = state
        .npc_world
        .siege_runtime
        .former_owners
        .get(&castle_id)
        .cloned()
        .unwrap_or_default();
    if let Some(prev) = prev_owner.filter(|&id| id > 0 && id != clan_id) {
        if !former.contains(&prev) {
            former.push(prev);
        }
    }
    let persist_res = runtime
        .store
        .lock()
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::Other, "store lock poisoned"))
        .and_then(|mut st| {
            st.set_castle_owner_and_finance_atomic(
                i64::from(castle_id),
                clan_id,
                &former,
                tax_pct,
                treasury,
            )
        });
    if let Err(err) = persist_res {
        eprintln!("l2-server: admin-castle-owner failed for castle {castle_id}: {err}");
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    state
        .npc_world
        .siege_runtime
        .former_owners
        .insert(castle_id, former);
    if let Some(castle) = state.sim.sieges.iter_mut().find(|c| c.id == castle_id) {
        castle.owner_clan_id = Some(clan_id);
        castle.tax_percent = tax_pct;
    }
    super::siege::on_castle_owner_changed(
        &runtime.store,
        state,
        castle_id,
        prev_owner.unwrap_or(0),
        clan_id,
        false,
    );
    let html = format!(
        "<html><body>Castle {castle_id} assigned to clan {clan_id} (tax {tax_pct}%).</body></html>"
    );
    send_npc_html(&mut state.sessions, conn_id, char_id as u32, &html, outbound);
}

/// Handles `bypass admin-full-buff` (`AdminFullBuff.js`).
pub(super) fn handle_bypass_admin_full_buff(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    _parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((char_id, actor_name, class_id)) = state.sessions.get(&conn_id).and_then(|s| {
        if s.phase != ConnPhase::InWorld {
            return None;
        }
        let actor = s.actor.as_ref()?;
        Some((actor.char_id, actor.name.clone(), actor.class_id))
    }) else {
        return;
    };

    let now_ms = state.wall_clock.now_ms();
    let buffs = admin_buff_config_for(&state.sim.config.data_dir);
    let (profile_name, entries) = buffs.profile_for_class(class_id);

    let mut applied_count = 0usize;
    let mut next_seq = state.npc_world.next_effect_seq;
    for &(skill_id, level) in entries {
        let Some(effect) = build_admin_buff_effect_with_duration(
            &runtime.world_data,
            skill_id,
            level,
            buffs.duration_ms,
            now_ms,
        )
        else {
            continue;
        };
        let applied = state
            .sessions
            .get_mut(&conn_id)
            .and_then(|s| apply_to_store(&mut s.effects, &mut next_seq, effect, now_ms));
        if applied.is_some() {
            applied_count += 1;
        }
    }
    state.npc_world.next_effect_seq = next_seq;

    let effects_json = if let Some(s) = state.sessions.get_mut(&conn_id) {
        s.next_effect_expiry_ms = next_expiry_ms(&s.effects);
        serialize_effects_json(&s.effects, now_ms)
    } else {
        return;
    };
    if let Ok(mut st) = runtime.store.lock() {
        let _ = st.save_character_effects(char_id, &effects_json);
    }

    refresh_player_after_effect_change(
        &runtime.world_data,
        &runtime.store,
        state,
        conn_id,
        now_ms,
        true,
        outbound,
    );

    let mut summon_applied = 0usize;
    let is_pending_appear = super::progression::is_pending_appear(state, conn_id);
    let summon_id_opt = state.npc_world.active_summon_for_owner(char_id).or_else(|| {
        if !is_pending_appear {
            return None;
        }
        let npc_id = *state.npc_world.owner_to_summon.get(&char_id)?;
        let has_moved_summon = state
            .sessions
            .get(&conn_id)
            .and_then(|s| s.pending_appear.as_ref())
            .is_some_and(|p| {
                p.moved_summon
                    .as_ref()
                    .is_some_and(|m| m.npc_id() == npc_id && !m.is_dead())
            });
        if !has_moved_summon {
            return None;
        }
        let summon = state.npc_world.summons.get(&npc_id)?;
        if summon.owner_char_id != char_id || summon.pet_dead {
            return None;
        }
        // Dead in-world summons remain in `npc_world.npcs` and are already excluded
        // by `active_summon_for_owner`; only a detached `moved_summon` is absent.
        (!state.npc_world.npcs.contains_key(&npc_id)).then_some(npc_id)
    });
    if let Some(summon_id) = summon_id_opt {
        let mut next_seq = state.npc_world.next_effect_seq;
        for &(skill_id, level) in buffs.servitor_buffs() {
            let Some(effect) = build_admin_buff_effect_with_duration(
                &runtime.world_data,
                skill_id,
                level,
                buffs.duration_ms,
                now_ms,
            )
            else {
                continue;
            };
            let entry = state.npc_world.npc_effects.entry(summon_id).or_default();
            if apply_to_store(entry, &mut next_seq, effect, now_ms).is_some() {
                summon_applied += 1;
            }
        }
        state.npc_world.next_effect_seq = next_seq;
        let next_exp = state
            .npc_world
            .npc_effects
            .get(&summon_id)
            .and_then(|e| next_expiry_ms(e));
        state.npc_world.schedule_effect_expiry(summon_id, next_exp);

        if !is_pending_appear {
            let triples = state
                .npc_world
                .npc_effects
                .get(&summon_id)
                .map(|effs| collect_packet_effect_triples(effs, now_ms, true, PARTY_PACKET_LIMIT))
                .unwrap_or_default();
            let spelled = encode_party_spelled(1, summon_id as i32, &triples);
            queue_send(&mut state.sessions, conn_id, &spelled, outbound);

            if let Some(pet_status) = build_pet_status_update_packet(state, summon_id, now_ms) {
                queue_send(&mut state.sessions, conn_id, &pet_status, outbound);
            }
            if let (Some(npc), Some(snap)) = (
                state.npc_world.npcs.get(&summon_id),
                state.hot_world.get_entity(summon_id),
            ) {
                let effs = state
                    .npc_world
                    .npc_effects
                    .get(&summon_id)
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
                let npc_pkt = build_npc_info_packet_with_effects(
                    npc,
                    &snap,
                    runtime.opts.show_monster_level,
                    effs,
                    now_ms,
                );
                broadcast_to_npc_viewers(state, summon_id, Some(char_id as u32), &npc_pkt, outbound);
            }
        } else {
            super::progression::mark_pending_summon_effect_refresh(state, conn_id);
        }
    }

    let summon_text = if summon_applied > 0 {
        format!(" + servitor {summon_applied}")
    } else {
        String::new()
    };
    let msg = format!(
        "Admin: {profile_name} full buff applied ({applied_count}{summon_text} effects, 20 minutes)."
    );
    let speak = encode_speak(char_id as i32, CHAT_ALL, &actor_name, &msg);
    queue_send(&mut state.sessions, conn_id, &speak, outbound);
}

/// Handles `bypass admin-restore-mp` (strictly restricted to zero-auth sandbox
/// sessions with an active `.admin` panel or GM duty).
pub(super) fn handle_bypass_admin_restore_mp(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    if !runtime.opts.allow_direct_zero_auth || parts.len() != 1 {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    let Some(char_id) = state.sessions.get(&conn_id).and_then(|s| {
        if s.phase != ConnPhase::InWorld || !(s.active_admin_panel || s.gm_duty) {
            return None;
        }
        Some(s.actor.as_ref()?.char_id)
    }) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };

    let Ok(player_id) = u32::try_from(char_id) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let Some(snap) = state.hot_world.get_entity(player_id) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    if !state.hot_world.set_vitals(
        player_id,
        snap.hp,
        snap.max_hp,
        snap.max_mp,
        snap.max_mp,
        snap.cp,
        snap.max_cp,
    ) {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    if super::progression::is_pending_appear(state, conn_id) {
        super::progression::mark_pending_status_update(state, conn_id, true);
    } else {
        let status = build_vitals_status_update(
            player_id as i32,
            f64::from(snap.hp),
            f64::from(snap.max_hp),
            f64::from(snap.max_mp),
            f64::from(snap.max_mp),
            f64::from(snap.cp),
            f64::from(snap.max_cp),
        );
        queue_send(&mut state.sessions, conn_id, &status, outbound);
    }
}

fn check_class_transfer_eligibility(current_class_id: i32, target_class_id: i32) -> Option<i32> {
    if FIRST_PROF_MAP
        .iter()
        .any(|&(parent, children)| parent == current_class_id && children.contains(&target_class_id))
    {
        return Some(l2_quest_core::runtime_rules::FIRST_PROFESSION_MIN_LEVEL);
    }
    if SECOND_PROF_MAP
        .iter()
        .any(|&(parent, children)| parent == current_class_id && children.contains(&target_class_id))
    {
        return Some(40);
    }
    if l2_quest_core::third_profession::by_third_class(target_class_id)
        .is_some_and(|r| r.parent_class_id == current_class_id)
    {
        return Some(76);
    }
    None
}

fn is_first_profession_target(current_class_id: i32, target_class_id: i32) -> bool {
    FIRST_PROF_MAP
        .iter()
        .any(|&(parent, children)| parent == current_class_id && children.contains(&target_class_id))
}

/// Persists a class transfer, awards class skills for `current_level`, refreshes
/// the actor snapshot, vitals, shortcuts, `SkillsList`, `UserInfo`, `CharInfo`,
/// and broadcasts the promotion `SocialAction(15)`.
#[allow(clippy::too_many_arguments)]
pub(super) fn promote_character_class_with_skill_policy(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    char_id: i64,
    target_class_id: i32,
    current_level: i32,
    auto_learn_skills: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> Result<(), &'static str> {
    promote_character_class_inner(
        world_data,
        store,
        state,
        conn_id,
        char_id,
        None,
        target_class_id,
        current_level,
        &[],
        auto_learn_skills,
        outbound,
    )
}

#[allow(clippy::too_many_arguments)]
fn promote_character_class_inner(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    char_id: i64,
    expected_class_id: Option<i32>,
    target_class_id: i32,
    current_level: i32,
    consume_items: &[u32],
    auto_learn_skills: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> Result<(), &'static str> {
    let (base_max_hp, base_max_mp, _) =
        world_data.vitals_for(target_class_id.max(0) as u32, current_level.max(1) as u32);
    let skills = {
        let Ok(mut st) = store.lock() else {
            return Err("store_unavailable");
        };
        if let Some(exp_cls) = expected_class_id.filter(|_| !consume_items.is_empty()) {
            match st.transfer_class_consuming_items(
                char_id,
                exp_cls,
                target_class_id,
                consume_items,
                base_max_hp,
                base_max_hp,
                base_max_mp,
                base_max_mp,
            ) {
                Ok(Ok(())) => {}
                Ok(Err(code)) => return Err(code),
                Err(_) => return Err("persist_failed"),
            }
        } else if st
            .update_class_and_vitals(
                char_id,
                target_class_id,
                base_max_hp,
                base_max_hp,
                base_max_mp,
                base_max_mp,
            )
            .is_err()
        {
            return Err("persist_failed");
        }
        if auto_learn_skills {
            award_skills_for_class_and_level(
                &mut st,
                world_data,
                char_id,
                target_class_id,
                current_level,
            )
        } else {
            st.skills_for_character(char_id)
        }
    };
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.known_skills.clear();
        for &(sid, lv, passive) in &skills {
            session.known_skills.insert(sid, (lv, passive));
        }
    }
    if !consume_items.is_empty() {
        refresh_actor_equipment_and_stats(
            world_data,
            store,
            state,
            conn_id,
            false,
            false,
            true,
            outbound,
        );
    }
    let Some(ch) = load_actor_record_for_refresh(store, state, conn_id, char_id) else {
        return Err("reload_failed");
    };
    let Some((ch, view, user_info_pkt, max_hp, max_mp, max_cp)) =
        refresh_actor_after_progression_change(
            world_data,
            store,
            state,
            conn_id,
            ch,
            outbound,
        )
    else {
        return Err("refresh_failed");
    };
    if super::progression::is_pending_appear(state, conn_id) {
        super::progression::mark_pending_skills_list(state, conn_id);
        super::progression::mark_pending_shortcut_refresh(state, conn_id);
        super::progression::mark_pending_ex_storage_max_count(state, conn_id);
        super::progression::mark_pending_status_update(state, conn_id, false);
    } else {
        let social = encode_social_action(char_id as i32, 15);
        broadcast_to_player_and_viewers(state, conn_id, &social, outbound);
        if let Ok(st) = store.lock() {
            send_skills_and_shortcut_refresh(&st, state, conn_id, char_id, &skills, outbound);
        }
        send_ex_storage_max_count(state, conn_id, outbound);
        queue_send(&mut state.sessions, conn_id, &user_info_pkt, outbound);
        send_full_status_update(
            state,
            conn_id,
            &ch,
            &view,
            max_hp,
            max_hp,
            max_mp,
            max_mp,
            max_cp,
            max_cp,
            false,
            outbound,
        );
        broadcast_char_info_to_viewers(state, conn_id, outbound);
    }
    Ok(())
}

/// Refreshes profession skills and actor packets after a completed promotion
/// (used by `Q1001` `refresh` bypass when a previous refresh failed).
#[allow(clippy::too_many_arguments)]
pub(super) fn refresh_character_class_skills(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    char_id: i64,
    class_id: i32,
    level: i32,
    outbound: &mut Vec<OutboundCmd>,
) -> Result<(), &'static str> {
    let skills = {
        let Ok(mut st) = store.lock() else {
            return Err("store_unavailable");
        };
        award_skills_for_class_and_level(
            &mut st,
            world_data,
            char_id,
            class_id,
            level,
        )
    };
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.known_skills.clear();
        for &(sid, lv, passive) in &skills {
            session.known_skills.insert(sid, (lv, passive));
        }
    }
    let Some(ch) = load_actor_record_for_refresh(store, state, conn_id, char_id) else {
        return Err("reload_failed");
    };
    let Some((ch, view, user_info_pkt, max_hp, max_mp, max_cp)) =
        refresh_actor_after_progression_change(
            world_data,
            store,
            state,
            conn_id,
            ch,
            outbound,
        )
    else {
        return Err("refresh_failed");
    };
    if super::progression::is_pending_appear(state, conn_id) {
        super::progression::mark_pending_skills_list(state, conn_id);
        super::progression::mark_pending_shortcut_refresh(state, conn_id);
        super::progression::mark_pending_ex_storage_max_count(state, conn_id);
        super::progression::mark_pending_status_update(state, conn_id, false);
    } else {
        if let Ok(st) = store.lock() {
            send_skills_and_shortcut_refresh(&st, state, conn_id, char_id, &skills, outbound);
        }
        send_ex_storage_max_count(state, conn_id, outbound);
        queue_send(&mut state.sessions, conn_id, &user_info_pkt, outbound);
        send_full_status_update(
            state,
            conn_id,
            &ch,
            &view,
            ch.hp.clamp(0.0, max_hp),
            max_hp,
            ch.mp.clamp(0.0, max_mp),
            max_mp,
            ch.cp.clamp(0.0, max_cp),
            max_cp,
            false,
            outbound,
        );
        broadcast_char_info_to_viewers(state, conn_id, outbound);
    }
    Ok(())
}

/// Handles `bypass -h change-class ...` (`ChangeClass.js` + `ClassTransfer.js`).
///
/// Works both from a nearby Temple Priest (`TEMPLE_PRIEST_IDS`) and from an
/// opened `.admin` panel (`session.active_admin_panel == true`) without a nearby priest.
pub(super) fn handle_bypass_change_class(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let priest = has_nearby_talk_npc(state, conn_id).filter(|&(_, self_id)| {
        if TEMPLE_PRIEST_IDS.contains(&self_id) {
            return true;
        }
        state.npc_world.npcs.values().any(|n| {
            n.template.self_id == self_id
                && is_guild_master_npc(&n.template.kind, &n.template.title)
        })
    });

    let Some((char_id, current_class_id, current_level, busy, using_admin)) =
        state.sessions.get(&conn_id).and_then(|s| {
            if s.phase != ConnPhase::InWorld {
                return None;
            }
            let actor = s.actor.as_ref()?;
            let now_ms = state.wall_clock.now_ms();
            let snap = state.hot_world.get_entity(actor.char_id as u32)?;
            let dead = (snap.flags & FLAG_ALIVE) == 0;
            let in_combat_flag = (snap.flags & FLAG_COMBAT) != 0;
            let busy = dead
                || actor.private_store_type != 0
                || in_combat_flag
                || s.combat.active_cast.is_some()
                || s.combat.pending_hit.is_some()
                || s.combat.swing_end_ms > now_ms
                || s.active_merchant_trade.is_some()
                || s.active_enchant_item.is_some();
            let using_admin = priest.is_none() && s.active_admin_panel;
            Some((
                actor.char_id,
                actor.class_id,
                actor.level,
                busy,
                using_admin,
            ))
        })
    else {
        return;
    };

    let Some((host_obj_id, host_self_id)) = priest.or_else(|| {
        if using_admin {
            Some((char_id as u32, 7070))
        } else {
            None
        }
    }) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };

    let sub = parts.get(1).copied().unwrap_or("");
    if sub == "menu" {
        let race_arg = parts.get(2).copied().unwrap_or("");
        let race = if matches!(race_arg, "human" | "elven" | "darkelven" | "orcdwarf") {
            race_arg
        } else {
            let actor_race = state
                .sessions
                .get(&conn_id)
                .and_then(|s| s.actor.as_ref())
                .map_or(0, |a| a.race);
            match actor_race {
                1 => "elven",
                2 => "darkelven",
                3 | 4 => "orcdwarf",
                _ => "human",
            }
        };
        let key = format!("Gatekeeper/class-transfer-{race}");
        if let Some(page) = runtime.world_data.html_pages.get(&key) {
            let html = if priest.is_some_and(|(_, sid)| TEMPLE_PRIEST_IDS.contains(&sid)) {
                let link = format!(
                    "<br><a action=\"bypass -h quest {THIRD_PROFESSION_QUEST_ID} offer\">Third Profession Field Trial</a><br></body>"
                );
                inject_before_body_end(page, &link)
            } else {
                page.clone()
            };
            send_npc_html(&mut state.sessions, conn_id, host_obj_id, &html, outbound);
        }
        return;
    }

    if sub == "main" {
        let key = host_self_id.to_string();
        if let Some(page) = runtime.world_data.html_pages.get(&key) {
            send_npc_html(&mut state.sessions, conn_id, host_obj_id, page, outbound);
        }
        return;
    }

    let is_temple_priest_host = priest.is_some_and(|(_, sid)| TEMPLE_PRIEST_IDS.contains(&sid));
    let can_direct_transfer = using_admin
        || is_temple_priest_host
        || (priest.is_some() && state.sim.config.general.auto_class_master);

    let Ok(target_class_id) = sub.parse::<i32>() else {
        return;
    };

    if busy {
        send_npc_html(
            &mut state.sessions,
            conn_id,
            host_obj_id,
            "<html><body>Class Transfer:<br>You cannot change your class while in combat, trading, or busy.</body></html>",
            outbound,
        );
        return;
    }

    if runtime
        .store
        .lock()
        .ok()
        .is_some_and(|st| st.active_subclass_index(char_id) != 0)
    {
        send_npc_html(
            &mut state.sessions,
            conn_id,
            host_obj_id,
            "<html><body>Class Transfer:<br>Subclasses cannot perform class transfers.</body></html>",
            outbound,
        );
        return;
    }

    let mut consume_items: Vec<u32> = Vec::new();
    let is_first_prof = is_first_profession_target(current_class_id, target_class_id);
    if is_first_prof {
        let outcome = l2_quest_core::runtime_rules::evaluate_first_profession_transfer(
            i64::from(current_class_id),
            i64::from(target_class_id),
            current_level,
            true,
            true,
        );
        if !outcome.transferred {
            let html = format!(
                r#"<html><body>Class Transfer:<br>You must be at least level <font color="LEVEL">{}</font> to perform this class transfer.</body></html>"#,
                l2_quest_core::runtime_rules::FIRST_PROFESSION_MIN_LEVEL
            );
            send_npc_html(&mut state.sessions, conn_id, host_obj_id, &html, outbound);
            return;
        }
    } else {
        let Some(required_level) = check_class_transfer_eligibility(current_class_id, target_class_id)
        else {
            let _ = l2_quest_core::runtime_rules::evaluate_first_profession_transfer(
                i64::from(current_class_id),
                i64::from(target_class_id),
                current_level,
                false,
                true,
            );
            send_npc_html(
                &mut state.sessions,
                conn_id,
                host_obj_id,
                "<html><body>Class Transfer:<br>This class transfer is not available for your current profession.</body></html>",
                outbound,
            );
            return;
        };

        if current_level < required_level {
            let html = format!(
                r#"<html><body>Class Transfer:<br>You must be at least level <font color="LEVEL">{required_level}</font> to perform this class transfer.</body></html>"#
            );
            send_npc_html(&mut state.sessions, conn_id, host_obj_id, &html, outbound);
            return;
        }
    }

    if !can_direct_transfer {
        let Some(req) =
            l2_quest_core::class_transfer_marks::requirement_for(current_class_id, target_class_id)
        else {
            send_npc_html(
                &mut state.sessions,
                conn_id,
                host_obj_id,
                "<html><body>Class Transfer:<br>Class transfer to this profession at this master requires completing the Third Profession Field Trial (Q1001) at a Temple Priest (or enabling General.autoClassMaster).</body></html>",
                outbound,
            );
            return;
        };
        let held_ids: HashSet<i32> = runtime
            .store
            .lock()
            .ok()
            .and_then(|st| st.character_by_id(char_id))
            .map(|ch| {
                ch.items
                    .iter()
                    .filter(|it| !it.equipped && it.amount > 0)
                    .map(|it| it.self_id as i32)
                    .collect()
            })
            .unwrap_or_default();
        let missing = l2_quest_core::class_transfer_marks::missing_items(
            req.required_items,
            |iid| held_ids.contains(&iid),
        );
        if !missing.is_empty() {
            let names: Vec<String> = missing
                .iter()
                .map(|&iid| {
                    runtime
                        .world_data
                        .item_wire
                        .get(&(iid as u32))
                        .map(|w| html_esc(&w.name))
                        .unwrap_or_else(|| format!("item #{iid}"))
                })
                .collect();
            let html = format!(
                r#"<html><body>Class Transfer:<br>Class transfer at this master requires completing your profession quest. Missing proof item(s): <font color="LEVEL">{}</font>. (Or enable General.autoClassMaster.)</body></html>"#,
                names.join(", ")
            );
            send_npc_html(&mut state.sessions, conn_id, host_obj_id, &html, outbound);
            return;
        }
        consume_items = req.required_items.iter().map(|&id| id as u32).collect();
    }

    let auto_learn_on_transfer = using_admin || state.sim.config.general.auto_learn_skills;
    if promote_character_class_inner(
        &runtime.world_data,
        &runtime.store,
        state,
        conn_id,
        char_id,
        Some(current_class_id),
        target_class_id,
        current_level,
        &consume_items,
        auto_learn_on_transfer,
        outbound,
    )
    .is_err()
    {
        send_npc_html(
            &mut state.sessions,
            conn_id,
            host_obj_id,
            "<html><body>Class Transfer:<br>The class transfer could not be completed. Your previous profession was restored.</body></html>",
            outbound,
        );
        return;
    }

    let raw_class_name = parts.get(2..).map(|rest| rest.join(" ")).unwrap_or_default();
    let class_name = if raw_class_name.trim().is_empty() {
        "new profession"
    } else {
        raw_class_name.trim()
    };
    let html = format!(
        r#"<html><body>Class Transfer:<br>Congratulations! You have successfully advanced your path and became a <font color="LEVEL">{}</font>!<br><br><a action="bypass -h change-class main">Return</a></body></html>"#,
        html_esc(class_name)
    );
    send_npc_html(&mut state.sessions, conn_id, host_obj_id, &html, outbound);
}

/// Returns direct child classes eligible at `(current_class_id, level)` using the
/// canonical `FIRST_PROF_MAP` / `SECOND_PROF_MAP` / `third_profession` tables.
pub(super) fn eligible_auto_class_targets(
    world_data: &LoadedWorldData,
    current_class_id: i32,
    level: i32,
) -> Vec<(i32, String)> {
    let mut out = Vec::new();
    let label = |cid: i32| -> String {
        super::observer_bridge::class_name(world_data, cid)
    };
    if level >= l2_quest_core::runtime_rules::FIRST_PROFESSION_MIN_LEVEL {
        if let Some((_, children)) = FIRST_PROF_MAP.iter().find(|&&(p, _)| p == current_class_id) {
            for &cid in *children {
                out.push((cid, label(cid)));
            }
        }
    }
    if level >= 40 {
        if let Some((_, children)) = SECOND_PROF_MAP.iter().find(|&&(p, _)| p == current_class_id) {
            for &cid in *children {
                out.push((cid, label(cid)));
            }
        }
    }
    if level >= 76 {
        if let Some(route) = l2_quest_core::third_profession::for_parent_class(current_class_id) {
            out.push((route.class_id, label(route.class_id)));
        }
    }
    out
}

/// Opens the opt-in `[General] autoClassMaster` branch-selection dialog when enabled.
pub(super) fn send_auto_class_master_dialog(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    if !state.sim.config.general.auto_class_master {
        return;
    }
    let Some((char_id, class_id, level)) = state.sessions.get(&conn_id).and_then(|s| {
        if s.phase != ConnPhase::InWorld {
            return None;
        }
        let a = s.actor.as_ref()?;
        Some((a.char_id as u32, a.class_id, a.level))
    }) else {
        return;
    };
    let choices = eligible_auto_class_targets(world_data, class_id, level);
    let mut html = String::from("<html><body><font color=\"LEVEL\">Class Master</font><br>");
    if choices.is_empty() {
        html.push_str(
            "No class transfer is currently available at your level and profession.<br></body></html>",
        );
    } else {
        html.push_str("Choose your next profession:<br><br>");
        for (cid, name) in choices {
            html.push_str(&format!(
                r#"<a action="bypass -h auto-class-master {cid}">{}</a><br>"#,
                html_esc(&name)
            ));
        }
        html.push_str("</body></html>");
    }
    send_npc_html(&mut state.sessions, conn_id, char_id, &html, outbound);
}

/// Handles `bypass -h auto-class-master [class_id]` when `[General] autoClassMaster = true`.
pub(super) fn handle_bypass_auto_class_master(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    if !state.sim.config.general.auto_class_master {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    let Some(arg) = parts.get(1).copied().filter(|s| !s.is_empty() && *s != "menu") else {
        send_auto_class_master_dialog(&runtime.world_data, state, conn_id, outbound);
        return;
    };
    let Ok(target_class_id) = arg.parse::<i32>() else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let Some((char_id, current_class_id, current_level, busy)) =
        state.sessions.get(&conn_id).and_then(|s| {
            if s.phase != ConnPhase::InWorld {
                return None;
            }
            let actor = s.actor.as_ref()?;
            let now_ms = state.wall_clock.now_ms();
            let snap = state.hot_world.get_entity(actor.char_id as u32)?;
            let dead = (snap.flags & FLAG_ALIVE) == 0;
            let in_combat = (snap.flags & FLAG_COMBAT) != 0;
            let busy = dead
                || actor.private_store_type != 0
                || in_combat
                || s.combat.active_cast.is_some()
                || s.combat.pending_hit.is_some()
                || s.combat.swing_end_ms > now_ms
                || s.active_merchant_trade.is_some()
                || s.active_enchant_item.is_some();
            Some((actor.char_id, actor.class_id, actor.level, busy))
        })
    else {
        return;
    };
    if busy {
        send_npc_html(
            &mut state.sessions,
            conn_id,
            char_id as u32,
            "<html><body>Class Master:<br>You cannot change your class while in combat, trading, or busy.</body></html>",
            outbound,
        );
        return;
    }
    if runtime
        .store
        .lock()
        .ok()
        .is_some_and(|st| st.active_subclass_index(char_id) != 0)
    {
        send_npc_html(
            &mut state.sessions,
            conn_id,
            char_id as u32,
            "<html><body>Class Master:<br>Subclasses cannot perform class transfers.</body></html>",
            outbound,
        );
        return;
    }
    let Some(required_level) = check_class_transfer_eligibility(current_class_id, target_class_id)
    else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    if current_level < required_level {
        let html = format!(
            r#"<html><body>Class Master:<br>You must be at least level <font color="LEVEL">{required_level}</font> for this class transfer.</body></html>"#
        );
        send_npc_html(&mut state.sessions, conn_id, char_id as u32, &html, outbound);
        return;
    }
    let auto_learn = state.sim.config.general.auto_learn_skills;
    if promote_character_class_with_skill_policy(
        &runtime.world_data,
        &runtime.store,
        state,
        conn_id,
        char_id,
        target_class_id,
        current_level,
        auto_learn,
        outbound,
    )
    .is_err()
    {
        send_npc_html(
            &mut state.sessions,
            conn_id,
            char_id as u32,
            "<html><body>Class Master:<br>The class transfer could not be completed.</body></html>",
            outbound,
        );
        return;
    }
    let class_name = super::observer_bridge::class_name(&runtime.world_data, target_class_id);
    let html = format!(
        r#"<html><body>Class Master:<br>You have advanced to <font color="LEVEL">{}</font>!</body></html>"#,
        html_esc(&class_name)
    );
    send_npc_html(&mut state.sessions, conn_id, char_id as u32, &html, outbound);
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::persistence::WorldStore;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use l2_c4_protocol::PacketReader;

    static TEST_TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

    pub(in crate::game_server) struct LocalTempDir {
        path: PathBuf,
    }

    impl LocalTempDir {
        fn new(tag: &str) -> Self {
            let seq = TEST_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "l2_admin_test_{tag}_{}_{}",
                std::process::id(),
                seq
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).expect("create temp dir");
            Self { path }
        }
    }

    impl Drop for LocalTempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    pub(in crate::game_server) fn setup_runtime() -> (LocalTempDir, GameRuntime) {
        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load data"));
        let temp = LocalTempDir::new("admin");
        let (mut store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));
        let store = Arc::new(Mutex::new(store));
        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let initial_world = WorldState {
            sim: WorldSim::default(),
            sessions: HashMap::new(),
            char_to_conn: HashMap::new(),
            hot_world: HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            npc_world: NpcWorld::new(start_ms),
            ground_items: GroundItemWorld::new(),
            geodata: geodata::NativeGeodata::new(std::path::PathBuf::new()),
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
        let runtime = GameRuntime {
            opts: GameServerOptions::default(),
            world_data,
            store,
            admissions: SessionAdmissionBook::new(),
            state: Mutex::new(initial_world),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
            perf: Default::default(),
        };
        (temp, runtime)
    }

    pub(in crate::game_server) fn spawn_player(
        runtime: &GameRuntime,
        state: &mut WorldState,
        conn_id: u64,
        account: &str,
        name: &str,
        class_id: i32,
        level: i32,
        x: i32,
        y: i32,
        z: i32,
    ) -> i64 {
        {
            let mut st = runtime.store.lock().unwrap();
            st.ensure_account(account, "test").unwrap();
        }
        let char_id = {
            let mut st = runtime.store.lock().unwrap();
            let ch = st
                .create_character(NewCharacterSpec {
                    username: account.to_string(),
                    name: name.to_string(),
                    class_id,
                    race: 0,
                    sex: 0,
                    face: 0,
                    hair: 0,
                    hair_color: 0,
                    level,
                    hp: 100.0,
                    max_hp: 100.0,
                    mp: 50.0,
                    max_mp: 50.0,
                    cp: 40.0,
                    max_cp: 40.0,
                    loc_x: x,
                    loc_y: y,
                    loc_z: z,
                    starter_items: vec![],
                    starter_skills: vec![],
                    starter_shortcuts: vec![],
                })
                .unwrap();
            ch.id
        };
        let (_, view) = {
            let st = runtime.store.lock().unwrap();
            let ch = st.character_by_id(char_id).unwrap();
            build_user_info_and_view_with_stats(&ch, &runtime.world_data, 0, true)
        };
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: char_id as u32,
            flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
            hp: 100.0,
            max_hp: 100.0,
            mp: 50.0,
            max_mp: 50.0,
            cp: 40.0,
            max_cp: 40.0,
            hp_regen: 2.0,
            mp_regen: 1.0,
            cp_regen: 1.0,
            x: x as f32,
            y: y as f32,
            z: z as f32,
            move_speed: view.run_speed as f32,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        state.aoi_grid.upsert(char_id as u32, f64::from(x), f64::from(y));
        state.char_to_conn.insert(char_id, conn_id);
        let mut sess = ConnSession::new([0u8; 8]);
        sess.phase = ConnPhase::InWorld;
        sess.username = Some(account.to_string());
        sess.selected_char_id = Some(char_id);
        sess.actor = Some(view);
        state.sessions.insert(conn_id, sess);
        char_id
    }

    fn packets_for(outbound: &[OutboundCmd], target_conn: u64) -> Vec<Vec<u8>> {
        outbound
            .iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(cid, frame) if *cid == target_conn => {
                    unframe_body(frame).ok().map(|b| b.to_vec())
                }
                _ => None,
            })
            .collect()
    }

    fn decode_npc_html(body: &[u8]) -> (i32, String) {
        assert_eq!(body[0], 0x0f);
        let mut r = PacketReader::new(body);
        (r.read_d().unwrap(), r.read_s().unwrap())
    }

    #[derive(Debug, Default)]
    struct UserInfoProbe {
        class_id: i32,
        level: i32,
        max_hp: i32,
        hp: i32,
        max_mp: i32,
        mp: i32,
        p_atk: i32,
        atk_spd: i32,
        p_def: i32,
        m_atk: i32,
        cast_spd: i32,
        m_def: i32,
        abnormal_mask: i32,
        max_cp: i32,
        cp: i32,
    }

    fn parse_user_info_probe(body: &[u8]) -> UserInfoProbe {
        assert_eq!(body[0], 0x04);
        let mut r = PacketReader::new(body);
        for _ in 0..5 {
            let _ = r.read_d().unwrap(); // locX, locY, locZ, boat, actorId
        }
        let _ = r.read_s().unwrap(); // name
        let ints: Vec<i32> = (0..16).map(|_| r.read_d().unwrap()).collect();
        for _ in 0..3 {
            let _ = r.read_d().unwrap(); // total_load, max_load, 0x28
        }
        for _ in 0..32 {
            let _ = r.read_d().unwrap(); // paperdoll ids
        }
        let p_atk = r.read_d().unwrap();
        let atk_spd = r.read_d().unwrap();
        let p_def = r.read_d().unwrap();
        let _evasion = r.read_d().unwrap();
        let _accur = r.read_d().unwrap();
        let _crit = r.read_d().unwrap();
        let m_atk = r.read_d().unwrap();
        let cast_spd = r.read_d().unwrap();
        let _atk_spd_dup = r.read_d().unwrap();
        let m_def = r.read_d().unwrap();
        let _pvp_flag = r.read_d().unwrap();
        let _karma = r.read_d().unwrap();
        for _ in 0..8 {
            let _ = r.read_d().unwrap(); // run/walk/swim/floating speeds
        }
        for _ in 0..4 {
            let _ = r.read_f().unwrap(); // move/atk mult, radius, size
        }
        for _ in 0..4 {
            let _ = r.read_d().unwrap(); // hair, hair_color, face, is_gm
        }
        let _ = r.read_s().unwrap(); // title
        for _ in 0..5 {
            let _ = r.read_d().unwrap(); // clan/crest/ally/ally crest/relation
        }
        for _ in 0..3 {
            let _ = r.read_c().unwrap(); // mount, private store, crafter
        }
        for _ in 0..2 {
            let _ = r.read_d().unwrap(); // pk, pvp
        }
        let cubic_count = r.read_h().unwrap();
        for _ in 0..cubic_count {
            let _ = r.read_h().unwrap();
        }
        let _ = r.read_c().unwrap(); // party matching
        let abnormal_mask = r.read_d().unwrap();
        let _ = r.read_c().unwrap();
        let _ = r.read_d().unwrap(); // clan privileges
        for _ in 0..7 {
            let _ = r.read_d().unwrap();
        }
        let _ = r.read_h().unwrap(); // rec remain
        let _ = r.read_h().unwrap(); // eval score
        let _ = r.read_d().unwrap(); // mount npc id
        let _ = r.read_h().unwrap(); // inventory limit
        let class_id = r.read_d().unwrap();
        let _ = r.read_d().unwrap();
        let max_cp = r.read_d().unwrap();
        let cp = r.read_d().unwrap();
        UserInfoProbe {
            class_id,
            level: ints[3],
            max_hp: ints[11],
            hp: ints[12],
            max_mp: ints[13],
            mp: ints[14],
            p_atk,
            atk_spd,
            p_def,
            m_atk,
            cast_spd,
            m_def,
            abnormal_mask,
            max_cp,
            cp,
        }
    }

    fn parse_status_update_probe(body: &[u8]) -> (i32, HashMap<i32, i32>) {
        assert_eq!(body[0], 0x0e);
        let mut r = PacketReader::new(body);
        let target_id = r.read_d().unwrap();
        let count = r.read_d().unwrap();
        let mut attrs = HashMap::with_capacity(count.max(0) as usize);
        for _ in 0..count {
            let key = r.read_d().unwrap();
            let value = r.read_d().unwrap();
            attrs.insert(key, value);
        }
        (target_id, attrs)
    }

    /// C4 `UserInfo` writes raw floats through `writeD` (truncating), while the
    /// admin `levelStatusParams` path rounds status attributes. The two packets
    /// can therefore differ by 1 on fractional max HP/MP/CP; assert they agree
    /// within that wire rounding rather than exact equality.
    fn assert_su_matches_ui(
        su: &HashMap<i32, i32>,
        attr: i32,
        ui_value: i32,
        label: &str,
    ) {
        let status = su
            .get(&attr)
            .copied()
            .unwrap_or_else(|| panic!("{label}: missing StatusUpdate attr 0x{attr:02x}"));
        assert!(
            (status - ui_value).abs() <= 1,
            "{label}: StatusUpdate 0x{attr:02x}={status} vs UserInfo {ui_value} (rounding/truncation tolerance 1)"
        );
    }

    fn parse_abnormal_count(body: &[u8]) -> usize {
        assert_eq!(body[0], 0x7f);
        let mut r = PacketReader::new(body);
        r.read_h().unwrap().max(0) as usize
    }

    fn parse_etc_expertise_penalty(body: &[u8]) -> i32 {
        assert_eq!(body[0], 0xf3, "expected EtcStatusUpdate");
        let mut r = PacketReader::new(body);
        for _ in 0..4 {
            let _ = r.read_d().unwrap();
        }
        r.read_d().unwrap()
    }

    fn parse_char_info_abnormal_mask(body: &[u8]) -> i32 {
        assert_eq!(body[0], 0x03);
        let mut r = PacketReader::new(body);
        for _ in 0..5 {
            let _ = r.read_d().unwrap();
        }
        let _ = r.read_s().unwrap(); // name
        for _ in 0..3 {
            let _ = r.read_d().unwrap(); // race, sex, class
        }
        for _ in 0..11 {
            let _ = r.read_d().unwrap(); // hair-all, head..hair slot
        }
        for _ in 0..14 {
            let _ = r.read_d().unwrap(); // pvp/karma/cast/atk/spd copies
        }
        for _ in 0..4 {
            let _ = r.read_f().unwrap(); // move/atk mult, radius, size
        }
        for _ in 0..3 {
            let _ = r.read_d().unwrap(); // hair, hair_color, face
        }
        let _ = r.read_s().unwrap(); // title
        for _ in 0..5 {
            let _ = r.read_d().unwrap(); // clan/crest/ally/ally crest/relation
        }
        for _ in 0..7 {
            let _ = r.read_c().unwrap(); // standing/running/combat/dead/invisible/mount/store
        }
        let cubic_count = r.read_h().unwrap();
        for _ in 0..cubic_count {
            let _ = r.read_h().unwrap();
        }
        let _ = r.read_c().unwrap(); // party matching
        r.read_d().unwrap()
    }

    fn unbuffed_user_info_probe(
        runtime: &GameRuntime,
        ch_id: i64,
        expand_inv_level: i32,
    ) -> UserInfoProbe {
        let ch = runtime.store.lock().unwrap().character_by_id(ch_id).unwrap();
        let (pkt, _) =
            build_user_info_and_view_with_stats(&ch, &runtime.world_data, expand_inv_level, true);
        parse_user_info_probe(&pkt)
    }

    struct PurchaseListProbe {
        list_id: i32,
        count: i16,
    }

    fn parse_purchase_list_probe(body: &[u8]) -> PurchaseListProbe {
        assert_eq!(body[0], 0x11);
        let mut r = PacketReader::new(body);
        let _adena = r.read_d().unwrap();
        let list_id = r.read_d().unwrap();
        let count = r.read_h().unwrap();
        PurchaseListProbe { list_id, count }
    }

    type TestRawClient = super::super::tests::RawClient;

    fn live_send_bypass(client: &mut TestRawClient, link: &str) {
        let mut w = l2_c4_protocol::wire::PacketWriter::with_capacity(0x21, 64);
        w.write_s(link);
        client.send_packet(w.finish(true));
    }

    fn live_send_speak(client: &mut TestRawClient, text: &str) {
        let mut w = l2_c4_protocol::wire::PacketWriter::with_capacity(0x38, 32);
        w.write_s(text).write_d(0);
        client.send_packet(w.finish(true));
    }

    fn live_recv_until(client: &mut TestRawClient, opcode: u8) -> Vec<u8> {
        for _ in 0..1024 {
            let pkt = client.recv_packet();
            if pkt.first().copied() == Some(opcode) {
                return pkt;
            }
        }
        panic!("did not receive opcode 0x{opcode:02x}");
    }

    fn live_recv_through(client: &mut TestRawClient, opcode: u8) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        for _ in 0..1024 {
            let pkt = client.recv_packet();
            let hit = pkt.first().copied() == Some(opcode);
            out.push(pkt);
            if hit {
                return out;
            }
        }
        panic!("did not receive opcode 0x{opcode:02x}");
    }

    fn live_enter_world(client: &mut TestRawClient) {
        super::super::tests::send_protocol_version(client, 656);
        assert_eq!(client.recv_packet()[0], 0x00);
        super::super::tests::send_auth_login(client, "headless_1", 0, 0);
        assert_eq!(client.recv_packet()[0], 0x13);
        super::super::tests::send_create_char(client, "WireBtn1", 0, 0, 0);
        assert_eq!(client.recv_packet()[0], 0x19);
        assert_eq!(client.recv_packet()[0], 0x13);
        super::super::tests::send_char_selected(client, 0);
        assert_eq!(client.recv_packet()[0], 0x15);
        super::super::tests::send_enter_world(client);
        let _ = live_recv_until(client, 0x04);
        let _ = live_recv_until(client, 0x04);
    }

    fn live_admin_opts() -> GameServerOptions {
        GameServerOptions {
            hostname: "127.0.0.1".to_string(),
            port: 0,
            protocol: 656,
            xor_key: [0u8; 8],
            auto_create: true,
            allow_direct_zero_auth: true,
            tick_hz: 32,
            aoi_radius: 3200.0,
            checkpoint_interval_ms: 5000,
            show_monster_level: true,
        }
    }

    #[test]
    fn admin_panel_set_level_and_change_class_work_without_priest() {
        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let p1 = spawn_player(&runtime, &mut state, 1, "headless_1", "AdmHero1", 0, 1, 83400, 147943, -3404);
        let _p2 = spawn_player(&runtime, &mut state, 2, "headless_2", "AdmWatch2", 0, 1, 83450, 147943, -3404);

        let mut aoi_out = Vec::new();
        super::super::aoi::refresh_all_aoi(
            &mut state,
            runtime.opts.aoi_radius,
            runtime.opts.show_monster_level,
            &mut aoi_out,
        );

        // 1. `.admin` opens Admin/main and does NOT broadcast chat.
        let mut adm_out = Vec::new();
        runtime.on_speak(&mut state, 1, CHAT_ALL, ".admin".to_string(), None, &mut adm_out);
        let p1_adm = packets_for(&adm_out, 1);
        assert_eq!(p1_adm.iter().map(|p| p[0]).collect::<Vec<_>>(), vec![0x0f, 0x25]);
        let (_, main_html) = decode_npc_html(&p1_adm[0]);
        assert!(main_html.contains("L2Solo Admin - Main"));
        assert!(packets_for(&adm_out, 2).is_empty());
        assert!(state.sessions[&1].active_admin_panel);

        // 2. `admin-set-level 76` updates level, exp, vitals, skills, and sends UserInfo + SkillsList + StatusUpdate + SocialAction.
        let mut lvl_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "admin-set-level 76", &mut lvl_out);
        let p1_lvl = packets_for(&lvl_out, 1);
        assert!(p1_lvl.iter().any(|p| p[0] == 0x2d), "SocialAction(15) on level up");
        assert!(p1_lvl.iter().any(|p| p[0] == 0x58), "SkillsList 0x58");
        assert!(p1_lvl.iter().any(|p| p[0] == 0x04), "UserInfo 0x04");
        assert!(p1_lvl.iter().any(|p| p[0] == 0x0e), "StatusUpdate 0x0e");
        assert!(p1_lvl.iter().any(|p| p[0] == 0x4a), "Speak confirmation");
        assert!(packets_for(&lvl_out, 2).iter().any(|p| p[0] == 0x03), "viewer receives CharInfo");

        {
            let st = runtime.store.lock().unwrap();
            let ch = st.character_by_id(p1).unwrap();
            assert_eq!(ch.level, 76);
            assert_eq!(
                ch.exp,
                runtime.world_data.static_world.experience().exp_for_level(76).unwrap() as i64
            );
            assert!(!st.skills_for_character(p1).is_empty());
        }

        // Leveling down does NOT emit SocialAction(15) and does NOT downgrade owned skills.
        let mut down_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "admin-set-level 10", &mut down_out);
        assert!(!packets_for(&down_out, 1).iter().any(|p| p[0] == 0x2d));
        assert_eq!(
            runtime.store.lock().unwrap().character_by_id(p1).unwrap().level,
            10
        );
        let mut back_up_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "admin-set-level 76", &mut back_up_out);

        // 3. ChangeClass from opened .admin panel without a nearby priest: 0 -> 1 (Warrior) -> 2 (Gladiator) -> 88 (Duelist).
        let mut menu_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "change-class menu human", &mut menu_out);
        let (_, menu_html) = decode_npc_html(&packets_for(&menu_out, 1)[0]);
        assert!(menu_html.contains("Human Class Transfer"));
        assert!(!menu_html.contains("Third Profession Field Trial"));

        for (cid, name) in [(1, "Warrior"), (2, "Gladiator"), (88, "Duelist")] {
            let mut cc_out = Vec::new();
            runtime.on_html_link(
                &mut state,
                1,
                &format!("change-class {cid} {name}"),
                &mut cc_out,
            );
            let p1_cc = packets_for(&cc_out, 1);
            assert!(p1_cc.iter().any(|p| p[0] == 0x2d));
            assert!(p1_cc.iter().any(|p| p[0] == 0x58));
            assert!(p1_cc.iter().any(|p| p[0] == 0xfe));
            assert!(p1_cc.iter().any(|p| p[0] == 0x04));
            assert!(p1_cc.iter().any(|p| p[0] == 0x0e));
            let html_pkt = p1_cc.iter().find(|p| p[0] == 0x0f).unwrap();
            let (_, html) = decode_npc_html(html_pkt);
            assert!(html.contains(name));
            assert_eq!(
                runtime.store.lock().unwrap().character_by_id(p1).unwrap().class_id,
                cid
            );
        }

        // Talking to a non-priest NPC clears active_admin_panel, so ChangeClass is denied afterward.
        let lector_tmpl = Arc::clone(runtime.world_data.npc_templates.get(&7001).unwrap());
        let lector_id = state.npc_world.allocate_id();
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: lector_id,
            flags: l2_hot_world_core::FLAG_ALIVE | l2_hot_world_core::FLAG_NPC,
            hp: 100.0,
            max_hp: 100.0,
            mp: 100.0,
            max_mp: 100.0,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: 1.0,
            mp_regen: 1.0,
            cp_regen: 0.0,
            x: 83410.0,
            y: 147943.0,
            z: -3404.0,
            move_speed: 80.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        state.npc_world.npcs.insert(
            lector_id,
            NpcInstance {
                id: lector_id,
                template: lector_tmpl,
                blueprint: None,
                head: 0,
                dead: false,
                state_run: false,
            show_summon_animation: false,
                state_attack: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: 0,
                home_y: 0,
                home_z: 0,
            },
        );
        let mut talk_out = Vec::new();
        super::super::npc_dialog::on_npc_talk(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            1,
            lector_id,
            &mut talk_out,
        );
        assert!(!state.sessions[&1].active_admin_panel);
        let mut denied_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "change-class menu human", &mut denied_out);
        assert_eq!(
            packets_for(&denied_out, 1)
                .iter()
                .map(|p| p[0])
                .collect::<Vec<_>>(),
            vec![0x25]
        );
    }

    #[test]
    fn admin_give_adena_teleports_saved_locations_shop_and_full_buff() {
        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let p1 = spawn_player(&runtime, &mut state, 1, "headless_1", "AdmGive1", 0, 10, 83400, 147943, -3404);
        let p2 = spawn_player(&runtime, &mut state, 2, "headless_2", "AdmRecv2", 0, 10, 83450, 147943, -3404);

        // Give Adena to online target (p2), offline character, overflow rejection, and missing target.
        let mut g_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "admin-give-adena admrecv2 50000", &mut g_out);
        assert!(packets_for(&g_out, 2).iter().any(|p| p[0] == 0x1b));
        assert!(packets_for(&g_out, 1).iter().any(|p| p[0] == 0x4a));
        {
            let st = runtime.store.lock().unwrap();
            let ch2 = st.character_by_id(p2).unwrap();
            assert_eq!(total_adena_of(&ch2.items).0, 50_000);
        }

        // Offline character (created in DB only, not online in sessions).
        let p3 = {
            let mut st = runtime.store.lock().unwrap();
            st.ensure_account("headless_3", "test").unwrap();
            st.create_character(NewCharacterSpec {
                username: "headless_3".to_string(),
                name: "AdmOff3".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 1,
                hp: 80.0,
                max_hp: 80.0,
                mp: 30.0,
                max_mp: 30.0,
                cp: 32.0,
                max_cp: 32.0,
                loc_x: 0,
                loc_y: 0,
                loc_z: 0,
                starter_items: vec![],
                starter_skills: vec![],
                starter_shortcuts: vec![],
            })
            .unwrap()
            .id
        };
        let mut off_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "admin-give-adena admoff3 12345", &mut off_out);
        assert!(packets_for(&off_out, 1).iter().any(|p| p[0] == 0x4a));
        assert_eq!(
            total_adena_of(&runtime.store.lock().unwrap().character_by_id(p3).unwrap().items).0,
            12_345
        );

        // Overflow check (50000 + i32::MAX > i32::MAX).
        let mut ovf_out = Vec::new();
        runtime.on_html_link(
            &mut state,
            1,
            &format!("admin-give-adena AdmRecv2 {}", i32::MAX),
            &mut ovf_out,
        );
        let ovf_pkts = packets_for(&ovf_out, 1);
        assert!(ovf_pkts.iter().any(|p| p[0] == 0x4a));
        assert!(ovf_pkts.iter().any(|p| p[0] == 0x25));

        // Temple Priest ChangeClass without .admin panel (Sylvain 7070).
        let priest_tmpl = Arc::clone(runtime.world_data.npc_templates.get(&7070).unwrap());
        let priest_id = state.npc_world.allocate_id();
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: priest_id,
            flags: l2_hot_world_core::FLAG_ALIVE | l2_hot_world_core::FLAG_NPC,
            hp: 100.0,
            max_hp: 100.0,
            mp: 100.0,
            max_mp: 100.0,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: 1.0,
            mp_regen: 1.0,
            cp_regen: 0.0,
            x: 83410.0,
            y: 147943.0,
            z: -3404.0,
            move_speed: 80.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        state.npc_world.npcs.insert(
            priest_id,
            NpcInstance {
                id: priest_id,
                template: priest_tmpl,
                blueprint: None,
                head: 0,
                dead: false,
                state_run: false,
            show_summon_animation: false,
                state_attack: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: 0,
                home_y: 0,
                home_z: 0,
            },
        );
        let mut ptalk_out = Vec::new();
        super::super::npc_dialog::on_npc_talk(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            1,
            priest_id,
            &mut ptalk_out,
        );
        let mut pmenu_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "change-class menu human", &mut pmenu_out);
        let (_, pmenu_html) = decode_npc_html(&packets_for(&pmenu_out, 1)[0]);
        assert!(pmenu_html.contains("Third Profession Field Trial"));
        // Level 10 cannot take 1st class transfer (requires Lv 20).
        let mut pfail_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "change-class 1 Warrior", &mut pfail_out);
        let (_, pfail_html) = decode_npc_html(&packets_for(&pfail_out, 1)[0]);
        assert!(pfail_html.contains("20"));

        // Admin teleport to coordinates.
        let mut tp_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "admin-teleport 15670 142983 -2705", &mut tp_out);
        assert!(packets_for(&tp_out, 1).iter().any(|p| p[0] == 0x28));
        assert_eq!(
            {
                let st = runtime.store.lock().unwrap();
                let ch1 = st.character_by_id(p1).unwrap();
                (ch1.loc_x, ch1.loc_y, ch1.loc_z)
            },
            (15670, 142983, -2705)
        );

        // Save location, move elsewhere, go to saved location, then delete it.
        let mut save_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "admin-saved-locations save Dion Spot", &mut save_out);
        let (_, saved_html) = decode_npc_html(&packets_for(&save_out, 1)[0]);
        assert!(saved_html.contains("Dion Spot"));
        let saved_id = runtime
            .store
            .lock()
            .unwrap()
            .fetch_saved_locations(p1)
            .unwrap()[0]
            .id;

        let mut rnd_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "admin-teleport-random", &mut rnd_out);
        assert!(packets_for(&rnd_out, 1).iter().any(|p| p[0] == 0x28));

        let mut go_out = Vec::new();
        runtime.on_html_link(
            &mut state,
            1,
            &format!("admin-saved-locations go {saved_id} 0"),
            &mut go_out,
        );
        assert!(packets_for(&go_out, 1).iter().any(|p| p[0] == 0x28));
        runtime.on_appeared(&mut state, 1, &mut go_out);
        let ch1 = runtime.store.lock().unwrap().character_by_id(p1).unwrap();
        assert_eq!((ch1.loc_x, ch1.loc_y, ch1.loc_z), (15670, 142983, -2705));

        let mut del_out = Vec::new();
        runtime.on_html_link(
            &mut state,
            1,
            &format!("admin-saved-locations delete {saved_id} 0"),
            &mut del_out,
        );
        assert!(runtime
            .store
            .lock()
            .unwrap()
            .fetch_saved_locations(p1)
            .unwrap()
            .is_empty());

        // Cap at 100 saved locations rejects 101st via bypass with Speak + notice + ActionFailed.
        {
            let mut st = runtime.store.lock().unwrap();
            for i in 0..WorldStore::MAX_SAVED_LOCATIONS_PER_CHARACTER {
                st.save_location(p1, &format!("Cap {i}"), 100, 100, 0, 0).unwrap();
            }
        }
        let mut cap_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "admin-saved-locations save Overflow", &mut cap_out);
        let cap_pkts = packets_for(&cap_out, 1);
        assert!(cap_pkts.iter().any(|p| p[0] == 0x4a));
        assert!(cap_pkts.iter().any(|p| p[0] == 0x25));
        let (_, cap_html) = decode_npc_html(cap_pkts.iter().find(|p| p[0] == 0x0f).unwrap());
        assert!(cap_html.contains("max 100"));

        // Admin shop opens PurchaseList (0x11) and allows free Purchase (0x1f).
        let mut shop_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "admin-shop supply-soulshots", &mut shop_out);
        let list_pkt = packets_for(&shop_out, 1)
            .into_iter()
            .find(|p| p[0] == 0x11)
            .expect("PurchaseList");
        let mut lr = PacketReader::new(&list_pkt);
        let _adena = lr.read_d().unwrap();
        let list_id = lr.read_d().unwrap();
        let mut buy_out = Vec::new();
        runtime.on_purchase(
            &mut state,
            1,
            Some(l2_c4_protocol::game_requests::PurchaseRequest {
                list_id,
                items_flat: vec![1835, 100],
            }),
            &mut buy_out,
        );
        assert!(packets_for(&buy_out, 1).iter().any(|p| p[0] == 0x1b));
        let ch1_after_buy = runtime.store.lock().unwrap().character_by_id(p1).unwrap();
        assert!(ch1_after_buy
            .items
            .iter()
            .any(|i| i.self_id == 1835 && i.amount == 100));

        // Admin full buff applies all class-profile buffs, updates stats/packets, and persists effects.
        let before_p_atk = state.sessions[&1].actor.as_ref().unwrap().combat.p_atk;
        let mut buff_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "admin-full-buff", &mut buff_out);
        let buff_pkts = packets_for(&buff_out, 1);
        assert!(buff_pkts.iter().any(|p| p[0] == 0x7f), "AbnormalStatusUpdate 0x7f");
        assert!(buff_pkts.iter().any(|p| p[0] == 0xf4), "ShortBuffStatusUpdate 0xf4");
        assert!(buff_pkts.iter().any(|p| p[0] == 0x04), "UserInfo 0x04");
        assert!(buff_pkts.iter().any(|p| p[0] == 0x0e), "StatusUpdate 0x0e");
        assert!(buff_pkts.iter().any(|p| p[0] == 0x4a), "Speak confirmation 0x4a");
        let melee_len = admin_buff_config().profiles["melee"].len();
        assert_eq!(state.sessions[&1].effects.len(), melee_len);
        assert!(state.sessions[&1].actor.as_ref().unwrap().combat.p_atk > before_p_atk);
        let persisted = runtime.store.lock().unwrap().fetch_character_effects(p1);
        assert!(!persisted.is_empty());
        let mut seq_restore = 0u64;
        let restored = super::super::effects::restore_effects_from_json(
            &persisted,
            state.wall_clock.now_ms() + 1000,
            &mut seq_restore,
        );
        assert_eq!(restored.len(), melee_len);
    }

    #[test]
    fn admin_full_buff_selects_all_profiles_and_buffs_active_summon() {
        let buffs = admin_buff_config();
        assert_eq!(buffs.profile_for_class(0).0, "melee");
        assert_eq!(buffs.profile_for_class(90).0, "tank"); // Phoenix Knight -> parent 5 Paladin
        assert_eq!(buffs.profile_for_class(93).0, "dagger"); // Adventurer -> parent 8
        assert_eq!(buffs.profile_for_class(92).0, "archer"); // Sagittarius -> parent 9
        assert_eq!(buffs.profile_for_class(96).0, "summoner"); // Arcana Lord -> parent 14
        assert_eq!(buffs.profile_for_class(94).0, "mage"); // Archmage -> parent 12
        assert_eq!(buffs.profile_for_class(98).0, "support"); // Hierophant -> parent 17

        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let p1 = spawn_player(
            &runtime,
            &mut state,
            1,
            "headless_1",
            "AdmSum1",
            14, // Warlock (summoner profile)
            60,
            83400,
            147943,
            -3404,
        );

        // Summon Kat the Cat (1111) via summon::place_summon.
        let now_ms = state.wall_clock.now_ms();
        let def = runtime.world_data.skill_def(1111).expect("Summon Kat the Cat");
        let level_def = def.resolve_level_def(1).expect("lv1");
        let npc_tmpl_id = level_def.npc_id as u32;
        let mut sum_out = Vec::new();
        let summon_id = super::summon::place_summon(
            &runtime.world_data,
            &mut state,
            1,
            p1,
            def,
            level_def,
            npc_tmpl_id,
            now_ms,
            runtime.opts.aoi_radius,
            &mut sum_out,
        )
        .expect("place_summon");

        let mut buff_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "admin-full-buff", &mut buff_out);
        let pkts = packets_for(&buff_out, 1);
        assert!(pkts.iter().any(|p| p[0] == 0xee), "PartySpelled 0xee for summon");
        assert!(pkts.iter().any(|p| p[0] == 0xb5), "PetStatusUpdate 0xb5");
        assert!(pkts.iter().any(|p| p[0] == 0x16), "NpcInfo 0x16");

        assert_eq!(state.sessions[&1].effects.len(), buffs.profiles["mage"].len());
        assert_eq!(
            state.npc_world.npc_effects.get(&summon_id).map_or(0, Vec::len),
            buffs.servitor_buffs().len()
        );
    }

    #[test]
    fn live_admin_panel_tcp_flow_persists_level_class_adena_and_teleport() {
        use super::super::tests::{
            send_auth_login, send_char_selected, send_create_char, send_enter_world, send_logout,
            send_protocol_version, RawClient, TempDirGuard,
        };
        use l2_c4_protocol::wire::PacketWriter;

        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data =
            Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load real data dir"));
        let temp = TempDirGuard::new("admin_tcp");
        let (mut store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));
        let store = Arc::new(Mutex::new(store));
        let admissions = SessionAdmissionBook::new();

        let opts = GameServerOptions {
            hostname: "127.0.0.1".to_string(),
            port: 0,
            protocol: 656,
            xor_key: [0u8; 8],
            auto_create: true,
            allow_direct_zero_auth: true,
            tick_hz: 32,
            aoi_radius: 3200.0,
            checkpoint_interval_ms: 5000,
            show_monster_level: true,
        };
        let mut server = GameServer::start(
            opts,
            Arc::clone(&world_data),
            Arc::clone(&store),
            admissions,
        )
        .unwrap();
        let port = server.local_port();

        let mut c1 = RawClient::connect(port, [0u8; 8]);
        send_protocol_version(&mut c1, 656);
        assert_eq!(c1.recv_packet()[0], 0x00);
        send_auth_login(&mut c1, "headless_1", 0, 0);
        assert_eq!(c1.recv_packet()[0], 0x13);
        send_create_char(&mut c1, "WireAdm1", 0, 0, 0);
        assert_eq!(c1.recv_packet()[0], 0x19);
        assert_eq!(c1.recv_packet()[0], 0x13);
        send_char_selected(&mut c1, 0);
        assert_eq!(c1.recv_packet()[0], 0x15);
        send_enter_world(&mut c1);

        let recv_until = |c: &mut RawClient, opcode: u8| -> Vec<u8> {
            for _ in 0..512 {
                let p = c.recv_packet();
                if p.first().copied() == Some(opcode) {
                    return p;
                }
            }
            panic!("did not receive opcode 0x{opcode:02x}");
        };
        let _ = recv_until(&mut c1, 0x04);

        // Open .admin via Speak (0x38).
        let mut speak = PacketWriter::with_capacity(0x38, 16);
        speak.write_s(".admin").write_d(0);
        c1.send_packet(speak.finish(true));
        let (_, adm_html) = decode_npc_html(&recv_until(&mut c1, 0x0f));
        assert!(adm_html.contains("L2Solo Admin - Main"));
        assert_eq!(recv_until(&mut c1, 0x25)[0], 0x25);

        // Set level 20, change class to Warrior (1), give 100000 Adena, teleport to Giran.
        for link in [
            "admin-set-level 20",
            "change-class 1 Warrior",
            "admin-give-adena WireAdm1 100000",
            "admin-teleport 83400 147943 -3404",
        ] {
            let mut w = PacketWriter::with_capacity(0x21, 64);
            w.write_s(link);
            c1.send_packet(w.finish(true));
        }

        let tp_pkt = recv_until(&mut c1, 0x28);
        let mut tr = PacketReader::new(&tp_pkt);
        let _cid = tr.read_d().unwrap();
        assert_eq!(tr.read_d().unwrap(), 83400);
        assert_eq!(tr.read_d().unwrap(), 147943);
        assert_eq!(tr.read_d().unwrap(), -3404);
        c1.send_packet(PacketWriter::new(0x30).finish(true));

        // Wait until UserInfo at destination confirms DB writes completed.
        let mut saw_dest_ui = false;
        for _ in 0..512 {
            let p = c1.recv_packet();
            if p[0] == 0x04 {
                let mut ur = PacketReader::new(&p);
                if ur.read_d().unwrap() == 83400 {
                    saw_dest_ui = true;
                    break;
                }
            }
        }
        assert!(saw_dest_ui, "expected UserInfo at Giran after admin-teleport");

        let ch = store.lock().unwrap().character_by_name("WireAdm1").unwrap();
        assert_eq!(ch.level, 20);
        assert_eq!(ch.class_id, 1);
        assert_eq!(total_adena_of(&ch.items).0, 100_000);
        assert_eq!((ch.loc_x, ch.loc_y, ch.loc_z), (83400, 147943, -3404));

        send_logout(&mut c1);
        let _ = recv_until(&mut c1, 0x7e);
        server.close();
    }

    #[test]
    fn admin_set_level_and_change_class_preserve_effects_vitals_and_abnormal_mask() {
        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let p1 = spawn_player(
            &runtime,
            &mut state,
            1,
            "headless_1",
            "AdmEffect1",
            11,
            40,
            83400,
            147943,
            -3404,
        );
        let _p2 = spawn_player(
            &runtime,
            &mut state,
            2,
            "headless_2",
            "AdmWatch2",
            0,
            1,
            83450,
            147943,
            -3404,
        );
        let mut aoi_out = Vec::new();
        super::super::aoi::refresh_all_aoi(
            &mut state,
            runtime.opts.aoi_radius,
            runtime.opts.show_monster_level,
            &mut aoi_out,
        );

        // Open the admin panel and apply the mage full buff.
        let mut adm_out = Vec::new();
        runtime.on_speak(&mut state, 1, CHAT_ALL, ".admin".to_string(), None, &mut adm_out);
        assert!(state.sessions[&1].active_admin_panel);
        let mut buff_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "admin-full-buff", &mut buff_out);
        assert_eq!(state.sessions[&1].effects.len(), admin_buff_config().profiles["mage"].len());
        let db_effects_before = runtime.store.lock().unwrap().fetch_character_effects(p1);
        assert!(db_effects_before.starts_with('[') && db_effects_before.len() > 2);

        // A debuff must keep its abnormal mask through both progression handlers.
        let before_debuff_ms = state.wall_clock.now_ms();
        state.sessions.get_mut(&1).unwrap().effects.push(ActiveEffect {
            key: "stun".to_string(),
            id: 9999,
            level: 1,
            name: "Test Stun".to_string(),
            kind: l2_hot_combat_core::EffectKind::Debuff,
            category: "shock".to_string(),
            stack_family: None,
            stack_order: 0.0,
            dispellable: true,
            toggle: false,
            stats: Vec::new(),
            conditional_stats: Vec::new(),
            bool_stats: Vec::new(),
            dot: None,
            hot: None,
            mana_dot: None,
            mana_hot: None,
            source_id: 0,
            source_playable: false,
            expires_at_ms: Some(before_debuff_ms + 60_000),
            sequence: 9999,
        });
        let expected_mask =
            super::super::effects::compute_abnormal_mask(&state.sessions[&1].effects, before_debuff_ms);
        assert_ne!(expected_mask, 0, "test stun debuff must set a mask bit");

        // --- Set Level while buffed: effective maxes, filled vitals, same mask ---
        let mut lvl_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "admin-set-level 41", &mut lvl_out);
        let lvl_pkts = packets_for(&lvl_out, 1);
        let lvl_ui = parse_user_info_probe(
            lvl_pkts
                .iter()
                .find(|p| p[0] == 0x04)
                .expect("set-level UserInfo"),
        );
        let (_, lvl_su) = parse_status_update_probe(
            lvl_pkts
                .iter()
                .find(|p| p[0] == 0x0e)
                .expect("set-level StatusUpdate"),
        );
        assert_eq!(lvl_ui.level, 41);
        assert_eq!(lvl_ui.abnormal_mask, expected_mask as i32);
        assert_eq!(lvl_ui.hp, lvl_ui.max_hp, "set-level must fill effective HP");
        assert_eq!(lvl_ui.mp, lvl_ui.max_mp, "set-level must fill effective MP");
        assert_su_matches_ui(&lvl_su, 0x0a, lvl_ui.max_hp, "set-level maxHp");
        assert_su_matches_ui(&lvl_su, 0x09, lvl_ui.hp, "set-level hp");
        assert_su_matches_ui(&lvl_su, 0x0c, lvl_ui.max_mp, "set-level maxMp");
        assert_su_matches_ui(&lvl_su, 0x0b, lvl_ui.mp, "set-level mp");
        assert_su_matches_ui(&lvl_su, 0x11, lvl_ui.p_atk, "set-level pAtk");
        assert_su_matches_ui(&lvl_su, 0x12, lvl_ui.atk_spd, "set-level atkSpd");
        assert_su_matches_ui(&lvl_su, 0x17, lvl_ui.m_atk, "set-level mAtk");
        assert_su_matches_ui(&lvl_su, 0x18, lvl_ui.cast_spd, "set-level castSpd");
        assert_su_matches_ui(&lvl_su, 0x19, lvl_ui.m_def, "set-level mDef");
        assert_su_matches_ui(&lvl_su, 0x21, lvl_ui.cp, "set-level cp");
        assert_su_matches_ui(&lvl_su, 0x22, lvl_ui.max_cp, "set-level maxCp");
        let base_lvl_ui = unbuffed_user_info_probe(&runtime, p1, 0);
        assert!(lvl_ui.max_hp > base_lvl_ui.max_hp, "buffed maxHp must exceed unbuffed");
        assert!(lvl_ui.m_atk > base_lvl_ui.m_atk, "buffed mAtk must exceed unbuffed");
        assert!(lvl_ui.cast_spd > base_lvl_ui.cast_spd, "buffed castSpd must exceed unbuffed");
        assert!(lvl_ui.p_def > base_lvl_ui.p_def, "buffed pDef must exceed unbuffed");
        {
            let st = runtime.store.lock().unwrap();
            let db_ch = st.character_by_id(p1).unwrap();
            assert_eq!(db_ch.level, 41);
            assert!((db_ch.max_hp - f64::from(lvl_ui.max_hp)).abs() <= 1.0);
            assert!((db_ch.hp - f64::from(lvl_ui.hp)).abs() <= 1.0);
            assert_eq!(st.fetch_character_effects(p1), db_effects_before);
        }
        let snap = state.hot_world.get_entity(p1 as u32).unwrap();
        assert!((f64::from(snap.max_hp) - f64::from(lvl_ui.max_hp)).abs() <= 1.0);
        assert!((f64::from(snap.max_cp) - f64::from(lvl_ui.max_cp)).abs() <= 1.0);
        let actor = state.sessions[&1].actor.as_ref().unwrap();
        assert_eq!(actor.abnormal_mask, expected_mask);
        assert!((f64_to_i32(actor.combat.m_atk) - lvl_ui.m_atk).abs() <= 1);
        assert!((actor.cast_spd - lvl_ui.cast_spd).abs() <= 1);
        let viewer_ci = packets_for(&lvl_out, 2)
            .into_iter()
            .find(|p| p[0] == 0x03)
            .expect("viewer CharInfo after set-level");
        assert_eq!(parse_char_info_abnormal_mask(&viewer_ci), expected_mask as i32);

        // --- Change Profession while buffed: final UserInfo, StatusUpdate, DB and
        // hot_world must all agree with the active effects and abnormal mask ---
        let mut cc_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "change-class 12 Sorcerer", &mut cc_out);
        let cc_pkts = packets_for(&cc_out, 1);
        let cc_ui = parse_user_info_probe(
            cc_pkts
                .iter()
                .find(|p| p[0] == 0x04)
                .expect("change-class UserInfo"),
        );
        let (_, cc_su) = parse_status_update_probe(
            cc_pkts
                .iter()
                .find(|p| p[0] == 0x0e)
                .expect("change-class StatusUpdate"),
        );
        assert_eq!(cc_ui.class_id, 12);
        assert_eq!(cc_ui.abnormal_mask, expected_mask as i32);
        assert_eq!(cc_ui.hp, cc_ui.max_hp, "change-class must fill effective HP");
        assert_eq!(cc_ui.mp, cc_ui.max_mp, "change-class must fill effective MP");
        assert_su_matches_ui(&cc_su, 0x0a, cc_ui.max_hp, "change-class maxHp");
        assert_su_matches_ui(&cc_su, 0x09, cc_ui.hp, "change-class hp");
        assert_su_matches_ui(&cc_su, 0x0c, cc_ui.max_mp, "change-class maxMp");
        assert_su_matches_ui(&cc_su, 0x0b, cc_ui.mp, "change-class mp");
        assert_su_matches_ui(&cc_su, 0x11, cc_ui.p_atk, "change-class pAtk");
        assert_su_matches_ui(&cc_su, 0x12, cc_ui.atk_spd, "change-class atkSpd");
        assert_su_matches_ui(&cc_su, 0x17, cc_ui.m_atk, "change-class mAtk");
        assert_su_matches_ui(&cc_su, 0x18, cc_ui.cast_spd, "change-class castSpd");
        assert_su_matches_ui(&cc_su, 0x19, cc_ui.m_def, "change-class mDef");
        let base_cc_ui = unbuffed_user_info_probe(&runtime, p1, 0);
        assert!(cc_ui.max_hp > base_cc_ui.max_hp, "change-class UserInfo lost buffed maxHp");
        assert!(cc_ui.m_atk > base_cc_ui.m_atk, "change-class UserInfo lost buffed mAtk");
        assert!(cc_ui.cast_spd > base_cc_ui.cast_spd, "change-class UserInfo lost buffed castSpd");
        assert!(cc_ui.p_def > base_cc_ui.p_def, "change-class UserInfo lost buffed pDef");
        {
            let st = runtime.store.lock().unwrap();
            let db_ch = st.character_by_id(p1).unwrap();
            assert_eq!(db_ch.class_id, 12);
            assert!((db_ch.max_hp - f64::from(cc_ui.max_hp)).abs() <= 1.0);
            assert!((db_ch.hp - f64::from(cc_ui.hp)).abs() <= 1.0);
            assert_eq!(st.fetch_character_effects(p1), db_effects_before);
        }
        let snap2 = state.hot_world.get_entity(p1 as u32).unwrap();
        assert!((f64::from(snap2.max_hp) - f64::from(cc_ui.max_hp)).abs() <= 1.0);
        assert!((f64::from(snap2.max_cp) - f64::from(cc_ui.max_cp)).abs() <= 1.0);
        let actor2 = state.sessions[&1].actor.as_ref().unwrap();
        assert_eq!(actor2.class_id, 12);
        assert_eq!(actor2.abnormal_mask, expected_mask);
        assert!((f64_to_i32(actor2.combat.m_atk) - cc_ui.m_atk).abs() <= 1);
        assert_eq!(actor2.cast_spd, cc_ui.cast_spd);
        let viewer_ci2 = packets_for(&cc_out, 2)
            .into_iter()
            .find(|p| p[0] == 0x03)
            .expect("viewer CharInfo after change-class");
        assert_eq!(parse_char_info_abnormal_mask(&viewer_ci2), expected_mask as i32);
    }

    #[test]
    fn admin_bypass_short_arguments_do_not_panic() {
        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let p1 = spawn_player(
            &runtime,
            &mut state,
            1,
            "headless_1",
            "AdmShort1",
            0,
            20,
            83400,
            147943,
            -3404,
        );

        // `admin-saved-locations save` with no trailing name must use the default
        // location label instead of slicing `parts[2..]` out of bounds.
        let mut save_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "admin-saved-locations save", &mut save_out);
        let save_pkts = packets_for(&save_out, 1);
        let (_, save_html) = decode_npc_html(save_pkts.iter().find(|p| p[0] == 0x0f).unwrap());
        assert!(save_html.contains("Location saved."));
        assert!(save_html.contains("Location 83400, 147943, -3404"));
        let saved = runtime.store.lock().unwrap().fetch_saved_locations(p1).unwrap();
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].name, "Location 83400, 147943, -3404");

        // `.admin` then `change-class <id>` with no trailing class name must still
        // complete and fall back to "new profession" instead of panicking.
        let mut adm_out = Vec::new();
        runtime.on_speak(&mut state, 1, CHAT_ALL, ".admin".to_string(), None, &mut adm_out);
        let mut cc_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "change-class 1", &mut cc_out);
        let cc_pkts = packets_for(&cc_out, 1);
        assert!(cc_pkts.iter().any(|p| p[0] == 0x04));
        assert!(cc_pkts.iter().any(|p| p[0] == 0x0e));
        let (_, cc_html) = decode_npc_html(cc_pkts.iter().find(|p| p[0] == 0x0f).unwrap());
        assert!(cc_html.contains("new profession"));
        assert_eq!(
            runtime.store.lock().unwrap().character_by_id(p1).unwrap().class_id,
            1
        );

        // Malformed/truncated bypass commands must be rejected silently or with
        // ActionFailed; none may panic while holding the world state lock.
        for link in [
            "change-class",
            "change-class menu",
            "admin-saved-locations",
            "admin-saved-locations page -1",
            "admin-saved-locations go",
            "admin-set-level",
            "admin-set-level NaN",
            "admin-give-adena",
            "admin-give-adena somebody",
            "admin-teleport",
            "admin-teleport 1 2",
            "admin-shop",
            "admin-shop unknown-category",
            "admin-full-buff extra-arg",
        ] {
            let mut out = Vec::new();
            runtime.on_html_link(&mut state, 1, link, &mut out);
        }
        // Truncated negative controls still produce ActionFailed where required.
        let mut bad = Vec::new();
        runtime.on_html_link(&mut state, 1, "admin-teleport 1 2", &mut bad);
        assert!(packets_for(&bad, 1).iter().any(|p| p[0] == 0x25));
        let mut bad_lvl = Vec::new();
        runtime.on_html_link(&mut state, 1, "admin-set-level NaN", &mut bad_lvl);
        assert!(packets_for(&bad_lvl, 1).iter().any(|p| p[0] == 0x25));
    }

    #[test]
    fn admin_full_buff_profiles_apply_and_restore_persisted_effects() {
        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();

        let profile_sets: &[(&str, &[i32])] = &[
            ("tank", &[4, 5, 6, 19, 20, 32, 33]),
            ("dagger", &[7, 8, 23, 35, 36]),
            ("archer", &[9, 22, 24, 37]),
            ("summoner", &[14, 28, 41]),
            ("mage", &[10, 11, 12, 13, 25, 26, 27, 38, 39, 40]),
            ("support", &[15, 16, 17, 29, 30, 42, 43, 49, 50, 51, 52]),
        ];
        let buffs = admin_buff_config();
        for &(profile, ids) in profile_sets {
            for &class_id in ids {
                assert_eq!(buffs.profile_for_class(class_id).0, profile);
            }
        }
        assert_eq!(buffs.profile_for_class(0).0, "melee");
        assert_eq!(buffs.profile_for_class(57).0, "melee");

        let cases: &[(i32, &str, usize)] = &[
            (0, "melee", buffs.profiles["melee"].len()),
            (5, "tank", buffs.profiles["tank"].len()),
            (8, "dagger", buffs.profiles["dagger"].len()),
            (9, "archer", buffs.profiles["archer"].len()),
            (12, "mage", buffs.profiles["mage"].len()),
            (14, "summoner", buffs.profiles["mage"].len()),
            (16, "support", buffs.profiles["support"].len()),
        ];
        for (idx, &(class_id, profile, expected)) in cases.iter().enumerate() {
            let conn = idx as u64 + 1;
            let account = format!("headless_{conn}");
            let name = format!("AdmProf{idx}");
            let char_id = spawn_player(
                &runtime,
                &mut state,
                conn,
                &account,
                &name,
                class_id,
                76,
                83400 + (idx as i32) * 10,
                147943,
                -3404,
            );
            let mut out = Vec::new();
            runtime.on_html_link(&mut state, conn, "admin-full-buff", &mut out);
            let pkts = packets_for(&out, conn);
            let speak = pkts
                .iter()
                .find(|p| p[0] == 0x4a)
                .map(|p| {
                    let mut r = PacketReader::new(p);
                    let _ = r.read_d().unwrap();
                    let _ = r.read_d().unwrap();
                    let _ = r.read_s().unwrap();
                    r.read_s().unwrap()
                })
                .expect("full buff Speak");
            assert_eq!(
                speak,
                format!("Admin: {profile} full buff applied ({expected} effects, 20 minutes).")
            );
            let abn = pkts.iter().find(|p| p[0] == 0x7f).expect("AbnormalStatusUpdate");
            let mut ar = PacketReader::new(abn);
            assert_eq!(ar.read_h().unwrap() as usize, expected);
            assert_eq!(state.sessions[&conn].effects.len(), expected);
            let persisted = runtime.store.lock().unwrap().fetch_character_effects(char_id);
            assert!(persisted.starts_with('[') && persisted.len() > 2);
            let mut seq = 0u64;
            let now_ms = state.wall_clock.now_ms();
            let restored = super::super::effects::restore_effects_from_json(
                &persisted,
                now_ms,
                &mut seq,
            );
            assert_eq!(restored.len(), expected, "profile {profile} restore");
        }
    }

    #[test]
    fn admin_change_class_preserves_full_buff_across_all_profiles() {
        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let cases: &[(i32, i32, &str, bool)] = &[
            (2, 88, "Duelist", false),
            (5, 90, "Phoenix Knight", false),
            (8, 93, "Adventurer", false),
            (9, 92, "Sagittarius", false),
            (12, 94, "Archmage", true),
            (14, 96, "Arcana Lord", true),
            (16, 97, "Cardinal", true),
        ];
        for (idx, &(from_class, to_class, target_name, caster)) in cases.iter().enumerate() {
            let conn = idx as u64 + 1;
            let account = format!("headless_{conn}");
            let char_name = format!("AdmAll{idx}");
            let ch_id = spawn_player(
                &runtime,
                &mut state,
                conn,
                &account,
                &char_name,
                from_class,
                76,
                83400 + (idx as i32) * 10,
                147943,
                -3404,
            );

            let mut admin_out = Vec::new();
            runtime.on_speak(&mut state, conn, CHAT_ALL, ".admin".to_string(), None, &mut admin_out);
            assert!(state.sessions[&conn].active_admin_panel);

            let mut buff_out = Vec::new();
            runtime.on_html_link(&mut state, conn, "admin-full-buff", &mut buff_out);
            let buff_pkts = packets_for(&buff_out, conn);
            let pre_ui = parse_user_info_probe(
                buff_pkts
                    .iter()
                    .find(|p| p[0] == 0x04)
                    .expect("pre-change buffed UserInfo"),
            );
            let db_effects_before = runtime.store.lock().unwrap().fetch_character_effects(ch_id);
            assert!(db_effects_before.starts_with('[') && db_effects_before.len() > 2);

            let mut cc_out = Vec::new();
            runtime.on_html_link(
                &mut state,
                conn,
                &format!("change-class {to_class} {target_name}"),
                &mut cc_out,
            );
            let cc_pkts = packets_for(&cc_out, conn);
            let cc_ui = parse_user_info_probe(
                cc_pkts
                    .iter()
                    .find(|p| p[0] == 0x04)
                    .expect("change-class UserInfo"),
            );
            let (_, cc_su) = parse_status_update_probe(
                cc_pkts
                    .iter()
                    .find(|p| p[0] == 0x0e)
                    .expect("change-class StatusUpdate"),
            );
            assert_eq!(cc_ui.class_id, to_class, "profile {idx} target class");
            assert_eq!(cc_ui.max_hp, pre_ui.max_hp, "profile {idx} maxHp changed across upgrade");
            assert_eq!(cc_ui.hp, cc_ui.max_hp, "profile {idx} fillup HP");
            assert_eq!(cc_ui.mp, cc_ui.max_mp, "profile {idx} fillup MP");
            assert_su_matches_ui(&cc_su, 0x0a, cc_ui.max_hp, &format!("profile {idx} maxHp"));
            assert_su_matches_ui(&cc_su, 0x09, cc_ui.hp, &format!("profile {idx} hp"));
            assert_su_matches_ui(&cc_su, 0x11, cc_ui.p_atk, &format!("profile {idx} pAtk"));
            assert_su_matches_ui(&cc_su, 0x12, cc_ui.atk_spd, &format!("profile {idx} atkSpd"));
            assert_su_matches_ui(&cc_su, 0x13, cc_ui.p_def, &format!("profile {idx} pDef"));
            assert_su_matches_ui(&cc_su, 0x17, cc_ui.m_atk, &format!("profile {idx} mAtk"));
            assert_su_matches_ui(&cc_su, 0x18, cc_ui.cast_spd, &format!("profile {idx} castSpd"));
            assert_su_matches_ui(&cc_su, 0x19, cc_ui.m_def, &format!("profile {idx} mDef"));

            let base_cc = unbuffed_user_info_probe(&runtime, ch_id, 0);
            assert!(cc_ui.max_hp > base_cc.max_hp, "profile {idx} lost buffed maxHp");
            assert!(cc_ui.p_def > base_cc.p_def, "profile {idx} lost buffed pDef");
            if caster {
                assert!(cc_ui.m_atk > base_cc.m_atk, "profile {idx} lost buffed mAtk");
                assert!(cc_ui.cast_spd > base_cc.cast_spd, "profile {idx} lost buffed castSpd");
            } else {
                assert!(cc_ui.p_atk > base_cc.p_atk, "profile {idx} lost buffed pAtk");
                assert!(cc_ui.atk_spd > base_cc.atk_spd, "profile {idx} lost buffed atkSpd");
            }
            {
                let st = runtime.store.lock().unwrap();
                assert_eq!(st.character_by_id(ch_id).unwrap().class_id, to_class);
                assert_eq!(st.fetch_character_effects(ch_id), db_effects_before);
            }
        }
    }

    #[test]
    fn live_admin_full_buff_change_class_and_restart_keep_effects_consistent() {
        use super::super::tests::{send_auth_login, send_char_selected, send_enter_world, send_logout, send_protocol_version, RawClient, TempDirGuard};

        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load real data dir"));
        let temp = TempDirGuard::new("admin_tcp_effects");
        let (mut store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));
        let store = Arc::new(Mutex::new(store));
        let opts = live_admin_opts();
        let admissions = SessionAdmissionBook::new();

        let mut server = GameServer::start(
            opts.clone(),
            Arc::clone(&world_data),
            Arc::clone(&store),
            admissions.clone(),
        )
        .unwrap();
        let port = server.local_port();

        let mut c1 = RawClient::connect(port, [0u8; 8]);
        live_enter_world(&mut c1);

        live_send_speak(&mut c1, ".admin");
        let (_, main_html) = decode_npc_html(&live_recv_until(&mut c1, 0x0f));
        assert!(main_html.contains("L2Solo Admin - Main"));
        let _ = live_recv_until(&mut c1, 0x25);

        live_send_bypass(&mut c1, "admin-set-level 20");
        let lvl_pkts = live_recv_through(&mut c1, 0x4a);
        assert!(lvl_pkts.iter().any(|p| p[0] == 0x04));
        assert!(lvl_pkts.iter().any(|p| p[0] == 0x0e));
        assert!(lvl_pkts.iter().any(|p| p[0] == 0x58));

        live_send_bypass(&mut c1, "admin-full-buff");
        let buff_pkts = live_recv_through(&mut c1, 0x4a);
        let buff_ui = parse_user_info_probe(
            buff_pkts
                .iter()
                .find(|p| p[0] == 0x04)
                .expect("full-buff UserInfo"),
        );
        let buff_abn = parse_abnormal_count(
            buff_pkts
                .iter()
                .find(|p| p[0] == 0x7f)
                .expect("full-buff AbnormalStatusUpdate"),
        );
        assert_eq!(buff_abn, admin_buff_config().profiles["melee"].len());
        assert!(buff_ui.max_hp > 0);
        let char_id = store.lock().unwrap().character_by_name("WireBtn1").unwrap().id;
        let persisted_before = store.lock().unwrap().fetch_character_effects(char_id);
        assert!(persisted_before.starts_with('[') && persisted_before.len() > 2);
        let db_effects_before = persisted_before.clone();

        live_send_bypass(&mut c1, "change-class 1 Warrior");
        let cc_pkts = live_recv_through(&mut c1, 0x25);
        let cc_ui = parse_user_info_probe(
            cc_pkts
                .iter()
                .find(|p| p[0] == 0x04)
                .expect("change-class UserInfo"),
        );
        let (_, cc_su) = parse_status_update_probe(
            cc_pkts
                .iter()
                .find(|p| p[0] == 0x0e)
                .expect("change-class StatusUpdate"),
        );
        assert_eq!(cc_ui.class_id, 1);
        assert_eq!(cc_ui.abnormal_mask, buff_ui.abnormal_mask);
        assert_eq!(cc_ui.hp, cc_ui.max_hp, "live change-class must fill effective HP");
        assert_eq!(cc_ui.mp, cc_ui.max_mp, "live change-class must fill effective MP");
        assert_su_matches_ui(&cc_su, 0x0a, cc_ui.max_hp, "live change-class maxHp");
        assert_su_matches_ui(&cc_su, 0x09, cc_ui.hp, "live change-class hp");
        assert_su_matches_ui(&cc_su, 0x0c, cc_ui.max_mp, "live change-class maxMp");
        assert_su_matches_ui(&cc_su, 0x0b, cc_ui.mp, "live change-class mp");
        assert_su_matches_ui(&cc_su, 0x11, cc_ui.p_atk, "live change-class pAtk");
        assert_su_matches_ui(&cc_su, 0x12, cc_ui.atk_spd, "live change-class atkSpd");
        assert_su_matches_ui(&cc_su, 0x13, cc_ui.p_def, "live change-class pDef");
        let base_cc = {
            let ch = store.lock().unwrap().character_by_id(char_id).unwrap();
            let (pkt, _) = build_user_info_and_view_with_stats(&ch, &world_data, 0, true);
            parse_user_info_probe(&pkt)
        };
        assert!(cc_ui.max_hp > base_cc.max_hp, "live change-class UserInfo lost buffed maxHp: {} vs {}", cc_ui.max_hp, base_cc.max_hp);
        assert!(cc_ui.p_atk > base_cc.p_atk, "live change-class UserInfo lost buffed pAtk");
        assert!(cc_ui.p_def > base_cc.p_def, "live change-class UserInfo lost buffed pDef");
        assert!(cc_ui.atk_spd > base_cc.atk_spd, "live change-class UserInfo lost buffed atkSpd");
        {
            let st = store.lock().unwrap();
            let db_ch = st.character_by_id(char_id).unwrap();
            assert_eq!(db_ch.class_id, 1);
            assert!((db_ch.max_hp - f64::from(cc_ui.max_hp)).abs() <= 1.0);
            assert_eq!(st.fetch_character_effects(char_id), db_effects_before);
        }

        send_logout(&mut c1);
        let _ = live_recv_until(&mut c1, 0x7e);
        drop(c1);

        // Simulate a clean server restart against the same SQLite database.
        server.close();
        drop(server);
        let mut server2 = GameServer::start(
            opts,
            Arc::clone(&world_data),
            Arc::clone(&store),
            admissions,
        )
        .unwrap();
        let port2 = server2.local_port();
        let mut c2 = RawClient::connect(port2, [0u8; 8]);
        send_protocol_version(&mut c2, 656);
        assert_eq!(c2.recv_packet()[0], 0x00);
        send_auth_login(&mut c2, "headless_1", 0, 0);
        assert_eq!(c2.recv_packet()[0], 0x13);
        send_char_selected(&mut c2, 0);
        assert_eq!(c2.recv_packet()[0], 0x15);
        send_enter_world(&mut c2);
        let _ = live_recv_until(&mut c2, 0x04); // pre-calc template UserInfo
        let rel_ui_pkt = live_recv_until(&mut c2, 0x04); // computed UserInfo with restored effects
        let rel_ui = parse_user_info_probe(&rel_ui_pkt);
        let rel_abn = parse_abnormal_count(&live_recv_until(&mut c2, 0x7f));
        assert_eq!(rel_ui.class_id, 1);
        assert_eq!(rel_ui.max_hp, cc_ui.max_hp, "relogin after restart lost buffed maxHp");
        assert_eq!(rel_ui.p_atk, cc_ui.p_atk);
        assert_eq!(rel_ui.p_def, cc_ui.p_def);
        assert_eq!(rel_ui.atk_spd, cc_ui.atk_spd);
        assert_eq!(rel_abn, admin_buff_config().profiles["melee"].len());
        {
            let st = store.lock().unwrap();
            let db_ch = st.character_by_id(char_id).unwrap();
            assert!((db_ch.max_hp - f64::from(rel_ui.max_hp)).abs() <= 1.0);
            // Logout re-serializes effects from relative session expiry, so the
            // absolute `expiresAt` milliseconds can drift slightly; assert the
            // restored effect set rather than byte equality.
            let persisted_after = st.fetch_character_effects(char_id);
            assert!(persisted_after.starts_with('[') && persisted_after.len() > 2);
            let mut seq = 0u64;
            let restored =
                super::super::effects::restore_effects_from_json(&persisted_after, 0, &mut seq);
            assert_eq!(restored.len(), admin_buff_config().profiles["melee"].len());
        }

        send_logout(&mut c2);
        let _ = live_recv_until(&mut c2, 0x7e);
        server2.close();
    }

    #[test]
    fn live_admin_panel_buttons_matrix_responds() {
        use super::super::tests::{RawClient, TempDirGuard};

        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load real data dir"));
        let temp = TempDirGuard::new("admin_tcp_buttons");
        let (mut store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));
        let store = Arc::new(Mutex::new(store));
        let admissions = SessionAdmissionBook::new();
        let mut server = GameServer::start(
            live_admin_opts(),
            Arc::clone(&world_data),
            Arc::clone(&store),
            admissions,
        )
        .unwrap();
        let port = server.local_port();
        let mut c1 = RawClient::connect(port, [0u8; 8]);
        live_enter_world(&mut c1);

        // .admin panel
        live_send_speak(&mut c1, ".admin");
        let (_, main_html) = decode_npc_html(&live_recv_until(&mut c1, 0x0f));
        assert!(main_html.contains("L2Solo Admin - Main"));
        let _ = live_recv_until(&mut c1, 0x25);

        // Users
        live_send_bypass(&mut c1, "html Admin/users");
        let (_, users_html) = decode_npc_html(&live_recv_until(&mut c1, 0x0f));
        assert!(users_html.contains("L2Solo Admin - Users"));
        let _ = live_recv_until(&mut c1, 0x25);

        // Teleport directory + a city page
        live_send_bypass(&mut c1, "html Admin/teleport");
        let (_, tp_dir_html) = decode_npc_html(&live_recv_until(&mut c1, 0x0f));
        assert!(tp_dir_html.contains("L2Solo Admin - Teleports"));
        let _ = live_recv_until(&mut c1, 0x25);
        live_send_bypass(&mut c1, "html Admin/teleport-giran");
        let (_, giran_html) = decode_npc_html(&live_recv_until(&mut c1, 0x0f));
        assert!(giran_html.contains("Giran"));
        let _ = live_recv_until(&mut c1, 0x25);

        // Teleport coordinates
        live_send_bypass(&mut c1, "admin-teleport 83400 147943 -3406");
        let tp_pkt = live_recv_until(&mut c1, 0x28);
        let mut tr = PacketReader::new(&tp_pkt);
        let _actor = tr.read_d().unwrap();
        assert_eq!(tr.read_d().unwrap(), 83400);
        assert_eq!(tr.read_d().unwrap(), 147943);
        assert_eq!(tr.read_d().unwrap(), -3406);
        c1.send_packet(l2_c4_protocol::wire::PacketWriter::new(0x30).finish(true));
        let _ = live_recv_until(&mut c1, 0x04);

        // Surprise me (random teleport)
        live_send_bypass(&mut c1, "admin-teleport-random");
        let rnd_pkt = live_recv_until(&mut c1, 0x28);
        let mut rr = PacketReader::new(&rnd_pkt);
        let _actor = rr.read_d().unwrap();
        let rnd_x = rr.read_d().unwrap();
        let rnd_y = rr.read_d().unwrap();
        let rnd_z = rr.read_d().unwrap();
        assert!(
            (rnd_x, rnd_y, rnd_z) != (83400, 147943, -3406),
            "admin-teleport-random must move the player"
        );
        c1.send_packet(l2_c4_protocol::wire::PacketWriter::new(0x30).finish(true));
        let _ = live_recv_until(&mut c1, 0x04);

        // Saved Locations: open, save at a known spot, teleport away, go back, delete.
        live_send_bypass(&mut c1, "admin-teleport 15670 142983 -2705");
        let _ = live_recv_until(&mut c1, 0x28);
        c1.send_packet(l2_c4_protocol::wire::PacketWriter::new(0x30).finish(true));
        let _ = live_recv_until(&mut c1, 0x04);
        live_send_bypass(&mut c1, "admin-saved-locations");
        let (_, saved_page) = decode_npc_html(&live_recv_until(&mut c1, 0x0f));
        assert!(saved_page.contains("My Saved Locations"));
        let _ = live_recv_until(&mut c1, 0x25);
        live_send_bypass(&mut c1, "admin-saved-locations save LiveSpot");
        let (_, saved_html) = decode_npc_html(&live_recv_until(&mut c1, 0x0f));
        assert!(saved_html.contains("Location saved."));
        assert!(saved_html.contains("LiveSpot"));
        let _ = live_recv_until(&mut c1, 0x25);
        let char_id = store.lock().unwrap().character_by_name("WireBtn1").unwrap().id;
        let loc_id = store.lock().unwrap().fetch_saved_locations(char_id).unwrap()[0].id;
        live_send_bypass(&mut c1, "admin-teleport 83400 147943 -3406");
        let _ = live_recv_until(&mut c1, 0x28);
        c1.send_packet(l2_c4_protocol::wire::PacketWriter::new(0x30).finish(true));
        let _ = live_recv_until(&mut c1, 0x04);
        live_send_bypass(&mut c1, &format!("admin-saved-locations go {loc_id} 0"));
        let go_pkt = live_recv_until(&mut c1, 0x28);
        let mut gr = PacketReader::new(&go_pkt);
        let _actor = gr.read_d().unwrap();
        assert_eq!(gr.read_d().unwrap(), 15670);
        assert_eq!(gr.read_d().unwrap(), 142983);
        assert_eq!(gr.read_d().unwrap(), -2705);
        c1.send_packet(l2_c4_protocol::wire::PacketWriter::new(0x30).finish(true));
        let _ = live_recv_until(&mut c1, 0x04);
        live_send_bypass(&mut c1, &format!("admin-saved-locations delete {loc_id} 0"));
        let (_, del_html) = decode_npc_html(&live_recv_until(&mut c1, 0x0f));
        assert!(del_html.contains("Location deleted."));
        let _ = live_recv_until(&mut c1, 0x25);
        assert!(store.lock().unwrap().fetch_saved_locations(char_id).unwrap().is_empty());

        // Pets page and pet-food shop list
        live_send_bypass(&mut c1, "html Admin/pets");
        let (_, pets_html) = decode_npc_html(&live_recv_until(&mut c1, 0x0f));
        assert!(pets_html.contains("L2Solo Admin - Pets"));
        let _ = live_recv_until(&mut c1, 0x25);
        live_send_bypass(&mut c1, "admin-shop pet-food");
        let pet_list = parse_purchase_list_probe(&live_recv_until(&mut c1, 0x11));
        assert!(pet_list.count > 0, "pet-food shop must list items");

        // Equipment Shop page + category + free purchase
        live_send_bypass(&mut c1, "html Admin/shop");
        let (_, shop_html) = decode_npc_html(&live_recv_until(&mut c1, 0x0f));
        assert!(shop_html.contains("L2Solo Admin - Shop"));
        let _ = live_recv_until(&mut c1, 0x25);
        live_send_bypass(&mut c1, "admin-shop supply-soulshots");
        let ss_list = parse_purchase_list_probe(&live_recv_until(&mut c1, 0x11));
        assert!(ss_list.count > 0);
        let ss_before = {
            let st = store.lock().unwrap();
            let ch = st.character_by_name("WireBtn1").unwrap();
            ch.items
                .iter()
                .find(|i| i.self_id == 1835)
                .map_or(0, |i| i.amount)
        };
        // `Purchase` enforces an exact 9 + count*8 byte length, so build the raw
        // body instead of using `PacketWriter::finish` (which pads to 4 bytes).
        let mut buy = Vec::with_capacity(17);
        buy.push(0x1f);
        buy.extend_from_slice(&ss_list.list_id.to_le_bytes());
        buy.extend_from_slice(&1i32.to_le_bytes());
        buy.extend_from_slice(&1835i32.to_le_bytes());
        buy.extend_from_slice(&10i32.to_le_bytes());
        c1.send_packet(buy);
        let first = c1.recv_packet();
        assert_eq!(first[0], 0x04, "purchase should send UserInfo first (0x25 = rejected)");
        let _ = live_recv_until(&mut c1, 0x1b); // ItemsList
        {
            let st = store.lock().unwrap();
            let ch = st.character_by_name("WireBtn1").unwrap();
            assert!(
                ch.items
                    .iter()
                    .any(|i| i.self_id == 1835 && i.amount == ss_before + 10),
                "items after admin purchase: {:?}",
                ch.items
            );
        }
        live_send_bypass(&mut c1, "admin-shop does-not-exist");
        let _ = live_recv_until(&mut c1, 0x25);

        // Set Level
        live_send_bypass(&mut c1, "admin-set-level 20");
        let level_pkts = live_recv_through(&mut c1, 0x4a);
        assert!(level_pkts.iter().any(|p| p[0] == 0x04));
        assert!(level_pkts.iter().any(|p| p[0] == 0x0e));
        assert_eq!(store.lock().unwrap().character_by_name("WireBtn1").unwrap().level, 20);

        // Change Profession menu + class transfer
        live_send_bypass(&mut c1, "html 7070");
        let (_, profession_html) = decode_npc_html(&live_recv_until(&mut c1, 0x0f));
        assert!(profession_html.contains("High Priest Sylvain"));
        let _ = live_recv_until(&mut c1, 0x25);
        live_send_bypass(&mut c1, "change-class menu human");
        let (_, race_html) = decode_npc_html(&live_recv_until(&mut c1, 0x0f));
        assert!(race_html.contains("Human Class Transfer"));
        let _ = live_recv_until(&mut c1, 0x25);
        live_send_bypass(&mut c1, "change-class 1 Warrior");
        let cc_pkts = live_recv_through(&mut c1, 0x25);
        assert!(cc_pkts.iter().any(|p| p[0] == 0x04));
        assert!(cc_pkts.iter().any(|p| p[0] == 0x0e));
        assert!(cc_pkts.iter().any(|p| p[0] == 0xfe));
        let (_, cc_html) = decode_npc_html(cc_pkts.iter().find(|p| p[0] == 0x0f).unwrap());
        assert!(cc_html.contains("Warrior"));
        assert_eq!(store.lock().unwrap().character_by_name("WireBtn1").unwrap().class_id, 1);

        // Give Adena
        live_send_bypass(&mut c1, "admin-give-adena WireBtn1 2500");
        let give_pkts = live_recv_through(&mut c1, 0x4a);
        assert!(give_pkts.iter().any(|p| p[0] == 0x04));
        assert!(give_pkts.iter().any(|p| p[0] == 0x1b));
        {
            let st = store.lock().unwrap();
            let ch = st.character_by_name("WireBtn1").unwrap();
            assert_eq!(total_adena_of(&ch.items).0, 2500);
        }

        // Full Buff
        live_send_bypass(&mut c1, "admin-full-buff");
        let buff_pkts = live_recv_through(&mut c1, 0x4a);
        let abn = parse_abnormal_count(
            buff_pkts.iter().find(|p| p[0] == 0x7f).expect("full-buff AbnormalStatusUpdate"),
        );
        assert_eq!(abn, admin_buff_config().profiles["melee"].len());
        let persisted = store.lock().unwrap().fetch_character_effects(char_id);
        assert!(persisted.starts_with('[') && persisted.len() > 2);

        super::super::tests::send_logout(&mut c1);
        let _ = live_recv_until(&mut c1, 0x7e);
        server.close();
    }

    #[test]
    fn admin_set_level_clamps_to_configured_effective_level_cap() {
        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        state.sim.config.general.max_level = 60;
        state.sim.config.progression.content_cap = Some(40);
        let p1 = spawn_player(
            &runtime,
            &mut state,
            1,
            "headless_1",
            "AdmCap1",
            0,
            1,
            100,
            100,
            0,
        );

        let mut out = Vec::new();
        runtime.on_html_link(&mut state, 1, "admin-set-level 76", &mut out);
        let pkts = packets_for(&out, 1);
        let ui = parse_user_info_probe(pkts.iter().find(|p| p[0] == 0x04).unwrap());
        assert_eq!(ui.level, 40, "admin-set-level must clamp to contentCap");
        let su = pkts.iter().find(|p| p[0] == 0x0e).unwrap();
        let (_, attrs) = parse_status_update_probe(su);
        assert_eq!(attrs.get(&0x01).copied(), Some(40));
        assert_eq!(
            runtime.store.lock().unwrap().character_by_id(p1).unwrap().level,
            40
        );

        // Without a contentCap the clamp is General.maxLevel.
        state.sim.config.progression.content_cap = None;
        let mut out = Vec::new();
        runtime.on_html_link(&mut state, 1, "admin-set-level 76", &mut out);
        let ui = parse_user_info_probe(
            packets_for(&out, 1)
                .iter()
                .find(|p| p[0] == 0x04)
                .unwrap(),
        );
        assert_eq!(ui.level, 60, "no contentCap clamps to General.maxLevel");

        // A request above the effective cap is clamped, never rejected.
        let mut out = Vec::new();
        runtime.on_html_link(&mut state, 1, "admin-set-level 999", &mut out);
        let ui = parse_user_info_probe(
            packets_for(&out, 1)
                .iter()
                .find(|p| p[0] == 0x04)
                .unwrap(),
        );
        assert_eq!(ui.level, 60);
    }

    #[test]
    fn expertise_penalty_flag_updates_on_equip_and_unequip() {
        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let char_id = spawn_player(
            &runtime,
            &mut state,
            1,
            "headless_1",
            "AdmGrade1",
            10,
            1,
            100,
            100,
            0,
        );
        assert_eq!(state.sessions[&1].expertise_penalty, 0);

        // Add a D-grade Bastard Sword and equip it: no Expertise is learned at
        // level 1, so the grade penalty starts and EtcStatusUpdate reports it.
        let sword_id = {
            let mut st = runtime.store.lock().unwrap();
            let added = st
                .add_item(
                    char_id,
                    AddItemSpec {
                        self_id: 69,
                        name: "Bastard Sword".to_string(),
                        amount: 1,
                        enchant: 0,
                        slot: 0,
                        stackable: false,
                    },
                )
                .unwrap();
            added[0].id
        };
        let mut out = Vec::new();
        runtime.on_use_item(&mut state, 1, sword_id as i32, &mut out);
        let pkts = packets_for(&out, 1);
        let etc = pkts
            .iter()
            .find(|p| p[0] == 0xf3)
            .expect("equipping above-Expertise gear must send EtcStatusUpdate");
        assert_eq!(parse_etc_expertise_penalty(etc), 1);
        assert_eq!(state.sessions[&1].expertise_penalty, 1);
        // The penalized UserInfo is still sent after the status update.
        assert!(pkts.iter().any(|p| p[0] == 0x04));

        // Unequipping the sword clears the penalty and reports the change.
        let mut out = Vec::new();
        runtime.on_use_item(&mut state, 1, sword_id as i32, &mut out);
        let pkts = packets_for(&out, 1);
        let etc = pkts
            .iter()
            .find(|p| p[0] == 0xf3)
            .expect("clearing the grade penalty must send EtcStatusUpdate");
        assert_eq!(parse_etc_expertise_penalty(etc), 0);
        assert_eq!(state.sessions[&1].expertise_penalty, 0);

        // Negative control: equipping a no-grade Dagger keeps the flag at 0 and
        // sends no EtcStatusUpdate.
        let dagger_id = {
            let mut st = runtime.store.lock().unwrap();
            let added = st
                .add_item(
                    char_id,
                    AddItemSpec {
                        self_id: 10,
                        name: "Dagger".to_string(),
                        amount: 1,
                        enchant: 0,
                        slot: 0,
                        stackable: false,
                    },
                )
                .unwrap();
            added[0].id
        };
        let mut out = Vec::new();
        runtime.on_use_item(&mut state, 1, dagger_id as i32, &mut out);
        let pkts = packets_for(&out, 1);
        assert!(!pkts.iter().any(|p| p[0] == 0xf3));
        assert_eq!(state.sessions[&1].expertise_penalty, 0);
    }

    #[test]
    fn expertise_penalty_flag_is_reported_at_login_and_cleared_by_profession_change() {
        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let char_id = {
            let mut st = runtime.store.lock().unwrap();
            st.ensure_account("headless_1", "test").unwrap();
            st.create_character(NewCharacterSpec {
                username: "headless_1".to_string(),
                name: "AdmGrade2".to_string(),
                class_id: 10,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 1,
                hp: 100.0,
                max_hp: 100.0,
                mp: 50.0,
                max_mp: 50.0,
                cp: 40.0,
                max_cp: 40.0,
                loc_x: 100,
                loc_y: 100,
                loc_z: 0,
                starter_items: vec![NewItemSpec {
                    self_id: 69,
                    name: "Bastard Sword".to_string(),
                    amount: 1,
                    equipped: true,
                    slot: 7,
                    class1: 0,
                    class2: 0,
                }],
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            })
            .unwrap()
            .id
        };
        let mut session = ConnSession::new([0u8; 8]);
        session.phase = ConnPhase::Lobby;
        session.username = Some("headless_1".to_string());
        session.selected_char_id = Some(char_id);
        state.sessions.insert(1, session);

        let mut out = Vec::new();
        runtime.on_enter_world(&mut state, 1, &mut out);
        let pkts = packets_for(&out, 1);
        let login_etc = pkts
            .iter()
            .find(|p| p[0] == 0xf3)
            .expect("login EtcStatusUpdate");
        assert_eq!(
            parse_etc_expertise_penalty(login_etc),
            1,
            "login must report the active Expertise grade penalty"
        );
        assert_eq!(state.sessions[&1].expertise_penalty, 1);

        // Skipping auto-learn at level 20 keeps the D-grade penalty active on a
        // starter class; advancing to Cleric (15) learns Expertise (239) and clears it.
        let mut level_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "admin-set-level 20 nolearn", &mut level_out);
        assert_eq!(state.sessions[&1].expertise_penalty, 1);
        state.sessions.get_mut(&1).unwrap().active_admin_panel = true;
        let mut class_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "change-class 15 Cleric", &mut class_out);
        let class_pkts = packets_for(&class_out, 1);
        let class_etc = class_pkts
            .iter()
            .find(|p| p[0] == 0xf3)
            .expect("profession change clearing the penalty must send EtcStatusUpdate");
        assert_eq!(parse_etc_expertise_penalty(class_etc), 0);
        assert_eq!(state.sessions[&1].expertise_penalty, 0);
        let ch = runtime.store.lock().unwrap().character_by_id(char_id).unwrap();
        assert!(
            ch.passive_skills.iter().any(|&(self_id, _)| self_id == 239),
            "Cleric at level 20 must have learned Expertise (239)"
        );
    }

    #[test]
    fn starter_class_learns_expertise_d_at_level_20_and_clears_penalty() {
        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let char_id = {
            let mut st = runtime.store.lock().unwrap();
            st.ensure_account("headless_1", "test").unwrap();
            st.create_character(NewCharacterSpec {
                username: "headless_1".to_string(),
                name: "AdmGradeBase".to_string(),
                class_id: 10,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 1,
                hp: 100.0,
                max_hp: 100.0,
                mp: 50.0,
                max_mp: 50.0,
                cp: 40.0,
                max_cp: 40.0,
                loc_x: 100,
                loc_y: 100,
                loc_z: 0,
                starter_items: vec![NewItemSpec {
                    self_id: 69,
                    name: "Bastard Sword".to_string(),
                    amount: 1,
                    equipped: true,
                    slot: 7,
                    class1: 0,
                    class2: 0,
                }],
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            })
            .unwrap()
            .id
        };
        let mut session = ConnSession::new([0u8; 8]);
        session.phase = ConnPhase::Lobby;
        session.username = Some("headless_1".to_string());
        session.selected_char_id = Some(char_id);
        state.sessions.insert(1, session);

        let mut out = Vec::new();
        runtime.on_enter_world(&mut state, 1, &mut out);
        assert_eq!(state.sessions[&1].expertise_penalty, 1);

        // In canonical C4, base classes acquire Expertise D (239 lv1) at level 20.
        let mut lv19_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "admin-set-level 19", &mut lv19_out);
        assert_eq!(state.sessions[&1].expertise_penalty, 1, "level 19 must stay penalized");

        let mut lv20_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "admin-set-level 20", &mut lv20_out);
        assert_eq!(state.sessions[&1].expertise_penalty, 0, "level 20 must learn Expertise D");
        let ch = runtime.store.lock().unwrap().character_by_id(char_id).unwrap();
        assert!(
            ch.passive_skills.iter().any(|&(self_id, lv)| self_id == 239 && lv == 1),
            "Human Mystic at level 20 must know Expertise D (239 lv1)"
        );
    }

    #[test]
    fn progression_and_logout_persist_live_cp_exactly() {
        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let p1 = spawn_player(
            &runtime,
            &mut state,
            1,
            "headless_1",
            "AdmCp1",
            10,
            1,
            100,
            100,
            0,
        );

        // Admin progression fills vitals and persists the effective CP with the
        // other vitals (previously CP stayed at its pre-progression value).
        let mut out = Vec::new();
        runtime.on_html_link(&mut state, 1, "admin-set-level 20", &mut out);
        let pkts = packets_for(&out, 1);
        let ui = parse_user_info_probe(pkts.iter().find(|p| p[0] == 0x04).unwrap());
        let stored = runtime.store.lock().unwrap().character_by_id(p1).unwrap();
        assert!(ui.cp > 40, "CP should fill beyond the spawn value, got {}", ui.cp);
        assert!(
            (stored.cp - f64::from(ui.cp)).abs() <= 1.0,
            "stored CP {} vs UserInfo {} (wire truncation tolerance)",
            stored.cp,
            ui.cp
        );
        assert!(
            (stored.cp - f64::from(ui.max_cp)).abs() <= 1.0,
            "stored CP should equal the effective max CP"
        );

        // A live CP change is written by the logout/despawn save path.
        let snap = state.hot_world.get_entity(p1 as u32).unwrap();
        state
            .hot_world
            .set_vitals(
                p1 as u32,
                snap.hp,
                snap.max_hp,
                snap.mp,
                snap.max_mp,
                17.5,
                snap.max_cp,
            );
        let mut logout_out = Vec::new();
        runtime.on_logout(&mut state, 1, &mut logout_out);
        let stored = runtime.store.lock().unwrap().character_by_id(p1).unwrap();
        assert!(
            (stored.cp - 17.5).abs() < 1e-6,
            "logout must persist live CP, got {}",
            stored.cp
        );

        // Relogin restores that exact stored CP instead of the class base maximum.
        let mut session = ConnSession::new([0u8; 8]);
        session.phase = ConnPhase::Lobby;
        session.username = Some("headless_1".to_string());
        session.selected_char_id = Some(p1);
        state.sessions.insert(2, session);
        let mut login_out = Vec::new();
        runtime.on_enter_world(&mut state, 2, &mut login_out);
        let login_pkts = packets_for(&login_out, 2);
        let login_ui = parse_user_info_probe(
            login_pkts
                .iter()
                .rev()
                .find(|p| p[0] == 0x04)
                .unwrap(),
        );
        assert_eq!(login_ui.cp, 17, "stored CP 17.5 restores and truncates to 17");
        assert!(login_ui.max_cp > 17, "effective max CP is larger than restored CP");
        let snap = state.hot_world.get_entity(p1 as u32).unwrap();
        assert!((f64::from(snap.cp) - 17.5).abs() < 0.01);
    }

    #[test]
    fn admin_set_level_learning_expertise_clears_grade_penalty() {
        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let char_id = {
            let mut st = runtime.store.lock().unwrap();
            st.ensure_account("headless_1", "test").unwrap();
            st.create_character(NewCharacterSpec {
                username: "headless_1".to_string(),
                name: "AdmGrade3".to_string(),
                class_id: 15,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 1,
                hp: 100.0,
                max_hp: 100.0,
                mp: 50.0,
                max_mp: 50.0,
                cp: 40.0,
                max_cp: 40.0,
                loc_x: 100,
                loc_y: 100,
                loc_z: 0,
                starter_items: vec![NewItemSpec {
                    self_id: 69,
                    name: "Bastard Sword".to_string(),
                    amount: 1,
                    equipped: true,
                    slot: 7,
                    class1: 0,
                    class2: 0,
                }],
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            })
            .unwrap()
            .id
        };
        let mut session = ConnSession::new([0u8; 8]);
        session.phase = ConnPhase::Lobby;
        session.username = Some("headless_1".to_string());
        session.selected_char_id = Some(char_id);
        state.sessions.insert(1, session);
        let mut out = Vec::new();
        runtime.on_enter_world(&mut state, 1, &mut out);
        let login_etc = packets_for(&out, 1)
            .into_iter()
            .find(|p| p[0] == 0xf3)
            .expect("login EtcStatusUpdate");
        assert_eq!(parse_etc_expertise_penalty(&login_etc), 1);
        assert_eq!(state.sessions[&1].expertise_penalty, 1);

        // Cleric learns Expertise (239) at level 20: the shared progression refresh
        // must report the cleared grade penalty through EtcStatusUpdate.
        let mut level_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "admin-set-level 20", &mut level_out);
        let pkts = packets_for(&level_out, 1);
        let etc = pkts
            .iter()
            .find(|p| p[0] == 0xf3)
            .expect("learning Expertise via set-level must emit EtcStatusUpdate");
        assert_eq!(parse_etc_expertise_penalty(etc), 0);
        assert_eq!(state.sessions[&1].expertise_penalty, 0);
        let ch = runtime.store.lock().unwrap().character_by_id(char_id).unwrap();
        assert!(
            ch.passive_skills.iter().any(|&(self_id, _)| self_id == 239),
            "Cleric at level 20 must know Expertise (239)"
        );
    }

    #[test]
    fn login_clamps_stored_cp_above_effective_max_and_logout_persists_clamped() {
        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let char_id = {
            let mut st = runtime.store.lock().unwrap();
            st.ensure_account("headless_1", "test").unwrap();
            let ch = st
                .create_character(NewCharacterSpec {
                    username: "headless_1".to_string(),
                    name: "AdmCpClamp".to_string(),
                    class_id: 10,
                    race: 0,
                    sex: 0,
                    face: 0,
                    hair: 0,
                    hair_color: 0,
                    level: 1,
                    hp: 100.0,
                    max_hp: 100.0,
                    mp: 50.0,
                    max_mp: 50.0,
                    cp: 9999.0,
                    max_cp: 9999.0,
                    loc_x: 100,
                    loc_y: 100,
                    loc_z: 0,
                    starter_items: Vec::new(),
                    starter_skills: Vec::new(),
                    starter_shortcuts: Vec::new(),
                })
                .unwrap();
            // Legacy/JS-like over-cap CP stored in the row.
            st.record_vitals(ch.id, 100.0, 100.0, 50.0, 50.0, 9999.0, true)
                .unwrap();
            ch.id
        };
        let mut session = ConnSession::new([0u8; 8]);
        session.phase = ConnPhase::Lobby;
        session.username = Some("headless_1".to_string());
        session.selected_char_id = Some(char_id);
        state.sessions.insert(1, session);
        let mut out = Vec::new();
        runtime.on_enter_world(&mut state, 1, &mut out);
        let login_ui = parse_user_info_probe(
            packets_for(&out, 1)
                .iter()
                .rev()
                .find(|p| p[0] == 0x04)
                .unwrap(),
        );
        assert_eq!(
            login_ui.cp, login_ui.max_cp,
            "login must clamp over-cap stored CP to the effective max"
        );
        assert!(login_ui.cp > 0);
        let snap = state.hot_world.get_entity(char_id as u32).unwrap();
        assert!(
            snap.cp <= snap.max_cp + 1e-4,
            "hot-world CP must not exceed max CP on login"
        );
        // Logout persists the clamped live CP instead of the over-cap stored row.
        let mut logout_out = Vec::new();
        runtime.on_logout(&mut state, 1, &mut logout_out);
        let stored = runtime.store.lock().unwrap().character_by_id(char_id).unwrap();
        assert!(
            stored.cp <= f64::from(login_ui.max_cp) + 1.0,
            "logout must persist clamped CP, got {}",
            stored.cp
        );
    }

    #[test]
    fn login_restores_explicit_zero_cp() {
        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let char_id = {
            let mut st = runtime.store.lock().unwrap();
            st.ensure_account("headless_1", "test").unwrap();
            let ch = st
                .create_character(NewCharacterSpec {
                    username: "headless_1".to_string(),
                    name: "AdmZeroCp".to_string(),
                    class_id: 10,
                    race: 0,
                    sex: 0,
                    face: 0,
                    hair: 0,
                    hair_color: 0,
                    level: 1,
                    hp: 100.0,
                    max_hp: 100.0,
                    mp: 50.0,
                    max_mp: 50.0,
                    cp: 0.0,
                    max_cp: 0.0,
                    loc_x: 100,
                    loc_y: 100,
                    loc_z: 0,
                    starter_items: Vec::new(),
                    starter_skills: Vec::new(),
                    starter_shortcuts: Vec::new(),
                })
                .unwrap();
            let db_path = st.db_path().to_path_buf();
            drop(st);
            // Explicit stored CP 0 (distinct from a legacy NULL row).
            rusqlite::Connection::open(db_path)
                .unwrap()
                .execute(
                    "UPDATE characters SET cp = 0 WHERE id = ?1",
                    rusqlite::params![ch.id],
                )
                .unwrap();
            ch.id
        };
        let mut session = ConnSession::new([0u8; 8]);
        session.phase = ConnPhase::Lobby;
        session.username = Some("headless_1".to_string());
        session.selected_char_id = Some(char_id);
        state.sessions.insert(1, session);
        let mut out = Vec::new();
        runtime.on_enter_world(&mut state, 1, &mut out);
        let login_ui = parse_user_info_probe(
            packets_for(&out, 1)
                .iter()
                .rev()
                .find(|p| p[0] == 0x04)
                .unwrap(),
        );
        assert_eq!(login_ui.cp, 0, "explicit stored CP 0 must restore as 0 at login");
        assert!(login_ui.max_cp > 0, "effective max CP must stay positive");
        let snap = state.hot_world.get_entity(char_id as u32).unwrap();
        assert!(f64::from(snap.cp).abs() < 1e-6, "hot CP must be 0, got {}", snap.cp);
        let mut logout_out = Vec::new();
        runtime.on_logout(&mut state, 1, &mut logout_out);
        let stored = runtime.store.lock().unwrap().character_by_id(char_id).unwrap();
        assert!(stored.cp.abs() < 1e-6, "logout must keep explicit zero CP, got {}", stored.cp);
    }

    #[test]
    fn respawn_preserves_live_cp_and_persists_it() {
        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let p1 = spawn_player(
            &runtime,
            &mut state,
            1,
            "headless_1",
            "AdmRespawnCp",
            10,
            1,
            100,
            100,
            0,
        );
        let snap = state.hot_world.get_entity(p1 as u32).unwrap();
        let dead_flags = snap.flags & !l2_hot_world_core::FLAG_ALIVE;
        let _ = state.hot_world.set_flags(p1 as u32, dead_flags);
        let _ = state.hot_world.set_vitals(
            p1 as u32,
            0.0,
            snap.max_hp,
            snap.mp,
            snap.max_mp,
            17.5,
            snap.max_cp,
        );
        runtime
            .store
            .lock()
            .unwrap()
            .record_vitals(
                p1,
                0.0,
                f64::from(snap.max_hp),
                f64::from(snap.mp),
                f64::from(snap.max_mp),
                17.5,
                true,
            )
            .unwrap();
        let mut out = Vec::new();
        runtime.on_restart_point(&mut state, 1, 0, &mut out);
        let snap = state.hot_world.get_entity(p1 as u32).unwrap();
        assert!(
            (f64::from(snap.cp) - 17.5).abs() < 0.01,
            "respawn must preserve live CP, got {}",
            snap.cp
        );
        let su = packets_for(&out, 1)
            .into_iter()
            .find(|p| p[0] == 0x0e)
            .expect("respawn StatusUpdate");
        let (_, attrs) = parse_status_update_probe(&su);
        let cp_attr = attrs
            .get(&0x21)
            .copied()
            .expect("respawn StatusUpdate must report CP");
        assert!(
            (f64::from(cp_attr) - 17.5).abs() <= 1.0,
            "respawn CP attr {cp_attr} should match live CP 17.5"
        );
        let stored = runtime.store.lock().unwrap().character_by_id(p1).unwrap();
        assert!(
            (stored.cp - 17.5).abs() < 1e-6,
            "respawn must persist live CP, got {}",
            stored.cp
        );
    }

    #[test]
    fn first_profession_transfer_enforces_level_20_and_valid_target() {
        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let p1 = spawn_player(&runtime, &mut state, 1, "headless_1", "ProfHero", 0, 19, 83400, 147943, -3404);
        state.sessions.get_mut(&1).unwrap().active_admin_panel = true;

        // 1. Negative control: level 19 refused for first profession (Fighter 0 -> Warrior 1).
        let mut out = Vec::new();
        handle_bypass_change_class(&runtime, &mut state, 1, &["change-class", "1", "Warrior"], &mut out);
        assert_eq!(runtime.store.lock().unwrap().character_by_id(p1).unwrap().class_id, 0);

        // 2. Negative control: invalid target class refused at level 20 (Fighter 0 -> Elven Mystic 25).
        let mut lvl_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "admin-set-level 20", &mut lvl_out);
        out.clear();
        handle_bypass_change_class(&runtime, &mut state, 1, &["change-class", "25", "Elven Mystic"], &mut out);
        assert_eq!(runtime.store.lock().unwrap().character_by_id(p1).unwrap().class_id, 0);

        // 3. Positive control: valid Lv20 first profession (Fighter 0 -> Warrior 1) succeeds.
        out.clear();
        handle_bypass_change_class(&runtime, &mut state, 1, &["change-class", "1", "Warrior"], &mut out);
        assert_eq!(runtime.store.lock().unwrap().character_by_id(p1).unwrap().class_id, 1);
        assert!(packets_for(&out, 1).iter().any(|p| p[0] == 0x04), "UserInfo refreshed");
    }

    #[test]
    fn change_class_blocks_guild_master_without_auto_class_master_and_respects_auto_learn() {
        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        state.sim.config.general.auto_class_master = false;
        state.sim.config.general.auto_learn_skills = false;
        let p1 = spawn_player(&runtime, &mut state, 1, "headless_1", "CanonHero", 0, 20, 85_655, 146_471, -3_399);

        // Talk to Grand Master Hannavalt (7109) without admin panel.
        let gm_obj = super::super::teleport::tests::spawn_npc_in_world(
            &runtime.world_data,
            &mut state,
            7109,
            85_655,
            146_471,
            -3_399,
        );
        let (gx, gy, gz) = {
            let s = state.hot_world.get_entity(gm_obj).expect("7109 entity");
            (s.x, s.y, s.z)
        };
        let _ = state.hot_world.set_position(p1 as u32, gx, gy, gz);
        state.sessions.get_mut(&1).unwrap().active_npc_talk = Some(ActiveNpcTalk {
            self_id: 7109,
            object_id: gm_obj,
            name: "Hannavalt".to_string(),
            title: "Grand Master".to_string(),
        });

        // Menu viewing remains available at Guild/Grand Masters.
        let mut menu_out = Vec::new();
        handle_bypass_change_class(&runtime, &mut state, 1, &["change-class", "menu"], &mut menu_out);
        assert!(
            packets_for(&menu_out, 1).iter().any(|p| p[0] == 0x0f),
            "Grand Master 7109 should serve view-only change-class menu"
        );

        // Direct transfer at 7109 must be REFUSED when autoClassMaster=false.
        let mut gm_out = Vec::new();
        handle_bypass_change_class(&runtime, &mut state, 1, &["change-class", "1"], &mut gm_out);
        assert_eq!(
            runtime.store.lock().unwrap().character_by_id(p1).unwrap().class_id,
            0,
            "Grand Master 7109 must refuse questless change-class when autoClassMaster=false"
        );

        // At a Temple Priest with autoLearnSkills=false, transfer succeeds WITHOUT granting skills.
        let tp_id = TEMPLE_PRIEST_IDS[0];
        let tp_obj = super::super::teleport::tests::spawn_npc_in_world(
            &runtime.world_data,
            &mut state,
            tp_id,
            85_655,
            146_471,
            -3_399,
        );
        let (tx, ty, tz) = {
            let s = state.hot_world.get_entity(tp_obj).expect("temple priest entity");
            (s.x, s.y, s.z)
        };
        let _ = state.hot_world.set_position(p1 as u32, tx, ty, tz);
        state.sessions.get_mut(&1).unwrap().active_npc_talk = Some(ActiveNpcTalk {
            self_id: tp_id,
            object_id: tp_obj,
            name: "Priest".to_string(),
            title: String::new(),
        });
        let skills_before = runtime.store.lock().unwrap().skills_for_character(p1).len();
        let mut tp_out = Vec::new();
        handle_bypass_change_class(&runtime, &mut state, 1, &["change-class", "1"], &mut tp_out);
        assert_eq!(runtime.store.lock().unwrap().character_by_id(p1).unwrap().class_id, 1);
        let skills_after = runtime.store.lock().unwrap().skills_for_character(p1).len();
        assert_eq!(
            skills_after, skills_before,
            "Temple Priest transfer must not auto-grant skills when autoLearnSkills=false"
        );
    }

    #[test]
    fn grand_master_mark_gated_first_and_second_transfers_consume_items_atomically() {
        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        state.sim.config.general.auto_class_master = false;
        state.sim.config.general.auto_learn_skills = false;

        let gm_obj = super::super::teleport::tests::spawn_npc_in_world(
            &runtime.world_data,
            &mut state,
            7109,
            85_655,
            146_471,
            -3_399,
        );
        let (gx, gy, gz) = {
            let s = state.hot_world.get_entity(gm_obj).expect("7109 entity");
            (s.x, s.y, s.z)
        };

        // 1st-class Mystic: Elven Mystic (25) -> Elven Oracle (29) requires Leaf of Oracle (1235).
        let p1 = spawn_player(&runtime, &mut state, 1, "headless_gm1", "GmOracle", 25, 19, gx as i32, gy as i32, gz as i32);
        let _ = state.hot_world.set_position(p1 as u32, gx, gy, gz);
        state.sessions.get_mut(&1).unwrap().active_npc_talk = Some(ActiveNpcTalk {
            self_id: 7109,
            object_id: gm_obj,
            name: "Hannavalt".to_string(),
            title: "Grand Master".to_string(),
        });
        {
            let mut db = runtime.store.lock().unwrap();
            let w = runtime.world_data.item_wire.get(&1235).unwrap().clone();
            db.add_item(p1, AddItemSpec { self_id: 1235, name: w.name, amount: 1, enchant: 0, slot: w.slot as i32, stackable: w.stackable }).unwrap();
        }
        let mut out = Vec::new();
        // Lv19 negative control: refused and proof item retained.
        handle_bypass_change_class(&runtime, &mut state, 1, &["change-class", "29"], &mut out);
        {
            let ch = runtime.store.lock().unwrap().character_by_id(p1).unwrap();
            assert_eq!(ch.class_id, 25);
            assert!(ch.items.iter().any(|it| it.self_id == 1235 && it.amount == 1));
        }
        // Lv20 wrong branch (26 needs 1230): refused and 1235 retained.
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().level = 20;
        runtime.store.lock().unwrap().conn_execute_for_test(&format!("UPDATE characters SET level = 20 WHERE id = {p1}"));
        out.clear();
        handle_bypass_change_class(&runtime, &mut state, 1, &["change-class", "26"], &mut out);
        {
            let ch = runtime.store.lock().unwrap().character_by_id(p1).unwrap();
            assert_eq!(ch.class_id, 25);
            assert!(ch.items.iter().any(|it| it.self_id == 1235 && it.amount == 1));
        }
        // Lv20 positive control: promotes 25 -> 29 and consumes 1235.
        out.clear();
        handle_bypass_change_class(&runtime, &mut state, 1, &["change-class", "29"], &mut out);
        assert!(
            packets_for(&out, 1).iter().any(|pkt| pkt[0] == 0x1b),
            "GM 1st-class transfer must emit ItemList (0x1b) after consuming proof item"
        );
        {
            let ch = runtime.store.lock().unwrap().character_by_id(p1).unwrap();
            assert_eq!(ch.class_id, 29);
            assert!(!ch.items.iter().any(|it| it.self_id == 1235));
        }

        // 2nd-class Mystic: Cleric (15) -> Bishop (16) requires 2721, 2734, 2820.
        let p2 = spawn_player(&runtime, &mut state, 2, "headless_gm2", "GmBishop", 15, 40, gx as i32, gy as i32, gz as i32);
        let _ = state.hot_world.set_position(p2 as u32, gx, gy, gz);
        state.sessions.get_mut(&2).unwrap().active_npc_talk = Some(ActiveNpcTalk {
            self_id: 7109,
            object_id: gm_obj,
            name: "Hannavalt".to_string(),
            title: "Grand Master".to_string(),
        });
        {
            let mut db = runtime.store.lock().unwrap();
            for iid in [2721u32, 2820] {
                let w = runtime.world_data.item_wire.get(&iid).unwrap().clone();
                db.add_item(p2, AddItemSpec { self_id: iid, name: w.name, amount: 1, enchant: 0, slot: w.slot as i32, stackable: w.stackable }).unwrap();
            }
        }
        // Missing 2734 -> refused, 2721 and 2820 retained.
        out.clear();
        handle_bypass_change_class(&runtime, &mut state, 2, &["change-class", "16"], &mut out);
        {
            let ch = runtime.store.lock().unwrap().character_by_id(p2).unwrap();
            assert_eq!(ch.class_id, 15);
            assert!(ch.items.iter().any(|it| it.self_id == 2721));
            assert!(ch.items.iter().any(|it| it.self_id == 2820));
        }
        // Add 2734 -> promotes 15 -> 16 and consumes all 3 marks atomically.
        {
            let mut db = runtime.store.lock().unwrap();
            let w = runtime.world_data.item_wire.get(&2734).unwrap().clone();
            db.add_item(p2, AddItemSpec { self_id: 2734, name: w.name, amount: 1, enchant: 0, slot: w.slot as i32, stackable: w.stackable }).unwrap();
        }
        out.clear();
        handle_bypass_change_class(&runtime, &mut state, 2, &["change-class", "16"], &mut out);
        assert!(
            packets_for(&out, 2).iter().any(|pkt| pkt[0] == 0x1b),
            "GM 2nd-class transfer must emit ItemList (0x1b) after consuming marks"
        );
        {
            let ch = runtime.store.lock().unwrap().character_by_id(p2).unwrap();
            assert_eq!(ch.class_id, 16);
            assert!(!ch.items.iter().any(|it| matches!(it.self_id, 2721 | 2734 | 2820)));
        }
        // 3rd-class transfer at GM without autoClassMaster stays refused.
        state.sessions.get_mut(&2).unwrap().actor.as_mut().unwrap().level = 76;
        runtime.store.lock().unwrap().conn_execute_for_test(&format!("UPDATE characters SET level = 76 WHERE id = {p2}"));
        out.clear();
        handle_bypass_change_class(&runtime, &mut state, 2, &["change-class", "97"], &mut out);
        assert_eq!(runtime.store.lock().unwrap().character_by_id(p2).unwrap().class_id, 16);
    }

    #[test]
    fn admin_restore_mp_requires_zero_auth_and_gm_gate() {
        let (_tmp, mut runtime) = setup_runtime();
        let pid = {
            let mut state = runtime.state.lock().unwrap();
            let char_id = spawn_player(
                &runtime,
                &mut state,
                1,
                "headless_mp",
                "AdminMpChar",
                0,
                1,
                100,
                100,
                0,
            );
            let pid = char_id as u32;
            let _ = state.hot_world.set_vitals(pid, 100.0, 500.0, 42.0, 320.0, 10.0, 200.0);
            state.sessions.get_mut(&1).unwrap().active_admin_panel = true;
            pid
        };

        // Negative control 1: allow_direct_zero_auth=false with panel open -> ActionFailed, MP unchanged.
        runtime.opts.allow_direct_zero_auth = false;
        {
            let mut state = runtime.state.lock().unwrap();
            let mut out = Vec::new();
            runtime.on_html_link(&mut state, 1, "admin-restore-mp", &mut out);
            assert_eq!(packets_for(&out, 1).iter().map(|p| p[0]).collect::<Vec<_>>(), vec![0x25]);
            assert!((state.hot_world.get_entity(pid).unwrap().mp - 42.0).abs() < 0.01);
        }

        // Negative control 2: zero-auth enabled, neither .admin panel nor gm_duty -> ActionFailed, MP unchanged.
        runtime.opts.allow_direct_zero_auth = true;
        {
            let mut state = runtime.state.lock().unwrap();
            state.sessions.get_mut(&1).unwrap().active_admin_panel = false;
            state.sessions.get_mut(&1).unwrap().gm_duty = false;
            let mut out = Vec::new();
            runtime.on_html_link(&mut state, 1, "admin-restore-mp", &mut out);
            assert_eq!(packets_for(&out, 1).iter().map(|p| p[0]).collect::<Vec<_>>(), vec![0x25]);
            assert!((state.hot_world.get_entity(pid).unwrap().mp - 42.0).abs() < 0.01);

            // Negative control 3: unexpected argument -> ActionFailed, MP unchanged.
            state.sessions.get_mut(&1).unwrap().active_admin_panel = true;
            out.clear();
            runtime.on_html_link(&mut state, 1, "admin-restore-mp extra", &mut out);
            assert_eq!(packets_for(&out, 1).iter().map(|p| p[0]).collect::<Vec<_>>(), vec![0x25]);
            assert!((state.hot_world.get_entity(pid).unwrap().mp - 42.0).abs() < 0.01);

            // Positive control: zero-auth + .admin panel restores MP to max_mp and emits StatusUpdate (0x0e).
            out.clear();
            runtime.on_html_link(&mut state, 1, "admin-restore-mp", &mut out);
            let pkts = packets_for(&out, 1);
            let su_pkt = pkts
                .iter()
                .find(|p| p[0] == 0x0e)
                .expect("admin-restore-mp must emit StatusUpdate 0x0e");
            let mut sr = PacketReader::new(su_pkt);
            let _obj = sr.read_d().unwrap();
            let count = sr.read_d().unwrap();
            let mut mp_attr = None;
            for _ in 0..count {
                let attr = sr.read_d().unwrap();
                let val = sr.read_d().unwrap();
                if attr == 0x0b {
                    mp_attr = Some(val);
                }
            }
            assert_eq!(mp_attr, Some(320), "StatusUpdate attr 0x0b must equal restored max_mp");
            assert!((state.hot_world.get_entity(pid).unwrap().mp - 320.0).abs() < 0.01);
            assert!((state.hot_world.get_entity(pid).unwrap().hp - 100.0).abs() < 0.01);

            // Positive control 2: gm_duty alone also authorizes after .admin closes.
            let _ = state.hot_world.set_vitals(pid, 100.0, 500.0, 55.0, 320.0, 10.0, 200.0);
            state.sessions.get_mut(&1).unwrap().active_admin_panel = false;
            state.sessions.get_mut(&1).unwrap().gm_duty = true;
            out.clear();
            runtime.on_html_link(&mut state, 1, "admin-restore-mp", &mut out);
            assert!((state.hot_world.get_entity(pid).unwrap().mp - 320.0).abs() < 0.01);
        }
    }

    #[test]
    fn admin_set_level_remains_open_to_regular_players() {
        let (_tmp, runtime) = setup_runtime();
        let ch_id = {
            let mut state = runtime.state.lock().unwrap();
            let ch_id = spawn_player(
                &runtime,
                &mut state,
                1,
                "regular_user",
                "RegularLvl",
                0,
                1,
                100,
                100,
                0,
            );
            {
                let sess = state.sessions.get_mut(&1).unwrap();
                sess.active_admin_panel = false;
                sess.gm_duty = false;
            }
            let mut out = Vec::new();
            runtime.on_html_link(&mut state, 1, "admin-set-level 20", &mut out);
            let pkts = packets_for(&out, 1);
            assert!(pkts.iter().any(|p| p[0] == 0x04), "expected UserInfo 0x04");
            assert!(pkts.iter().any(|p| p[0] == 0x0e), "expected StatusUpdate 0x0e");
            assert!(pkts.iter().any(|p| p[0] == 0x58), "expected SkillList 0x58");
            // `.admin` also stays open to non-GM players.
            out.clear();
            runtime.on_speak(&mut state, 1, CHAT_ALL, ".admin".to_string(), None, &mut out);
            let (_, main_html) = decode_npc_html(
                packets_for(&out, 1)
                    .iter()
                    .find(|p| p[0] == 0x0f)
                    .expect(".admin must return NpcHtmlMessage 0x0f"),
            );
            assert!(main_html.contains("L2Solo Admin - Main"));
            ch_id
        };
        assert_eq!(
            runtime.store.lock().unwrap().character_by_id(ch_id).unwrap().level,
            20
        );
    }

    fn decode_purchase_list_full_for_test(pkt: &[u8]) -> (i32, Vec<(u32, i16, i32)>) {
        assert_eq!(pkt.first().copied(), Some(0x11), "expected PurchaseList 0x11");
        let mut r = PacketReader::new(pkt);
        let _adena = r.read_d().unwrap();
        let list_id = r.read_d().unwrap();
        let count = r.read_h().unwrap() as usize;
        let mut out = Vec::with_capacity(count);
        for _ in 0..count {
            let _c1 = r.read_h().unwrap();
            let _obj = r.read_d().unwrap();
            let self_id = r.read_d().unwrap() as u32;
            let _amt = r.read_d().unwrap();
            let _c2 = r.read_h().unwrap();
            let _z0 = r.read_h().unwrap();
            let _bp = r.read_d().unwrap();
            let ench = r.read_h().unwrap();
            let _z1 = r.read_h().unwrap();
            let _z2 = r.read_h().unwrap();
            let price = r.read_d().unwrap();
            out.push((self_id, ench, price));
        }
        (list_id, out)
    }

    fn decode_purchase_list_for_test(pkt: &[u8]) -> (i32, Vec<(u32, i32)>) {
        let (list_id, rows) = decode_purchase_list_full_for_test(pkt);
        (
            list_id,
            rows.into_iter().map(|(id, _ench, price)| (id, price)).collect(),
        )
    }

    fn matches_shop_selector_schema(tag: &str) -> bool {
        if matches!(
            tag,
            "weapon:fishing"
                | "weapon:hero"
                | "nonplayer:weapons:npc"
                | "nonplayer:weapons:misc"
                | "nonplayer:armor:npc"
                | "nonplayer:armor:b-unused"
                | "nonplayer:armor:cas-unused"
                | "nonplayer:armor:cloak"
                | "nonplayer:armor:underwear"
                | "nonplayer:armor:formal"
                | "pet:food"
                | "pet:equipment"
                | "pet:summons"
                | "tattoo:dyes"
                | "tattoo:dyes:normal"
                | "tattoo:dyes:greater"
        ) {
            return true;
        }
        if let Some(rest) = tag.strip_prefix("armor:") {
            return match rest.split_once(':') {
                None => is_valid_shop_rank(rest),
                Some((rank, bucket)) => {
                    is_valid_shop_rank(rank)
                        && matches!(
                            bucket,
                            "heavy" | "light" | "robe" | "helm" | "gloves" | "boots" | "shield" | "jewel" | "cloak" | "underwear" | "accessory"
                        )
                }
            };
        }
        if let Some(rest) = tag.strip_prefix("armorset:") {
            return rest.parse::<usize>().ok().is_some_and(|idx| {
                idx < l2_items_core::armor_sets::ARMOR_SETS.len()
            });
        }
        if let Some(rest) = tag.strip_prefix("weapon:") {
            return match rest.split_once(':') {
                None => is_valid_shop_rank(rest),
                Some((rank, bucket)) => {
                    is_valid_shop_rank(rank) && parse_weapon_bucket(bucket).is_some()
                }
            };
        }
        false
    }

    #[test]
    fn admin_shop_legacy_keys_stay_backward_compatible() {
        let (_tmp, runtime) = setup_runtime();
        let catalog = admin_shop_catalog();

        let legacy_keys = [
            "epic-jewels",
            "pet-food",
            "pet-equipment",
            "pet-summons",
            "armor-none",
            "armor-d",
            "armor-c",
            "armor-b",
            "armor-a",
            "armor-s",
            "weapon-none",
            "weapon-d",
            "weapon-c",
            "weapon-b",
            "weapon-a",
            "weapon-s",
            "enchant-weapon-normal",
            "enchant-weapon-blessed",
            "enchant-armor-normal",
            "enchant-armor-blessed",
            "enchant-skill-books",
            "sa-red",
            "sa-green",
            "sa-blue",
            "supply-crystals",
            "supply-soulshots",
            "supply-spiritshots",
            "supply-blessed-spiritshots",
            "supply-arrows",
            "supply-potions",
            "supply-resurrect",
            "supply-spellbooks",
            "supply-scrolls",
            "clan-proofs",
            "tattoo-dyes",
            "tattoo-armor",
            "craft-recipes",
            "craft-materials",
            "supply-misc",
        ];
        assert_eq!(legacy_keys.len(), 39);
        for key in legacy_keys {
            assert!(
                catalog.categories.contains_key(key),
                "missing legacy shop key {key}"
            );
            let resolved = resolve_admin_shop_items(&runtime.world_data, key)
                .unwrap_or_else(|| panic!("legacy key {key} failed to resolve"));
            assert!(!resolved.is_empty(), "legacy key {key} resolved empty");
        }

        let expected_armor_b: [u32; 55] = [
            357, 383, 503, 5710, 5726, 2384, 2388, 5711, 5727, 2397, 2402, 5712, 5728, 2376, 2379,
            2415, 5714, 5730, 673, 2390, 5715, 5731, 2406, 5716, 5732, 358, 2380, 2416, 5718, 5734,
            2391, 5719, 5735, 2398, 2403, 5720, 5736, 2381, 2417, 5722, 5738, 110, 2392, 5723, 5739,
            2399, 2404, 5724, 5740, 856, 887, 918, 864, 895, 926,
        ];
        assert_eq!(
            resolve_admin_shop_items(&runtime.world_data, "armor-b").unwrap(),
            expected_armor_b
        );

        let pet_gear_ids = admin_pet_gear_ids();
        // Legacy grade lists stay strictly unfiltered (except pet gear) and sorted by self_id asc.
        for rank in ["none", "d", "c", "b", "a", "s"] {
            let weapon_key = format!("weapon-{rank}");
            let mut expected_weapons: Vec<u32> = runtime
                .world_data
                .item_wire
                .keys()
                .copied()
                .filter(|id| {
                    !pet_gear_ids.contains(id)
                        && runtime
                            .world_data
                            .static_world
                            .get_item_meta(*id)
                            .is_some_and(|m| {
                                m.kind.starts_with("Weapon.")
                                    && !m.kind.ends_with(".Pet")
                                    && m.rank.eq_ignore_ascii_case(rank)
                            })
                })
                .collect();
            expected_weapons.sort_unstable();
            assert_eq!(
                resolve_admin_shop_items(&runtime.world_data, &weapon_key).unwrap(),
                expected_weapons,
                "{weapon_key} diverged from legacy resolution"
            );

            if rank == "b" {
                continue;
            }
            let armor_key = format!("armor-{rank}");
            let mut expected_armors: Vec<u32> = runtime
                .world_data
                .item_wire
                .keys()
                .copied()
                .filter(|id| {
                    !pet_gear_ids.contains(id)
                        && runtime
                            .world_data
                            .static_world
                            .get_item_meta(*id)
                            .is_some_and(|m| {
                                m.kind.starts_with("Armor.")
                                    && !m.kind.ends_with(".Pet")
                                    && m.rank.eq_ignore_ascii_case(rank)
                            })
                })
                .collect();
            expected_armors.sort_unstable();
            assert_eq!(
                resolve_admin_shop_items(&runtime.world_data, &armor_key).unwrap(),
                expected_armors,
                "{armor_key} diverged from legacy resolution"
            );
        }

        // B-grade sub-buckets must cover the exact 55 curated IDs (ignoring 4036 row spacers;
        // full 6-slot set rows in heavy/light/robe intentionally repeat set helms/gloves/boots/shields).
        let mut b_union: HashSet<u32> = HashSet::new();
        for bucket in [
            "heavy", "light", "robe", "helm", "gloves", "boots", "shield", "jewel",
        ] {
            let key = format!("armor-b-{bucket}");
            let ids = resolve_admin_shop_items(&runtime.world_data, &key)
                .unwrap_or_else(|| panic!("missing {key}"));
            assert!(!ids.is_empty(), "{key} must be non-empty");
            for id in ids {
                if id == 4036 {
                    continue;
                }
                b_union.insert(id);
            }
        }
        let expected_set: HashSet<u32> = expected_armor_b.into_iter().collect();
        assert_eq!(b_union, expected_set);
    }

    #[test]
    fn admin_shop_html_pages_size_tags_and_bypasses_are_valid() {
        let (_tmp, runtime) = setup_runtime();
        let catalog = admin_shop_catalog();
        let html_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/Html");
        let admin_dir = html_root.join("Admin");

        let mut shop_html_count = 0usize;
        let mut linked_shop_keys: HashSet<String> = HashSet::new();

        for entry in std::fs::read_dir(&admin_dir).expect("read data/Html/Admin") {
            let path = entry.expect("dir entry").path();
            if path.extension().and_then(|s| s.to_str()) != Some("html") {
                continue;
            }
            let file_name = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or_default()
                .to_string();
            let is_shop = file_name.starts_with("shop") && file_name.ends_with(".html");
            let text = std::fs::read_to_string(&path).expect("read admin html");
            if is_shop {
                shop_html_count += 1;
                let utf16_bytes = text.encode_utf16().count() * 2;
                assert!(
                    utf16_bytes <= 8192,
                    "{file_name} exceeds 8192 UTF-16LE bytes ({utf16_bytes})"
                );
                assert!(
                    text.len() <= 4096,
                    "{file_name} exceeds 4096 UTF-8 bytes ({})",
                    text.len()
                );
                let lower = text.to_ascii_lowercase();
                for forbidden in [
                    "<style",
                    "style=",
                    "<script",
                    "javascript:",
                    "onclick=",
                    "class=",
                    "<div",
                    "<span",
                ] {
                    assert!(
                        !lower.contains(forbidden),
                        "{file_name} contains unsupported C4 HTML token {forbidden:?}"
                    );
                }
            }

            let mut rest = text.as_str();
            while let Some(idx) = rest.find("bypass -h html ") {
                rest = &rest[idx + "bypass -h html ".len()..];
                let end = rest.find('"').unwrap_or(rest.len());
                let target = &rest[..end];
                assert!(
                    html_root.join(format!("{target}.html")).is_file(),
                    "dead html link {target:?} in {file_name}"
                );
                rest = &rest[end..];
            }

            let mut shop_rest = text.as_str();
            while let Some(idx) = shop_rest.find("bypass -h admin-shop ") {
                shop_rest = &shop_rest[idx + "bypass -h admin-shop ".len()..];
                let end = shop_rest.find('"').unwrap_or(shop_rest.len());
                let key = shop_rest[..end].trim();
                assert!(
                    catalog.categories.contains_key(key),
                    "dead admin-shop key {key:?} in {file_name}"
                );
                let items = resolve_admin_shop_items(&runtime.world_data, key)
                    .unwrap_or_else(|| panic!("admin-shop key {key:?} in {file_name} returned None"));
                assert!(
                    !items.is_empty(),
                    "admin-shop key {key:?} in {file_name} resolved empty"
                );
                linked_shop_keys.insert(key.to_string());
                shop_rest = &shop_rest[end..];
            }

            let mut set_rest = text.as_str();
            while let Some(idx) = set_rest.find("bypass -h admin-give-set ") {
                set_rest = &set_rest[idx + "bypass -h admin-give-set ".len()..];
                let end = set_rest.find('"').unwrap_or(set_rest.len());
                let raw_idx = set_rest[..end].trim();
                let parsed_idx: usize = raw_idx
                    .parse()
                    .unwrap_or_else(|_| panic!("bad admin-give-set index {raw_idx:?} in {file_name}"));
                assert!(
                    parsed_idx < l2_items_core::armor_sets::ARMOR_SETS.len(),
                    "out-of-range admin-give-set index {parsed_idx} in {file_name}"
                );
                set_rest = &set_rest[end..];
            }
        }
        assert_eq!(
            shop_html_count, 25,
            "expected 7 existing + 12 grade subpages + jewelry + non-player + 4 armor-sets pages in data/Html/Admin/shop*.html"
        );

        let shop_index = std::fs::read_to_string(admin_dir.join("shop.html")).unwrap();
        let pos_weapons = shop_index.find("Admin/shop-weapons").expect("Weapons link in shop.html");
        let pos_armor = shop_index.find("Admin/shop-armor").expect("Armor link in shop.html");
        let pos_jewelry = shop_index.find("Admin/shop-jewelry").expect("Jewelry link in shop.html");
        assert!(pos_weapons < pos_armor && pos_armor < pos_jewelry, "shop.html order must be Weapons -> Armor -> Jewelry");

        let armor_index = std::fs::read_to_string(admin_dir.join("shop-armor.html")).unwrap();
        let weapon_index = std::fs::read_to_string(admin_dir.join("shop-weapons.html")).unwrap();
        let jewelry_index = std::fs::read_to_string(admin_dir.join("shop-jewelry.html")).unwrap();
        for grade in ["none", "d", "c", "b", "a", "s"] {
            assert!(armor_index.contains(&format!("bypass -h admin-shop armor-{grade}-heavy")));
            assert!(weapon_index.contains(&format!("Admin/shop-weapons-{grade}")));
            assert!(jewelry_index.contains(&format!("bypass -h admin-shop armor-{grade}-jewel")));
            let armor_page = std::fs::read_to_string(admin_dir.join(format!("shop-armor-{grade}.html"))).unwrap();
            assert!(!armor_page.contains(&format!("armor-{grade}-jewel")), "jewelry must live under shop-jewelry.html, not shop-armor-{grade}.html");
            assert!(!armor_page.contains(&format!("admin-shop armor-{grade}\"")), "shop-armor-{grade}.html must not expose raw unfiltered View All");
        }
        assert!(jewelry_index.contains("bypass -h admin-shop epic-jewels"));
        assert!(weapon_index.contains("bypass -h admin-shop weapon-fishing"));
        assert!(shop_index.contains("Admin/shop-sets"));
        assert!(shop_index.contains("Admin/shop-non-player"));

        let schema_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/Admin/Shop/.schema.json");
        let schema_raw = std::fs::read_to_string(&schema_path).expect("read .schema.json");
        let schema_json = parse_json(&schema_raw).expect("parse .schema.json");
        let schema_pattern = schema_json
            .get("definitions")
            .and_then(|v| v.get("selector"))
            .and_then(|v| v.get("pattern"))
            .and_then(JsonValue::as_str)
            .expect("missing selector pattern in .schema.json");
        assert_eq!(
            schema_pattern,
            "^((armor:(none|d|c|b|a|s)(:(heavy|light|robe|helm|gloves|boots|shield|jewel|cloak|underwear|accessory))?)|(weapon:(none|d|c|b|a|s)(:((sa:)?(magic1h|magic2h|sword|greatsword|blunt1h|blunt2h|blunt|dagger|bow|pole|fist|dual)))?)|armorset:[0-9]+|weapon:(fishing|hero)|nonplayer:(weapons:(npc|misc)|armor:(npc|b-unused|cas-unused|cloak|underwear|formal))|pet:(food|equipment|summons)|tattoo:dyes(:(normal|greater))?)$",
            ".schema.json pattern drifted from matches_shop_selector_schema"
        );
        let obj_branch = schema_json
            .get("definitions")
            .and_then(|v| v.get("category"))
            .and_then(|v| v.get("oneOf"))
            .and_then(JsonValue::as_array)
            .and_then(|arr| arr.get(2))
            .expect("missing object category branch in .schema.json");
        assert_eq!(obj_branch.get("additionalProperties").and_then(JsonValue::as_bool), Some(false));
        assert_eq!(
            obj_branch
                .get("properties")
                .and_then(|v| v.get("enchant"))
                .and_then(|v| v.get("maximum"))
                .and_then(JsonValue::as_i64),
            Some(i64::from(i16::MAX))
        );

        // Every new categorized key in shop.json must be linked by an HTML button.
        for (key, source) in &catalog.categories {
            if let AdminShopSource::KindTag { tag, .. } = source {
                assert!(
                    matches_shop_selector_schema(tag),
                    "selector {tag:?} for key {key:?} violates .schema.json pattern"
                );
                let is_new_selector = matches!(tag.as_str(), "weapon:fishing" | "weapon:hero")
                    || tag.starts_with("nonplayer:")
                    || tag.starts_with("armorset:")
                    || tag.starts_with("tattoo:dyes:")
                    || tag.matches(':').count() >= 2;
                if is_new_selector {
                    assert!(
                        linked_shop_keys.contains(key),
                        "new shop key {key:?} ({tag}) is not linked from any Admin HTML page"
                    );
                }
            }
        }
    }

    #[test]
    fn admin_shop_weapon_classification_and_magic_predicates() {
        let (_tmp, runtime) = setup_runtime();

        let magic_cases: &[(&str, u32, &str)] = &[
            ("weapon-none-magic-2h", 177, "Mage Staff"),
            ("weapon-none-magic-1h", 100, "Voodoo Doll"),
            ("weapon-none-magic-1h", 6, "Apprentice's Wand"),
            ("weapon-none-magic-2h", 9, "Cedar Staff"),
            ("weapon-none-magic-1h", 1142, "Rusted Bronze Sword"),
            ("weapon-d-magic-2h", 187, "Atuba Hammer"),
            ("weapon-d-magic-1h", 83, "Sword of Magic"),
            ("weapon-d-magic-1h", 238, "Dagger of Mana"),
            ("weapon-c-magic-1h", 84, "Homunkulus's Sword"),
            ("weapon-c-magic-1h", 242, "Soulfire Dirk"),
            ("weapon-c-magic-2h", 206, "Demon's Staff"),
            ("weapon-b-magic-1h", 148, "Sword of Valhalla"),
            ("weapon-b-magic-2h", 210, "Staff of Evil Spirits"),
            ("weapon-b-magic-1h", 243, "Hell Knife"),
            ("weapon-a-magic-2h", 213, "Branch of The Mother Tree"),
            ("weapon-a-magic-1h", 151, "Sword of Miracles"),
            ("weapon-a-magic-2h", 212, "Dasparion's Staff"),
            ("weapon-s-magic-2h", 6366, "Imperial Staff"),
            ("weapon-s-magic-1h", 6579, "Arcana Mace"),
        ];
        for &(key, id, label) in magic_cases {
            let items = resolve_admin_shop_items(&runtime.world_data, key).unwrap();
            assert!(
                items.contains(&id),
                "expected {label} ({id}) in {key}"
            );
        }

        let physical_cases: &[(&str, &str, u32, &str)] = &[
            ("weapon-none-dagger", "weapon-none-magic-1h", 10, "Dagger"),
            ("weapon-none-sword", "weapon-none-magic-1h", 68, "Falchion"),
            ("weapon-d-sword", "weapon-d-magic-1h", 123, "Saber"),
            ("weapon-d-sword", "weapon-d-magic-2h", 69, "Bastard Sword"),
            ("weapon-c-blunt", "weapon-c-magic-1h", 2503, "Yaksa Mace"),
            ("weapon-b-dagger", "weapon-b-magic-1h", 229, "Kris"),
            ("weapon-s-sword", "weapon-s-magic-1h", 6364, "Forgotten Blade"),
            ("weapon-s-blunt-2h", "weapon-s-magic-2h", 6369, "Dragon Hunter Axe"),
        ];
        for &(phys_key, magic_key, id, label) in physical_cases {
            let phys_items = resolve_admin_shop_items(&runtime.world_data, phys_key).unwrap();
            let magic_items = resolve_admin_shop_items(&runtime.world_data, magic_key).unwrap();
            assert!(phys_items.contains(&id), "expected {label} ({id}) in {phys_key}");
            assert!(
                !magic_items.contains(&id),
                "{label} ({id}) must NOT be classified into {magic_key}"
            );
        }

        let fishing = resolve_admin_shop_items(&runtime.world_data, "weapon-fishing").unwrap();
        assert_eq!(fishing, vec![6529, 6530, 6531, 6532, 6533, 6534]);

        let hero = resolve_admin_shop_items(&runtime.world_data, "weapon-hero").unwrap();
        assert_eq!(hero.len(), 11);
        assert!(hero.contains(&6614) && hero.contains(&6616) && hero.contains(&6617));

        // Regular S-grade buckets now start with non-hero weapons; No-Grade picks stay index 0.
        assert_eq!(resolve_admin_shop_items(&runtime.world_data, "weapon-s-magic-1h").unwrap()[0], 6579);
        assert_eq!(resolve_admin_shop_items(&runtime.world_data, "weapon-s-magic-2h").unwrap()[0], 6366);
        assert_eq!(resolve_admin_shop_items(&runtime.world_data, "weapon-s-dagger").unwrap()[0], 6367);
        assert_eq!(resolve_admin_shop_items(&runtime.world_data, "weapon-none-magic-1h").unwrap()[0], 100);
        assert_eq!(resolve_admin_shop_items(&runtime.world_data, "weapon-none-magic-2h").unwrap()[0], 177);
        assert_eq!(resolve_admin_shop_items(&runtime.world_data, "weapon-none-dagger").unwrap()[0], 219);
    }

    #[test]
    fn admin_shop_sorting_dedup_and_curation_invariants() {
        let (_tmp, runtime) = setup_runtime();
        let catalog = admin_shop_catalog();

        let pet_gear_ids = admin_pet_gear_ids();
        let admin_cfg = admin_config();
        let mut weapon_bucket_count = 0usize;
        let mut armor_bucket_count = 0usize;
        for (key, source) in &catalog.categories {
            let AdminShopSource::KindTag { tag, .. } = source else {
                continue;
            };
            if let Some(rest) = tag.strip_prefix("weapon:") {
                let Some((rank, bucket)) = rest.split_once(':') else {
                    continue;
                };
                let (is_sa, base_bucket) = parse_weapon_bucket(bucket).unwrap();
                weapon_bucket_count += 1;
                let ids = resolve_admin_shop_items(&runtime.world_data, key).unwrap();
                assert!(!ids.is_empty(), "{key} must be non-empty");
                let mut seen: HashSet<(String, String, u32, u64, u64)> = HashSet::new();
                let mut prev_sort: Option<(f64, f64, u32)> = None;
                let mut best_stat = (f64::NEG_INFINITY, f64::NEG_INFINITY);
                for &id in &ids {
                    assert!(!pet_gear_ids.contains(&id), "pet gear {id} in {key}");
                    assert!(!(5791..=5802).contains(&id), "npc visual weapon {id} in {key}");
                    assert!(!admin_cfg.hero_weapon_set.contains(&id), "hero weapon {id} leaked into {key}");
                    let meta = runtime.world_data.static_world.get_item_meta(id).unwrap();
                    let tpl = runtime.world_data.static_world.get_item(id).unwrap();
                    let nl = meta.name.to_ascii_lowercase();
                    assert!(meta.rank.eq_ignore_ascii_case(rank), "rank mismatch for {id} in {key}");
                    assert!(!meta.kind.ends_with(".Pet"), "pet kind for {id} in {key}");
                    assert!(meta.kind != "Weapon.Fist" && meta.kind != "Weapon.FishingRod");
                    assert!(meta.kind != "Weapon.Etc" || tpl.slot == 7);
                    assert!(!is_excluded_weapon_name(&meta.name, &nl), "excluded name for {id} in {key}");
                    assert!(tpl.p_atk > 1.0 && tpl.p_atk < 1000.0, "bad pAtk for {id} in {key}");
                    assert!(!(tpl.m_atk == 6.0 && tpl.price >= 66600.0), "dummy weapon {id} in {key}");
                    assert!(
                        !(tpl.p_atk == 5.0 && tpl.m_atk == 5.0 && tpl.price >= 409000.0),
                        "placeholder weapon {id} in {key}"
                    );
                    let slot_check = tpl.slot;
                    if base_bucket == "magic1h" {
                        assert_eq!(slot_check, 7, "non-1H magic weapon {id} in {key}");
                    } else if base_bucket == "magic2h" {
                        assert_eq!(slot_check, 14, "non-2H magic weapon {id} in {key}");
                    }
                    if is_sa && base_bucket == "dual" {
                        assert!(
                            !meta.name.contains(" - ") && dual_has_plus4_bonus(&runtime.world_data, id),
                            "dual +4 SA mismatch for {id} ({}) in {key}",
                            meta.name
                        );
                    } else {
                        assert_eq!(
                            meta.name.contains(" - "),
                            is_sa,
                            "SA mismatch for {id} ({}) in {key}",
                            meta.name
                        );
                    }
                    assert!(
                        seen.insert((
                            meta.name.clone(),
                            meta.kind.clone(),
                            tpl.slot,
                            stat_bits(tpl.p_atk),
                            stat_bits(tpl.m_atk),
                        )),
                        "duplicate tuple for {id} ({}) in {key}",
                        meta.name
                    );
                    let cur = if matches!(base_bucket, "magic1h" | "magic2h") {
                        (tpl.m_atk, tpl.p_atk, id)
                    } else {
                        (tpl.p_atk, tpl.m_atk, id)
                    };
                    if cur.0 > best_stat.0 || (cur.0 == best_stat.0 && cur.1 > best_stat.1) {
                        best_stat = (cur.0, cur.1);
                    }
                    if let Some(prev) = prev_sort {
                        let ord = prev
                            .0
                            .total_cmp(&cur.0)
                            .then_with(|| prev.1.total_cmp(&cur.1))
                            .then_with(|| cur.2.cmp(&prev.2));
                        assert!(
                            ord.is_gt(),
                            "sort order violation in {key}: prev={prev:?} cur={cur:?}"
                        );
                    }
                    prev_sort = Some(cur);
                }
                let first = runtime.world_data.static_world.get_item(ids[0]).unwrap();
                let first_stat = if matches!(base_bucket, "magic1h" | "magic2h") {
                    (first.m_atk, first.p_atk)
                } else {
                    (first.p_atk, first.m_atk)
                };
                assert_eq!(first_stat, best_stat, "index 0 is not strongest in {key}");
            } else if let Some(rest) = tag.strip_prefix("armor:") {
                let Some((rank, bucket)) = rest.split_once(':') else {
                    continue;
                };
                armor_bucket_count += 1;
                let is_jewel = bucket == "jewel";
                let ids = resolve_admin_shop_items(&runtime.world_data, key).unwrap();
                assert!(!ids.is_empty(), "{key} must be non-empty");
                let mut prev_sort: Option<(u8, f64, u32)> = None;
                let mut seen_armor: HashSet<(&str, u32)> = HashSet::new();
                for &id in &ids {
                    assert!(!pet_gear_ids.contains(&id), "pet gear {id} in {key}");
                    assert!(!(7839..=7849).contains(&id), "excluded accessory {id} in {key}");
                    assert!(!catalog.tattoo_armor_ids.contains(&id), "tattoo {id} in {key}");
                    assert!(!(1308..=1332).contains(&id), "duplicate no-grade template {id} in {key}");
                    assert!(!(5791..=5802).contains(&id), "npc visual armor {id} in {key}");
                    assert!(!admin_cfg.non_player_cas_armor_ids.contains(&id), "non-player prototype armor {id} in {key}");
                    let meta = runtime.world_data.static_world.get_item_meta(id).unwrap();
                    let tpl = runtime.world_data.static_world.get_item(id).unwrap();
                    assert!(
                        seen_armor.insert((meta.name.as_str(), tpl.slot)),
                        "duplicate armor (name, slot) for {id} ({}, slot {}) in {key}",
                        meta.name,
                        tpl.slot
                    );
                    let nl = meta.name.to_ascii_lowercase();
                    assert!(meta.rank.eq_ignore_ascii_case(rank), "rank mismatch for {id} in {key}");
                    assert!(!meta.kind.ends_with(".Pet"), "pet kind for {id} in {key}");
                    assert!(
                        !nl.contains("monster only")
                            && !nl.contains("sound test")
                            && !nl.starts_with("sealed "),
                        "excluded armor {id} ({}) in {key}",
                        meta.name
                    );
                    assert_eq!(
                        classify_armor_bucket(&meta.kind, tpl.slot),
                        Some(bucket),
                        "bucket mismatch for {id} in {key}"
                    );
                    let cur = (
                        armor_slot_order(is_jewel, tpl.slot),
                        if is_jewel { tpl.m_def } else { tpl.p_def },
                        id,
                    );
                    if let Some(prev) = prev_sort {
                        let ord = cur
                            .0
                            .cmp(&prev.0)
                            .then_with(|| prev.1.total_cmp(&cur.1))
                            .then_with(|| cur.2.cmp(&prev.2));
                        assert!(
                            ord.is_gt(),
                            "sort order violation in {key}: prev={prev:?} cur={cur:?}"
                        );
                    }
                    prev_sort = Some(cur);
                }
            }
        }
        assert_eq!(weapon_bucket_count, 97, "expected 60 base + 37 SA weapon KindTag keys (dual +4 layouts live in hot-reloadable shop.json)");
        assert_eq!(armor_bucket_count, 12, "expected 12 dynamic KindTag armor grade:bucket keys (others use explicit 6-slot rows)");

        for key in [
            "nonplayer-weapons-npc",
            "nonplayer-weapons-misc",
            "nonplayer-armor-npc",
            "nonplayer-armor-b-unused",
            "nonplayer-armor-cas-unused",
            "nonplayer-cloaks",
            "nonplayer-underwear",
        ] {
            assert!(
                !resolve_admin_shop_items(&runtime.world_data, key).unwrap().is_empty(),
                "{key} must be non-empty"
            );
        }
        assert!(resolve_admin_shop_items(&runtime.world_data, "nonplayer-weapons-npc").unwrap().contains(&7560));
        assert!(resolve_admin_shop_items(&runtime.world_data, "nonplayer-armor-cas-unused").unwrap().contains(&410));
        assert!(resolve_admin_shop_items(&runtime.world_data, "nonplayer-armor-cas-unused").unwrap().contains(&375));
        assert!(resolve_admin_shop_items(&runtime.world_data, "nonplayer-cloaks").unwrap().contains(&624));
        assert!(resolve_admin_shop_items(&runtime.world_data, "nonplayer-underwear").unwrap().contains(&685));
        assert!(resolve_admin_shop_items(&runtime.world_data, "nonplayer-formal").unwrap().contains(&6408));
        assert_eq!(resolve_admin_shop_items(&runtime.world_data, "tattoo-dyes-normal").unwrap().len(), 36);
        assert_eq!(
            resolve_admin_shop_items(&runtime.world_data, "tattoo-dyes-greater")
                .unwrap()
                .into_iter()
                .filter(|&id| id != 4036)
                .count(),
            144
        );
        assert_eq!(
            resolve_admin_shop_items(&runtime.world_data, "epic-jewels")
                .unwrap()
                .into_iter()
                .filter(|&id| id != 4036)
                .count(),
            7
        );

        // Invalid selectors fail cleanly.
        assert!(resolve_armor_bucket(&runtime.world_data, &catalog, &admin_cfg, &pet_gear_ids, "none", "bogus").is_none());
        assert!(resolve_weapon_bucket(&runtime.world_data, &admin_cfg, &pet_gear_ids, "z", "magic1h").is_none());
        assert!(resolve_weapon_bucket(&runtime.world_data, &admin_cfg, &pet_gear_ids, "none", "other").is_none());
        assert!(resolve_admin_shop_items(&runtime.world_data, "nonexistent-key").is_none());
    }

    #[test]
    fn admin_shop_purchase_list_preserves_sorted_order_and_zero_price() {
        let (_tmp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let _p1 = spawn_player(&runtime, &mut state, 1, "shop_user", "ShopHero", 0, 1, 100, 100, 0);

        for key in ["weapon-none-magic-1h", "weapon-none-magic-2h", "weapon-s-magic-1h", "weapon-s-magic-2h", "weapon-hero", "armor-none-heavy"] {
            let expected = resolve_admin_shop_items(&runtime.world_data, key).unwrap();
            let mut out = Vec::new();
            runtime.on_html_link(&mut state, 1, &format!("admin-shop {key}"), &mut out);
            let pkt = packets_for(&out, 1)
                .into_iter()
                .find(|p| p[0] == 0x11)
                .unwrap_or_else(|| panic!("expected PurchaseList 0x11 for {key}"));
            let (_list_id, rows) = decode_purchase_list_for_test(&pkt);
            let actual_ids: Vec<u32> = rows.iter().map(|&(id, _)| id).collect();
            assert_eq!(actual_ids, expected, "PurchaseList order mismatch for {key}");
            assert!(
                rows.iter().all(|&(_, price)| price == 0),
                "PurchaseList must set price=0 for {key}"
            );
        }
    }

    #[test]
    fn admin_shop_dual_plus4_sa_equivalent() {
        let (_tmp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let p1 = spawn_player(&runtime, &mut state, 1, "dual_admin", "DualHero", 0, 61, 100, 100, 0);

        // Exact C/B/A/S dual +4 buckets: only duals carrying minEnchantLevel=4 bonuses,
        // sorted by descending pAtk with Black Paper (4036) row dividers and bonus columns.
        let c_sa = resolve_admin_shop_items(&runtime.world_data, "weapon-c-sa-dual").unwrap();
        let b_sa = resolve_admin_shop_items(&runtime.world_data, "weapon-b-sa-dual").unwrap();
        let a_sa = resolve_admin_shop_items(&runtime.world_data, "weapon-a-sa-dual").unwrap();
        let s_sa = resolve_admin_shop_items(&runtime.world_data, "weapon-s-sa-dual").unwrap();
        let c_real: Vec<u32> = c_sa.iter().copied().filter(|&id| id != ADMIN_SHOP_DIVIDER_ID).collect();
        let b_real: Vec<u32> = b_sa.iter().copied().filter(|&id| id != ADMIN_SHOP_DIVIDER_ID).collect();
        let a_real: Vec<u32> = a_sa.iter().copied().filter(|&id| id != ADMIN_SHOP_DIVIDER_ID).collect();
        assert_eq!(c_real.len(), 20);
        assert_eq!(c_sa.len(), 41);
        assert!(!c_real.contains(&2523) && !c_real.contains(&2556));
        assert_eq!(b_real.len(), 51);
        assert_eq!(b_sa.len(), 71);
        assert_eq!(a_real, vec![5706, 5705, 5233]);
        assert!(!a_real.contains(&5704));
        assert_eq!(
            a_sa,
            vec![
                4036, 4036, 4036, 5706, 4036, 4036,
                4036, 4036, 4036, 4036, 5705, 4036,
                5233,
            ]
        );
        assert_eq!(s_sa, vec![6580]);

        // Verify hot-reloadable shop.json dual +4 matrices cover every eligible weapon,
        // keep 6-column `[Spd, Crit, CDmg, Acc, HP, 4036]` alignment, and descend by pAtk.
        let bonus_slot_for = |id: u32| -> Option<usize> {
            let sa = runtime.world_data.weapon_sa.get(&id)?;
            let mut single: Option<&str> = None;
            for cond in &sa.conditional_stats {
                if cond.min_enchant_level != 4 {
                    continue;
                }
                for (k, _) in &cond.stats {
                    if single.is_some() {
                        return None;
                    }
                    single = Some(k.as_str());
                }
            }
            match single? {
                "pAtkSpdMul" => Some(0),
                "pCritRateAdd" => Some(1),
                "pCritDamageAdd" => Some(2),
                "pAccuracyCombatAdd" => Some(3),
                "maxHpMul" => Some(4),
                _ => None,
            }
        };
        let admin_cfg = admin_config();
        let pet_gear_ids = admin_pet_gear_ids();
        for (key, rank, ids) in [
            ("weapon-c-sa-dual", "c", &c_sa),
            ("weapon-b-sa-dual", "b", &b_sa),
            ("weapon-a-sa-dual", "a", &a_sa),
            ("weapon-s-sa-dual", "s", &s_sa),
        ] {
            let expected_set: HashSet<u32> = resolve_weapon_bucket(&runtime.world_data, &admin_cfg, &pet_gear_ids, rank, "sa:dual")
                .unwrap()
                .into_iter()
                .collect();
            let actual_real: Vec<u32> = ids.iter().copied().filter(|&id| id != ADMIN_SHOP_DIVIDER_ID).collect();
            let actual_set: HashSet<u32> = actual_real.iter().copied().collect();
            assert_eq!(actual_real.len(), actual_set.len(), "duplicate dual in {key}");
            assert_eq!(actual_set, expected_set, "shop.json dual +4 set drifted from weapon_sa in {key}");
            assert_ne!(ids.last(), Some(&ADMIN_SHOP_DIVIDER_ID), "trailing divider in {key}");
            if ids.len() > 1 {
                let mut prev_p: Option<f64> = None;
                for row in ids.chunks(6) {
                    if row.iter().all(|&id| id == ADMIN_SHOP_DIVIDER_ID) {
                        continue;
                    }
                    if row.len() == 6 {
                        assert_eq!(row[5], ADMIN_SHOP_DIVIDER_ID, "column 6 must be 4036 in {key}");
                    }
                    let mut row_p: Option<f64> = None;
                    for (col, &id) in row.iter().enumerate() {
                        if id == ADMIN_SHOP_DIVIDER_ID {
                            continue;
                        }
                        let p = runtime.world_data.static_world.get_item(id).unwrap().p_atk;
                        assert_eq!(*row_p.get_or_insert(p), p, "mixed pAtk in row of {key}");
                        if let Some(slot) = bonus_slot_for(id) {
                            assert_eq!(col, slot, "dual {id} in wrong bonus column in {key}");
                        }
                    }
                    if let (Some(pp), Some(rp)) = (prev_p, row_p) {
                        assert!(pp >= rp, "pAtk increased across rows in {key}");
                    }
                    if row_p.is_some() {
                        prev_p = row_p;
                    }
                }
            }
        }

        // PurchaseList advertises enchant=4 for sa:dual weapons, enchant=0 for 4036 dividers,
        // and enchant=0 for base duals / non-dual SA.
        for key in ["weapon-c-sa-dual", "weapon-b-sa-dual", "weapon-a-sa-dual", "weapon-s-sa-dual"] {
            let mut out = Vec::new();
            runtime.on_html_link(&mut state, 1, &format!("admin-shop {key}"), &mut out);
            let pkt = packets_for(&out, 1)
                .into_iter()
                .find(|p| p[0] == 0x11)
                .unwrap_or_else(|| panic!("expected PurchaseList 0x11 for {key}"));
            let (_list_id, rows) = decode_purchase_list_full_for_test(&pkt);
            assert!(
                !rows.is_empty()
                    && rows.iter().all(|&(id, ench, price)| {
                        let expected_ench = if id == ADMIN_SHOP_DIVIDER_ID { 0 } else { 4 };
                        ench == expected_ench && price == 0
                    }),
                "expected enchant=4 for duals, enchant=0 for Black Paper dividers, and price=0 in {key}"
            );
        }
        for key in ["weapon-c-dual", "weapon-b-dual", "weapon-a-dual", "weapon-s-dual", "weapon-s-sa-sword"] {
            let mut out = Vec::new();
            runtime.on_html_link(&mut state, 1, &format!("admin-shop {key}"), &mut out);
            let pkt = packets_for(&out, 1)
                .into_iter()
                .find(|p| p[0] == 0x11)
                .unwrap_or_else(|| panic!("expected PurchaseList 0x11 for {key}"));
            let (_list_id, rows) = decode_purchase_list_full_for_test(&pkt);
            assert!(
                rows.iter().all(|&(_, ench, price)| ench == 0 && price == 0),
                "expected enchant=0 and price=0 for every item in {key}"
            );
        }

        // Buy Keshanberk*Keshanberk (5233) from +0 list and from +4 list; verify persisted enchant and +8% Atk.Spd bonus.
        let buy_dual = |state: &mut WorldState, key: &str, self_id: u32| -> i64 {
            let mut shop_out = Vec::new();
            runtime.on_html_link(state, 1, &format!("admin-shop {key}"), &mut shop_out);
            let pkt = packets_for(&shop_out, 1)
                .into_iter()
                .find(|p| p[0] == 0x11)
                .unwrap();
            let (list_id, _) = decode_purchase_list_full_for_test(&pkt);
            let mut buy_out = Vec::new();
            runtime.on_purchase(
                state,
                1,
                Some(l2_c4_protocol::game_requests::PurchaseRequest {
                    list_id,
                    items_flat: vec![self_id as i32, 1],
                }),
                &mut buy_out,
            );
            assert!(packets_for(&buy_out, 1).iter().any(|p| p[0] == 0x1b));
            let items = runtime.store.lock().unwrap().character_by_id(p1).unwrap().items;
            items
                .into_iter()
                .filter(|i| i.self_id == self_id)
                .map(|i| i.id)
                .max()
                .unwrap()
        };

        let id_plus0 = buy_dual(&mut state, "weapon-a-dual", 5233);
        let id_plus4 = buy_dual(&mut state, "weapon-a-sa-dual", 5233);
        {
            let ch = runtime.store.lock().unwrap().character_by_id(p1).unwrap();
            let rec0 = ch.items.iter().find(|i| i.id == id_plus0).unwrap();
            let rec4 = ch.items.iter().find(|i| i.id == id_plus4).unwrap();
            assert_eq!(rec0.enchant, 0);
            assert_eq!(rec4.enchant, 4);
        }

        let mut out0 = Vec::new();
        runtime.on_use_item(&mut state, 1, id_plus0 as i32, &mut out0);
        let ui0 = parse_user_info_probe(packets_for(&out0, 1).iter().find(|p| p[0] == 0x04).unwrap());

        let mut out4 = Vec::new();
        runtime.on_use_item(&mut state, 1, id_plus4 as i32, &mut out4);
        let ui4 = parse_user_info_probe(packets_for(&out4, 1).iter().find(|p| p[0] == 0x04).unwrap());
        assert!(
            ui4.atk_spd > ui0.atk_spd,
            "expected +4 Keshanberk*Keshanberk to apply pAtkSpdMul bonus ({} vs {})",
            ui4.atk_spd,
            ui0.atk_spd
        );

        // Negative control 1: non-admin ActiveNpcShop ignores default_enchant even when purchase succeeds.
        {
            let before_count = runtime
                .store
                .lock()
                .unwrap()
                .character_by_id(p1)
                .unwrap()
                .items
                .iter()
                .filter(|i| i.self_id == 5233)
                .count();
            let npc_oid =
                super::super::teleport::tests::spawn_npc_in_world(&runtime.world_data, &mut state, 7002, 100, 100, 0);
            let npc_name = state.npc_world.npcs[&npc_oid].template.name.clone();
            let npc_title = state.npc_world.npcs[&npc_oid].template.title.clone();
            runtime
                .store
                .lock()
                .unwrap()
                .add_item(
                    p1,
                    AddItemSpec {
                        self_id: 57,
                        name: "Adena".to_string(),
                        amount: 10_000,
                        enchant: 0,
                        slot: 0,
                        stackable: true,
                    },
                )
                .unwrap();
            let sess = state.sessions.get_mut(&1).unwrap();
            sess.active_npc_talk = Some(super::ActiveNpcTalk {
                self_id: 7002,
                object_id: npc_oid,
                name: npc_name,
                title: npc_title,
            });
            sess.active_npc_shop = Some(ActiveNpcShop {
                list_id: 9991,
                npc_self_id: 7002,
                npc_object_id: npc_oid,
                prices: HashMap::from([(5233, 100)]),
                base_prices: HashMap::from([(5233, 100)]),
                castle_tax: None,
                is_admin: false,
                default_enchant: 4,
            });
            let mut neg_out = Vec::new();
            runtime.on_purchase(
                &mut state,
                1,
                Some(l2_c4_protocol::game_requests::PurchaseRequest {
                    list_id: 9991,
                    items_flat: vec![5233, 1],
                }),
                &mut neg_out,
            );
            assert!(
                packets_for(&neg_out, 1).iter().any(|p| p[0] == 0x1b),
                "non-admin negative-control purchase must actually succeed"
            );
            let ch = runtime.store.lock().unwrap().character_by_id(p1).unwrap();
            let matching: Vec<_> = ch.items.iter().filter(|i| i.self_id == 5233).collect();
            assert_eq!(matching.len(), before_count + 1);
            let non_admin_rec = matching.into_iter().max_by_key(|i| i.id).unwrap();
            assert_eq!(non_admin_rec.enchant, 0, "non-admin shop must never apply default_enchant");
        }

        // Negative control 2: stackable items stay enchant=0 even in an admin shop with default_enchant=4.
        {
            state.sessions.get_mut(&1).unwrap().active_npc_shop = Some(ActiveNpcShop {
                list_id: 9992,
                npc_self_id: 0,
                npc_object_id: 0,
                prices: HashMap::from([(1835, 0)]),
                base_prices: HashMap::from([(1835, 0)]),
                castle_tax: None,
                is_admin: true,
                default_enchant: 4,
            });
            let mut neg_out = Vec::new();
            runtime.on_purchase(
                &mut state,
                1,
                Some(l2_c4_protocol::game_requests::PurchaseRequest {
                    list_id: 9992,
                    items_flat: vec![1835, 10],
                }),
                &mut neg_out,
            );
            assert!(
                packets_for(&neg_out, 1).iter().any(|p| p[0] == 0x1b),
                "stackable negative-control purchase must succeed"
            );
            let ch = runtime.store.lock().unwrap().character_by_id(p1).unwrap();
            let ss = ch.items.iter().find(|i| i.self_id == 1835).unwrap();
            assert_eq!(ss.amount, 10);
            assert_eq!(ss.enchant, 0, "stackable items must never receive default_enchant");
        }
    }

    #[test]
    fn admin_panel_html_and_shop_json_hot_reload_from_disk() {
        let (tmp, runtime) = setup_runtime();
        let data_a = tmp.path.join("live_data_a");
        let data_b = tmp.path.join("live_data_b");
        let admin_html_a = data_a.join("Html").join("Admin");
        let shop_dir_a = data_a.join("Admin").join("Shop");
        let shop_dir_b = data_b.join("Admin").join("Shop");
        std::fs::create_dir_all(&admin_html_a).unwrap();
        std::fs::create_dir_all(&shop_dir_a).unwrap();
        std::fs::create_dir_all(&shop_dir_b).unwrap();

        // Path traversal rejected internally even if caller skips is_safe_html_target.
        assert!(load_admin_html_live(&data_a, &runtime.world_data, "Admin/../secret").is_none());

        // HTML hot-reload normalizes both CRLF and standalone CR.
        let page_path = admin_html_a.join("shop-hot.html");
        std::fs::write(&page_path, "<html><body>v1\r\nv1b\r</body></html>").unwrap();
        refresh_admin_assets_from_disk(&data_a);
        assert_eq!(
            load_admin_html_live(&data_a, &runtime.world_data, "Admin/shop-hot").as_deref(),
            Some("<html><body>v1\nv1b\n</body></html>")
        );
        std::fs::write(&page_path, "<html><body>v2</body></html>").unwrap();
        refresh_admin_assets_from_disk(&data_a);
        assert_eq!(
            load_admin_html_live(&data_a, &runtime.world_data, "Admin/shop-hot").as_deref(),
            Some("<html><body>v2</body></html>")
        );

        // Same-length, same-tick content edits are caught via content hash.
        let shop_path_a = shop_dir_a.join("shop.json");
        std::fs::write(&shop_path_a, r#"{"hot-test":[177]}"#).unwrap();
        refresh_admin_assets_from_disk(&data_a);
        assert_eq!(
            resolve_admin_shop_items_from(&data_a, &runtime.world_data, "hot-test"),
            Some(vec![177])
        );
        std::fs::write(&shop_path_a, r#"{"hot-test":[100]}"#).unwrap();
        refresh_admin_assets_from_disk(&data_a);
        assert_eq!(
            resolve_admin_shop_items_from(&data_a, &runtime.world_data, "hot-test"),
            Some(vec![100])
        );

        // Malformed JSON in data_b must NOT inherit data_a's catalog (falls back to embedded).
        let shop_path_b = shop_dir_b.join("shop.json");
        std::fs::write(&shop_path_b, r#"{"hot-test":[broken"#).unwrap();
        refresh_admin_assets_from_disk(&data_b);
        assert_eq!(
            resolve_admin_shop_items_from(&data_b, &runtime.world_data, "hot-test"),
            None
        );
        assert!(resolve_admin_shop_items_from(&data_b, &runtime.world_data, "weapon-fishing").is_some());
        assert_eq!(
            resolve_admin_shop_items_from(&data_a, &runtime.world_data, "hot-test"),
            Some(vec![100])
        );

        // Malformed JSON in data_a keeps data_a's last valid catalog.
        std::fs::write(&shop_path_a, r#"{"hot-test":[broken"#).unwrap();
        refresh_admin_assets_from_disk(&data_a);
        assert_eq!(
            resolve_admin_shop_items_from(&data_a, &runtime.world_data, "hot-test"),
            Some(vec![100])
        );

        // Removing shop.json (NotFound) cleanly reverts data_a to embedded catalog.
        std::fs::remove_file(&shop_path_a).unwrap();
        refresh_admin_assets_from_disk(&data_a);
        assert_eq!(
            resolve_admin_shop_items_from(&data_a, &runtime.world_data, "hot-test"),
            None
        );
        assert!(resolve_admin_shop_items_from(&data_a, &runtime.world_data, "weapon-fishing").is_some());

        // Invalid UTF-8 in Html/Admin/*.html keeps the cached page and records deduplicated error state.
        std::fs::write(&page_path, [0xff, 0xfe, 0xfd]).unwrap();
        refresh_admin_assets_from_disk(&data_a);
        assert_eq!(
            load_admin_html_live(&data_a, &runtime.world_data, "Admin/shop-hot").as_deref(),
            Some("<html><body>v2</body></html>")
        );
        {
            let guard = admin_html_cache().lock().unwrap();
            assert!(
                guard
                    .get(&data_a)
                    .is_some_and(|c| c.file_err_hashes.contains_key("Admin/shop-hot")),
                "expected recorded html read error hash"
            );
        }
        // Restoring valid HTML clears the recorded error hash and reloads.
        std::fs::write(&page_path, "<html><body>v3</body></html>").unwrap();
        refresh_admin_assets_from_disk(&data_a);
        assert_eq!(
            load_admin_html_live(&data_a, &runtime.world_data, "Admin/shop-hot").as_deref(),
            Some("<html><body>v3</body></html>")
        );
        {
            let guard = admin_html_cache().lock().unwrap();
            assert!(
                guard
                    .get(&data_a)
                    .is_some_and(|c| !c.file_err_hashes.contains_key("Admin/shop-hot")),
                "expected cleared html read error hash after recovery"
            );
        }

        // Invalid UTF-8 in shop.json records a deduplicated last_err_hash and preserves fallback catalog.
        std::fs::write(&shop_path_a, [0xff, 0xfe, 0xfd]).unwrap();
        refresh_admin_assets_from_disk(&data_a);
        let first_err_hash = {
            let guard = admin_shop_cache().lock().unwrap();
            guard.get(&data_a).and_then(|e| e.last_err_hash)
        };
        assert!(first_err_hash.is_some(), "expected recorded shop read error hash");
        refresh_admin_assets_from_disk(&data_a);
        let second_err_hash = {
            let guard = admin_shop_cache().lock().unwrap();
            guard.get(&data_a).and_then(|e| e.last_err_hash)
        };
        assert_eq!(first_err_hash, second_err_hash);

        // Partial custom shop.json omitting "tattoo-armor" keeps embedded tattoo exclusion fallback.
        std::fs::write(&shop_path_a, r#"{"hot-test":[100]}"#).unwrap();
        refresh_admin_assets_from_disk(&data_a);
        {
            let guard = admin_shop_cache().lock().unwrap();
            let entry = guard.get(&data_a).expect("cached custom shop");
            assert!(entry.last_err_hash.is_none());
            assert!(entry.value.tattoo_armor_ids.contains(&488));
        }
        let non_player_b =
            resolve_admin_shop_items_from(&data_a, &runtime.world_data, "nonplayer:armor:b-unused")
                .unwrap_or_default();
        assert!(!non_player_b.contains(&488));

        // Hot-reload of `{ "enchant": N, "items": [...] }` updates layout and enchant immediately without restart,
        // while invalid enchant or unknown keys are rejected and keep the previous catalog intact.
        std::fs::write(
            &shop_path_a,
            r#"{"hot-dual":{"enchant":4,"items":[5233,4036,5705]}}"#,
        )
        .unwrap();
        refresh_admin_assets_from_disk(&data_a);
        assert_eq!(
            resolve_admin_shop_listing_from(&data_a, &runtime.world_data, "hot-dual"),
            Some((vec![5233, 4036, 5705], 4))
        );
        std::fs::write(
            &shop_path_a,
            r#"{"hot-dual":{"enchant":6,"items":[5706,5233]}}"#,
        )
        .unwrap();
        refresh_admin_assets_from_disk(&data_a);
        assert_eq!(
            resolve_admin_shop_listing_from(&data_a, &runtime.world_data, "hot-dual"),
            Some((vec![5706, 5233], 6))
        );
        for bad_json in [
            r#"{"hot-dual":{"enchant":-1,"items":[5233]}}"#,
            r#"{"hot-dual":{"enchant":40000,"items":[5233]}}"#,
            r#"{"hot-dual":{"enchant":4,"items":[5233],"extra":1}}"#,
        ] {
            std::fs::write(&shop_path_a, bad_json).unwrap();
            refresh_admin_assets_from_disk(&data_a);
            assert_eq!(
                resolve_admin_shop_listing_from(&data_a, &runtime.world_data, "hot-dual"),
                Some((vec![5706, 5233], 6)),
                "invalid shop.json {bad_json} must preserve prior catalog"
            );
        }
    }

    #[test]
    fn admin_buffs_config_hot_reload_and_validation() {
        let (tmp, runtime) = setup_runtime();
        let data_dir = tmp.path.join("live_buffs_data");
        let admin_dir = data_dir.join("Admin");
        std::fs::create_dir_all(&admin_dir).unwrap();
        let buffs_path = admin_dir.join("buffs.json");

        // Hot-reload custom durationMs, profile skills, and class group mapping;
        // verify handle_bypass_admin_full_buff applies the live values directly.
        std::fs::write(
            &buffs_path,
            r#"{
                "durationMs": 60000,
                "defaultProfile": "custom",
                "servitorProfile": "serv",
                "profiles": {
                    "custom": [[1204, 2]],
                    "serv": [[1068, 3]]
                },
                "classGroups": [
                    { "name": "test_group", "profile": "custom", "classIds": [0] }
                ]
            }"#,
        )
        .unwrap();
        refresh_admin_assets_from_disk(&data_dir);
        {
            let loaded = admin_buff_config_for(&data_dir);
            assert_eq!(loaded.duration_ms, 60_000);
            assert_eq!(loaded.profile_for_class(0).0, "test_group");
            assert_eq!(loaded.profile_for_class(0).1, &[(1204, 2)]);
            assert_eq!(loaded.servitor_buffs(), &[(1068, 3)]);
        }

        let mut state = runtime.state.lock().unwrap();
        state.sim.config.data_dir = data_dir.clone();
        let _p1 = spawn_player(&runtime, &mut state, 1, "buff_hot", "BuffHot", 0, 20, 100, 100, 0);
        let before_ms = state.wall_clock.now_ms();
        let mut out = Vec::new();
        runtime.on_html_link(&mut state, 1, "admin-full-buff", &mut out);
        let effs = &state.sessions[&1].effects;
        assert_eq!(effs.len(), 1);
        assert_eq!(effs[0].id, 1204);
        assert!(
            effs[0].expires_at_ms
                .is_some_and(|exp| exp >= before_ms + 59_000 && exp <= before_ms + 65_000),
            "expected hot-reloaded 60s buff duration, got {:?}",
            effs[0].expires_at_ms
        );

        // Negative controls: invalid buffs.json variants keep the previous valid config.
        for bad_json in [
            r#"{"durationMs":0,"defaultProfile":"a","servitorProfile":"a","profiles":{"a":[[1204,2]]},"classGroups":[]}"#,
            r#"{"durationMs":60000,"defaultProfile":"missing","servitorProfile":"a","profiles":{"a":[[1204,2]]},"classGroups":[]}"#,
            r#"{"durationMs":60000,"defaultProfile":"a","servitorProfile":"a","profiles":{"a":[[0,2]]},"classGroups":[]}"#,
            r#"{"durationMs":60000,"defaultProfile":"a","servitorProfile":"a","profiles":{"a":[[1204,2]]},"classGroups":[{"name":"g1","profile":"a","classIds":[0]},{"name":"g2","profile":"a","classIds":[0]}]}"#,
            r#"{"durationMs":60000,"defaultProfile":"a","servitorProfile":"a","profiles":{"a":[[1204,2]]},"classGroups":[],"extra":1}"#,
        ] {
            std::fs::write(&buffs_path, bad_json).unwrap();
            refresh_admin_assets_from_disk(&data_dir);
            let still = admin_buff_config_for(&data_dir);
            assert_eq!(still.duration_ms, 60_000, "bad buffs.json must keep prior config: {bad_json}");
            assert_eq!(still.profile_for_class(0).0, "test_group");
        }
    }

    #[test]
    fn admin_config_pet_gear_and_html_7070_hot_reload() {
        let (tmp, runtime) = setup_runtime();
        let data_dir = tmp.path.join("live_cfg_data");
        let admin_dir = data_dir.join("Admin");
        let pets_dir = data_dir.join("Pets");
        let html_dir = data_dir.join("Html");
        let html_admin_dir = html_dir.join("Admin");
        std::fs::create_dir_all(&admin_dir).unwrap();
        std::fs::create_dir_all(&pets_dir).unwrap();
        std::fs::create_dir_all(&html_admin_dir).unwrap();

        let cfg_path = admin_dir.join("config.json");
        std::fs::write(
            &cfg_path,
            r#"{
                "savedLocationsPageSize": 2,
                "petFoodIds": [2515],
                "petSummonIds": [2375],
                "heroWeaponIds": [6611],
                "nonPlayerCasArmorIds": [410]
            }"#,
        )
        .unwrap();
        std::fs::write(pets_dir.join("c4-gear.json"), r#"{"gear":{"2505":{}}}"#).unwrap();
        std::fs::write(html_admin_dir.join("main.html"), "<html><body>AdminV1</body></html>").unwrap();
        std::fs::write(html_dir.join("7070.html"), "<html><body>ClassV1</body></html>").unwrap();
        refresh_admin_assets_from_disk(&data_dir);

        assert_eq!(
            resolve_admin_shop_items_from(&data_dir, &runtime.world_data, "pet-food"),
            Some(vec![2515])
        );
        assert_eq!(
            resolve_admin_shop_items_from(&data_dir, &runtime.world_data, "pet-summons"),
            Some(vec![2375])
        );
        assert_eq!(
            resolve_admin_shop_items_from(&data_dir, &runtime.world_data, "weapon-hero"),
            Some(vec![6611])
        );
        assert_eq!(
            resolve_admin_shop_items_from(&data_dir, &runtime.world_data, "pet-equipment"),
            Some(vec![2505])
        );
        assert_eq!(
            load_admin_html_live(&data_dir, &runtime.world_data, "7070").as_deref(),
            Some("<html><body>ClassV1</body></html>")
        );

        // Verify savedLocationsPageSize=2 takes effect live in render_saved_locations.
        {
            let mut state = runtime.state.lock().unwrap();
            state.sim.config.data_dir = data_dir.clone();
            let p1 = spawn_player(&runtime, &mut state, 1, "loc_hot", "LocHot", 0, 20, 100, 100, 0);
            for i in 0..3 {
                runtime
                    .store
                    .lock()
                    .unwrap()
                    .save_location(p1, &format!("Spot{i}"), 100, 100, 0, 0)
                    .unwrap();
            }
            let mut out = Vec::new();
            render_saved_locations(&runtime, &mut state, 1, p1, 0, "", &mut out);
            let (_, html) = decode_npc_html(packets_for(&out, 1).iter().find(|p| p[0] == 0x0f).unwrap());
            assert!(html.contains("Page 1 / 2"), "expected 2 pages with pageSize=2, got: {html}");
        }

        // Invalid config.json preserves prior valid settings.
        for bad_json in [
            r#"{"savedLocationsPageSize":0,"petFoodIds":[],"petSummonIds":[],"heroWeaponIds":[],"nonPlayerCasArmorIds":[]}"#,
            r#"{"savedLocationsPageSize":51,"petFoodIds":[],"petSummonIds":[],"heroWeaponIds":[],"nonPlayerCasArmorIds":[]}"#,
            r#"{"savedLocationsPageSize":2,"petFoodIds":[],"petSummonIds":[],"heroWeaponIds":[],"nonPlayerCasArmorIds":[],"extra":1}"#,
        ] {
            std::fs::write(&cfg_path, bad_json).unwrap();
            refresh_admin_assets_from_disk(&data_dir);
            assert_eq!(admin_config_for(&data_dir).saved_locations_page_size, 2);
        }

        // Removing Html/Admin/ must NOT drop cached Html/7070.html; updating or deleting 7070.html works cleanly.
        std::fs::remove_dir_all(&html_admin_dir).unwrap();
        std::fs::write(html_dir.join("7070.html"), "<html><body>ClassV2</body></html>").unwrap();
        refresh_admin_assets_from_disk(&data_dir);
        assert_eq!(
            load_admin_html_live(&data_dir, &runtime.world_data, "7070").as_deref(),
            Some("<html><body>ClassV2</body></html>")
        );
        std::fs::remove_file(html_dir.join("7070.html")).unwrap();
        refresh_admin_assets_from_disk(&data_dir);
        assert_eq!(
            load_admin_html_live(&data_dir, &runtime.world_data, "7070").as_deref(),
            runtime.world_data.html_pages.get("7070").map(String::as_str)
        );

        // Updating Pets/c4-gear.json updates pet-equipment live without restart.
        std::fs::write(pets_dir.join("c4-gear.json"), r#"{"gear":{"2506":{}}}"#).unwrap();
        refresh_admin_assets_from_disk(&data_dir);
        assert_eq!(
            resolve_admin_shop_items_from(&data_dir, &runtime.world_data, "pet-equipment"),
            Some(vec![2506])
        );
    }

    #[test]
    fn admin_shop_search_by_name_id_and_guards() {
        let (_tmp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let p1 = spawn_player(&runtime, &mut state, 1, "srch_user", "SearchHero", 0, 61, 100, 100, 0);

        // Negative control: rejected while .admin panel is closed.
        let mut out = Vec::new();
        runtime.on_html_link(&mut state, 1, "admin-shop-search 6580", &mut out);
        assert!(packets_for(&out, 1).iter().any(|p| p[0] == 0x25));
        assert!(!packets_for(&out, 1).iter().any(|p| p[0] == 0x11));

        open_admin_panel(&runtime.world_data, &mut state, 1, &mut out);

        // Empty / 1-char / unknown ID / overlong queries reply with Speak (0x4a) and do not open 0x11.
        let overlong = format!("admin-shop-search {}", "a".repeat(ADMIN_SHOP_SEARCH_MAX_LEN + 1));
        for cmd in [
            "admin-shop-search",
            "admin-shop-search a",
            "admin-shop-search 99999999",
            "admin-shop-search zzz_no_such_item_xyz",
            overlong.as_str(),
        ] {
            out.clear();
            runtime.on_html_link(&mut state, 1, cmd, &mut out);
            let pkts = packets_for(&out, 1);
            assert!(pkts.iter().any(|p| p[0] == 0x4a), "expected Speak feedback for {cmd}");
            assert!(!pkts.iter().any(|p| p[0] == 0x11), "must not open PurchaseList for {cmd}");
        }

        // Exact ID lookup opens PurchaseList with just that item at price=0, and buying succeeds.
        out.clear();
        runtime.on_html_link(&mut state, 1, "admin-shop-search 6580", &mut out);
        let pkt = packets_for(&out, 1)
            .into_iter()
            .find(|p| p[0] == 0x11)
            .expect("exact ID PurchaseList");
        let (list_id, rows) = decode_purchase_list_full_for_test(&pkt);
        assert_eq!(rows, vec![(6580, 0, 0)]);

        out.clear();
        runtime.on_purchase(
            &mut state,
            1,
            Some(l2_c4_protocol::game_requests::PurchaseRequest {
                list_id,
                items_flat: vec![6580, 1],
            }),
            &mut out,
        );
        assert!(packets_for(&out, 1).iter().any(|p| p[0] == 0x1b));
        assert!(
            runtime
                .store
                .lock()
                .unwrap()
                .character_by_id(p1)
                .unwrap()
                .items
                .iter()
                .any(|i| i.self_id == 6580)
        );

        // Name ranking puts exact match first, prefix next, substring later (case-insensitive).
        out.clear();
        runtime.on_html_link(&mut state, 1, "admin-shop-search saber", &mut out);
        let pkt = packets_for(&out, 1)
            .into_iter()
            .find(|p| p[0] == 0x11)
            .expect("name search PurchaseList");
        let (_, rows) = decode_purchase_list_full_for_test(&pkt);
        assert_eq!(rows[0].0, 123, "exact match Saber (123) must be ranked first");
        assert!(rows.len() > 1 && rows.iter().all(|&(_, ench, price)| ench == 0 && price == 0));

        // Multi-word name search works cleanly.
        out.clear();
        runtime.on_html_link(&mut state, 1, "admin-shop-search Tallum Blade*Dark", &mut out);
        let pkt = packets_for(&out, 1)
            .into_iter()
            .find(|p| p[0] == 0x11)
            .expect("multi-word search PurchaseList");
        let (_, rows) = decode_purchase_list_full_for_test(&pkt);
        assert_eq!(rows, vec![(6580, 0, 0)]);

        // Broad query caps PurchaseList at ADMIN_SHOP_SEARCH_LIMIT and emits Speak notice.
        out.clear();
        runtime.on_html_link(&mut state, 1, "admin-shop-search sword", &mut out);
        let pkts = packets_for(&out, 1);
        let pkt = pkts.iter().find(|p| p[0] == 0x11).expect("broad search PurchaseList");
        let (_, rows) = decode_purchase_list_full_for_test(pkt);
        assert_eq!(rows.len(), ADMIN_SHOP_SEARCH_LIMIT);
        assert!(pkts.iter().any(|p| p[0] == 0x4a), "expected truncation Speak notice");
    }

    #[test]
    fn admin_asset_watcher_reloads_on_real_fs_events_and_shuts_down_cleanly() {
        let (tmp, runtime) = setup_runtime();
        let data_dir = tmp.path.join("watched_admin_data");
        let admin_dir = data_dir.join("Admin");
        let pets_dir = data_dir.join("Pets");
        let html_dir = data_dir.join("Html");
        let html_admin_dir = html_dir.join("Admin");
        std::fs::create_dir_all(&admin_dir).unwrap();
        std::fs::create_dir_all(&pets_dir).unwrap();
        std::fs::create_dir_all(&html_admin_dir).unwrap();
        // Intentionally leave Admin/Shop absent at startup to verify dynamic directory watching.

        let mut watcher = AdminAssetWatcher::spawn(data_dir.clone()).expect("spawn watcher");

        let wait_until = |desc: &str, mut pred: Box<dyn FnMut() -> bool>| {
            let deadline = Instant::now() + Duration::from_secs(4);
            while Instant::now() < deadline {
                if pred() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            panic!("timed out waiting for admin watcher reload: {desc}");
        };

        // 1. Atomic write (tmp + rename) to buffs.json updates duration and profile live.
        let buffs_tmp = admin_dir.join(".buffs.json.tmp");
        std::fs::write(
            &buffs_tmp,
            r#"{"durationMs":45000,"defaultProfile":"p","servitorProfile":"p","profiles":{"p":[[1204,2]]},"classGroups":[]}"#,
        )
        .unwrap();
        std::fs::rename(&buffs_tmp, admin_dir.join("buffs.json")).unwrap();
        let d1 = data_dir.clone();
        wait_until("buffs.json atomic rename", Box::new(move || admin_buff_config_for(&d1).duration_ms == 45_000));

        // 2. config.json updates savedLocationsPageSize live.
        std::fs::write(
            admin_dir.join("config.json"),
            r#"{"savedLocationsPageSize":3,"petFoodIds":[2515],"petSummonIds":[2375],"heroWeaponIds":[6611],"nonPlayerCasArmorIds":[410]}"#,
        )
        .unwrap();
        let d2 = data_dir.clone();
        wait_until("config.json update", Box::new(move || admin_config_for(&d2).saved_locations_page_size == 3));

        // 3. Pets/c4-gear.json updates pet-equipment live.
        std::fs::write(pets_dir.join("c4-gear.json"), r#"{"gear":{"2505":{}}}"#).unwrap();
        let d3 = data_dir.clone();
        let wd3 = Arc::clone(&runtime.world_data);
        wait_until(
            "Pets/c4-gear.json update",
            Box::new(move || resolve_admin_shop_items_from(&d3, &wd3, "pet-equipment") == Some(vec![2505])),
        );

        // 4. Html/Admin/*.html and Html/7070.html update live.
        std::fs::write(html_admin_dir.join("main.html"), "<html><body>WatchAdmin</body></html>").unwrap();
        std::fs::write(html_dir.join("7070.html"), "<html><body>Watch7070</body></html>").unwrap();
        let d4 = data_dir.clone();
        let wd4 = Arc::clone(&runtime.world_data);
        wait_until(
            "Html/Admin/main.html & Html/7070.html",
            Box::new(move || {
                load_admin_html_live(&d4, &wd4, "Admin/main").as_deref()
                    == Some("<html><body>WatchAdmin</body></html>")
                    && load_admin_html_live(&d4, &wd4, "7070").as_deref()
                        == Some("<html><body>Watch7070</body></html>")
            }),
        );

        // 5. Creating Admin/Shop/shop.json AFTER watcher startup triggers dynamic rewatch and reload.
        let shop_dir = admin_dir.join("Shop");
        std::fs::create_dir_all(&shop_dir).unwrap();
        std::fs::write(shop_dir.join("shop.json"), r#"{"watch-test":{"enchant":5,"items":[5233]}}"#).unwrap();
        let d5 = data_dir;
        let wd5 = Arc::clone(&runtime.world_data);
        wait_until(
            "newly created Admin/Shop/shop.json",
            Box::new(move || resolve_admin_shop_listing_from(&d5, &wd5, "watch-test") == Some((vec![5233], 5))),
        );

        // Burst writes right before stop() must not delay shutdown behind queued reloads.
        for i in 0..50 {
            let _ = std::fs::write(
                shop_dir.join("shop.json"),
                format!(r#"{{"watch-test":{{"enchant":5,"items":[5233]}},"seq":{i}}}"#),
            );
        }
        // Clean shutdown drops watches and joins thread promptly.
        let stop_start = Instant::now();
        watcher.stop();
        assert!(stop_start.elapsed() < Duration::from_secs(2), "watcher stop took too long");
    }

    #[test]
    fn admin_reload_bypass_forces_refresh_and_guards_access() {
        let (tmp, runtime) = setup_runtime();
        let data_dir = tmp.path.join("manual_reload_data");
        let admin_dir = data_dir.join("Admin");
        std::fs::create_dir_all(&admin_dir).unwrap();
        std::fs::write(
            admin_dir.join("config.json"),
            r#"{"savedLocationsPageSize":4,"petFoodIds":[],"petSummonIds":[],"heroWeaponIds":[],"nonPlayerCasArmorIds":[]}"#,
        )
        .unwrap();

        let mut state = runtime.state.lock().unwrap();
        state.sim.config.data_dir = data_dir.clone();
        let _p1 = spawn_player(&runtime, &mut state, 1, "rel_user", "RelHero", 0, 20, 100, 100, 0);

        // Negative control: rejected when .admin panel is closed.
        let mut out = Vec::new();
        runtime.on_html_link(&mut state, 1, "admin-reload", &mut out);
        assert!(packets_for(&out, 1).iter().any(|p| p[0] == 0x25));
        assert_eq!(admin_config_for(&data_dir).saved_locations_page_size, 8);

        // Positive control: schedules async reload once .admin is open and replies with Speak (0x4a).
        open_admin_panel(&runtime.world_data, &mut state, 1, &mut out);
        let decode_speak_text = |pkt: &[u8]| -> String {
            let mut r = l2_c4_protocol::wire::PacketReader::new(pkt);
            let _ = r.read_d();
            let _ = r.read_d();
            let _ = r.read_s();
            r.read_s().unwrap_or_default()
        };
        out.clear();
        runtime.on_html_link(&mut state, 1, "admin-reload", &mut out);
        let first_text = packets_for(&out, 1)
            .into_iter()
            .find(|p| p[0] == 0x4a)
            .map(|p| decode_speak_text(&p))
            .unwrap_or_default();
        assert!(
            first_text.contains("scheduled"),
            "expected scheduled notice, got {first_text:?}"
        );

        // Immediate repeat is rate-limited without stalling WorldState.
        out.clear();
        runtime.on_html_link(&mut state, 1, "admin-reload", &mut out);
        let repeat_text = packets_for(&out, 1)
            .into_iter()
            .find(|p| p[0] == 0x4a)
            .map(|p| decode_speak_text(&p))
            .unwrap_or_default();
        assert!(
            repeat_text.contains("already requested"),
            "expected cooldown notice, got {repeat_text:?}"
        );
        drop(state);

        let deadline = Instant::now() + Duration::from_secs(3);
        while admin_config_for(&data_dir).saved_locations_page_size != 4 {
            assert!(
                Instant::now() < deadline,
                "timed out waiting for async admin-reload"
            );
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn should_reread_asset_gates_stale_unchanged_signatures() {
        let now = SystemTime::now();
        let old = now - Duration::from_secs(10);
        let fresh = now - Duration::from_secs(1);
        let future = now + Duration::from_secs(5);
        assert!(should_reread_asset(None, (Some(old), 100), now));
        assert!(should_reread_asset(Some((Some(old), 99)), (Some(old), 100), now));
        assert!(should_reread_asset(Some((Some(old), 100)), (Some(fresh), 100), now));
        assert!(!should_reread_asset(Some((Some(old), 100)), (Some(old), 100), now));
        assert!(should_reread_asset(Some((Some(fresh), 100)), (Some(fresh), 100), now));
        assert!(should_reread_asset(Some((Some(future), 100)), (Some(future), 100), now));
        assert!(should_reread_asset(Some((None, 100)), (None, 100), now));
        assert!(!should_reread_asset(
            Some((Some(now - HOT_RELOAD_RECHECK_WINDOW), 100)),
            (Some(now - HOT_RELOAD_RECHECK_WINDOW), 100),
            now
        ));
    }

    #[test]
    fn admin_give_set_grants_full_set_and_guards_access() {
        let (_tmp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let p1 = spawn_player(&runtime, &mut state, 1, "set_user", "SetHero", 0, 1, 100, 100, 0);

        // Negative control: rejected without open .admin panel.
        let mut out = Vec::new();
        runtime.on_html_link(&mut state, 1, "admin-give-set 42", &mut out);
        assert!(packets_for(&out, 1).iter().any(|p| p[0] == 0x25));
        assert!(runtime.store.lock().unwrap().character_by_id(p1).unwrap().items.iter().all(|i| i.self_id != 6373));

        // Open .admin panel; out-of-range index fails cleanly.
        open_admin_panel(&runtime.world_data, &mut state, 1, &mut out);
        out.clear();
        runtime.on_html_link(&mut state, 1, "admin-give-set 9999", &mut out);
        assert!(packets_for(&out, 1).iter().any(|p| p[0] == 0x25));

        // Positive control: Imperial Crusader Set (index 42) grants all 6 pieces incl. shield.
        out.clear();
        runtime.on_html_link(&mut state, 1, "admin-give-set 42", &mut out);
        let held: HashSet<u32> = runtime
            .store
            .lock()
            .unwrap()
            .character_by_id(p1)
            .unwrap()
            .items
            .iter()
            .map(|i| i.self_id)
            .collect();
        for expected_id in [6373, 6374, 6375, 6376, 6377, 6378] {
            assert!(held.contains(&expected_id), "missing piece {expected_id} from set 42");
        }
    }

}
