#![forbid(unsafe_code)]
//! Permanent, deterministic Chronicle 4 completeness & fidelity audit (`--c4-true-audit`).
//!
//! Runs 6 independent, uncheated audits directly against the live repository and crates:
//! 1. `items_catalog` — `data/Items/**` + Grand Boss overlay vs `c4-full-item-snapshot.json` (7,849 items)
//! 2. `quests_and_npcs` — `DISABLED_QUEST_REASONS` + every quest NPC/mob template & spawn presence
//! 3. `active_skills_coverage` — `data/Skills/Active/active.json` vs `l2_skills_core::skill_rules_data::RULES`
//! 4. `html_bypass_integrity` — every `.htm`/`.html` under `data/Html/**` bypass verb & `html <path>` target
//! 5. `town_npc_counter_geodata` — real `.l2j` geodata + `l2_hot_combat_core::TALK_RANGE` across peaceful town service NPCs
//! 6. `bot_all_classes_skill_legality` — all 89 C4 classes × 11 levels skill selection legality sweep

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use l2_geodata_core::{
    region_x_of, region_y_of, DynamicBarriers, GeodataWorld, WalkStraightOutcome,
};
use l2_hot_combat_core::{distance_2d, effective_range, TALK_RANGE};
use l2_quest_core::registry::DISABLED_QUEST_REASONS;
use l2_quest_core::{
    beginner_defs, declarative, forest_watch, low_level_defs, mid_quest, recipe_contract,
    recipe_quests_a, recipe_quests_s, scripted, second_prof,
};
use l2_skills_core::skill_rules::resolve_rule;
use l2_skills_core::skill_rules_data::RULES;
use serde::Serialize;
use serde_json::Value;

const ITEM_SNAPSHOT_REL: &str = "verification/c4/data-audit/c4-full-item-snapshot.json";
const GRAND_BOSS_REL: &str = "data/RaidBoss/c4_grand_bosses.json";
const NPC_DIALOG_RS_REL: &str = "crates/l2-server/src/game_server/npc_dialog.rs";
const BOT_VISIBILITY_RS_REL: &str = "crates/l2-server/src/game_server/bots/bot_visibility.rs";

const PLAYER_COLLISION_RADIUS: f64 = 8.0;
const BOT_AUDIT_LEVELS: &[i32] = &[1, 10, 20, 30, 39, 40, 52, 60, 70, 76, 78];
const LONG_REUSE_THRESHOLD_MS: f64 = 20_000.0;

/// C4 first-profession branch map (`starter_class -> [first_prof_classes]`).
const FIRST_PROFESSION_OPTIONS: &[(u32, &[u32])] = &[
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

/// C4 second-profession branch map (`first_class -> [second_prof_classes]`).
const SECOND_PROFESSION_OPTIONS: &[(u32, &[u32])] = &[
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

/// Dynamic runtime spawns injected by `data_loader.rs` outside static `data/Npcs/Spawns/*.json`.
const DYNAMIC_RUNTIME_SPAWNS: &[(i32, &str, &str, &str, i32, i32, i32)] = &[
    (8275, "Tatiana", "Gatekeeper", "Teleporter", 147_966, -55_228, -2_728),
    (8320, "Ilyana", "Gatekeeper", "Teleporter", 43_824, -47_664, -792),
    (8256, "Leon", "Trader", "Merchant", 148_832, -58_960, -2_968),
    (8300, "Drumond", "Trader", "Merchant", 44_692, -47_312, -792),
    (8095, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", -41_564, 209_356, -5_088),
    (8103, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", -41_571, 210_126, -5_080),
    (8096, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", 45_248, 124_352, -5_408),
    (8104, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", 45_280, 123_504, -5_408),
    (8097, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", 110_848, 174_016, -5_432),
    (8105, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", 111_600, 174_016, -5_432),
    (8098, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", -22_224, 77_376, -5_168),
    (8106, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", -21_392, 77_376, -5_168),
    (8099, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", -52_784, 79_104, -4_736),
    (8107, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", -51_920, 79_104, -4_736),
    (8100, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", 117_872, 132_800, -4_824),
    (8108, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", 118_640, 132_800, -4_824),
    (8101, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", 171_936, -17_600, -4_899),
    (8109, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", 172_672, -17_600, -4_897),
    (8102, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", 82_688, 209_216, -5_437),
    (8110, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", 83_440, 209_216, -5_440),
    (8114, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", 42_590, 143_933, -5_376),
    (8120, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", 43_375, 143_937, -5_376),
    (8115, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", 45_800, 170_296, -4_976),
    (8121, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", 46_578, 170_304, -4_976),
    (8116, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", 77_250, 78_388, -5_120),
    (8122, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", 78_055, 78_405, -5_120),
    (8117, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", 140_052, 79_682, -5_424),
    (8123, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", 140_771, 79_682, -5_424),
    (8118, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", -19_847, 13_500, -4_896),
    (8124, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", -19_085, 13_504, -4_896),
    (8119, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", 113_505, 84_534, -6_536),
    (8125, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", 114_286, 84_543, -6_536),
    (90_002, "Surveyor Mara", "Surveyor", "Npc", 174_126, 54_022, -4_368),
];

const SEAL_MANAGED_NPC_IDS: &[i32] = &[8092, 8093, 8094, 8111, 8112, 8113, 8126];

const TEMPLE_PRIEST_IDS: &[i32] = &[
    7022, 7037, 7375, 7030, 7289, 7293, 7031, 7032, 7036, 7067, 7068, 7070, 7116, 7117, 7118,
    7119, 7120, 7473, 7188, 7191, 7680, 7857, 7858, 7859, 7860, 7861,
];

/// Fallback canonical `BypassCommand` verb list if `npc_dialog.rs` is unavailable.
const FALLBACK_BYPASS_VERBS: &[&str] = &[
    "html",
    "quest",
    "buy-shop",
    "sell-shop",
    "warehouse",
    "multisell",
    "gatekeeper-teleport",
    "gatekeeper-quest",
    "diamond-exchange",
    "cruma-tower-teleport",
    "seven-signs-dungeon-teleport",
    "admin-set-level",
    "admin-give-adena",
    "admin-give-sp",
    "admin-teleport",
    "admin-spawn",
    "admin-teleport-random",
    "admin-saved-locations",
    "admin-shop",
    "admin-full-buff",
    "admin-give-item",
    "admin-grant-noblesse",
    "admin-settle-olympiad",
    "admin-pet-level",
    "admin-castle-owner",
    "change-class",
    "clan",
    "clan-hall",
    "castle-siege",
    "castle-chamberlain",
    "castle-mass-tp",
    "manor",
    "seven-signs",
    "arena",
    "fisherman",
    "rift",
    "olympiad",
    "henna",
    "henna-remove",
    "adventurer",
    "auto-class-master",
    "enchant-skill-list",
    "_bbshome",
    "_bbsgetfav",
    "_bbsaddfav",
    "_bbsloc",
    "_bbsclan",
    "_bbsmemo",
    "_bbsmail",
    "_bbsfriends",
    "admin-gm-duty",
    "petition-gm",
    "boat-buy-ticket",
    "admin-boat",
    "skill-learn",
    "subclass",
    "newbie_buff",
];

// ---------------------------------------------------------------------------
// Structured JSON Report Types
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemsCatalogAudit {
    pub ok: bool,
    pub violations: usize,
    pub snapshot_items: usize,
    pub local_unique_ids: usize,
    pub overlay_ids: usize,
    pub local_full_ids: usize,
    pub missing_items: usize,
    pub missing_stackable_in_data_items: usize,
    pub bad_stackable_values: usize,
    pub duplicate_ids: usize,
    pub duplicate_id_list: Vec<i64>,
    pub sample_missing_ids: Vec<i64>,
    pub sample_missing_stackable_ids: Vec<i64>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DisabledQuestEntry {
    pub quest_id: i32,
    pub reason: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuestsAndNpcsAudit {
    pub ok: bool,
    pub violations: usize,
    pub disabled_quests: usize,
    pub disabled_quest_entries: Vec<DisabledQuestEntry>,
    pub checked_quest_npcs: usize,
    pub checked_quest_mobs: usize,
    pub missing_npc_templates: Vec<i32>,
    pub unspawned_quest_npcs: Vec<i32>,
    pub missing_mob_templates: Vec<i32>,
    pub unspawned_quest_mobs: Vec<i32>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveSkillsCoverageAudit {
    pub ok: bool,
    pub violations: usize,
    pub total_active_skills: usize,
    pub explicit_rule_count: usize,
    pub total_unruled: usize,
    pub player_class_tree: usize,
    pub other_sub_2000: usize,
    pub item_skills_2000_3999: usize,
    pub mob_raid_skills_4000_plus: usize,
    pub sample_player_class_tree: Vec<i32>,
    pub sample_other_sub_2000: Vec<i32>,
    pub sample_item_skills_2000_3999: Vec<i32>,
    pub sample_mob_raid_skills_4000_plus: Vec<i32>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HtmlBypassViolation {
    pub file: String,
    pub kind: String,
    pub verb: String,
    pub link: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HtmlBypassIntegrityAudit {
    pub ok: bool,
    pub violations: usize,
    pub scanned_files: usize,
    pub indexed_html_pages: usize,
    pub total_bypass_links: usize,
    pub handled_verb_count: usize,
    pub unknown_verb_count: usize,
    pub broken_html_target_count: usize,
    pub issues: Vec<HtmlBypassViolation>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AnchorCounterCheck {
    pub label: String,
    pub npc_id: i32,
    pub npc_coords: [i32; 3],
    pub player_coords: [i32; 3],
    pub npc_radius: f64,
    pub distance_2d: f64,
    pub effective_talk_range: f64,
    pub player_cell_walkable: bool,
    pub reachable: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnreachableServiceNpc {
    pub npc_id: i32,
    pub name: String,
    pub title: String,
    pub kind: String,
    pub npc_coords: [i32; 3],
    pub npc_radius: f64,
    pub nearest_front_coords: Option<[i32; 3]>,
    pub nearest_front_dist: Option<f64>,
    pub effective_talk_range: f64,
    pub reason: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TownNpcCounterGeodataAudit {
    pub ok: bool,
    pub violations: usize,
    pub talk_range: f64,
    pub loaded_regions: usize,
    pub checked_service_npcs: usize,
    pub counter_separated_npcs: usize,
    pub unreachable_service_npcs: usize,
    pub anchor_checks: Vec<AnchorCounterCheck>,
    pub sample_unreachable: Vec<UnreachableServiceNpc>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BotSelectorGuards {
    pub inspected_source: bool,
    pub filters_undead_only: bool,
    pub filters_elemental_seeds: bool,
    pub filters_semantic_item_consume: bool,
    pub filters_level_item_consume: bool,
    pub filters_item_consume: bool,
    pub filters_long_reuse: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BotSkillLegalityViolation {
    pub class_id: u32,
    pub level: i32,
    pub skill_id: i32,
    pub skill_name: String,
    pub reuse_ms: f64,
    pub reasons: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BotClassSkillLegalityAudit {
    pub ok: bool,
    pub violations: usize,
    pub classes_audited: usize,
    pub levels_per_class: usize,
    pub pairs_checked: usize,
    pub guards: BotSelectorGuards,
    pub by_reason: BTreeMap<String, usize>,
    pub sample_violations: Vec<BotSkillLegalityViolation>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrueC4AuditReport {
    pub ok: bool,
    pub total_violations: usize,
    pub failing_sections: usize,
    pub items_catalog: ItemsCatalogAudit,
    pub quests_and_npcs: QuestsAndNpcsAudit,
    pub active_skills_coverage: ActiveSkillsCoverageAudit,
    pub html_bypass_integrity: HtmlBypassIntegrityAudit,
    pub town_npc_counter_geodata: TownNpcCounterGeodataAudit,
    pub bot_all_classes_skill_legality: BotClassSkillLegalityAudit,
}

// ---------------------------------------------------------------------------
// Public Entry Point & Formatting
// ---------------------------------------------------------------------------

pub fn run_true_c4_audit(repo_root: &Path, data_dir: &Path) -> Result<TrueC4AuditReport, String> {
    let items_catalog = audit_items_catalog(repo_root, data_dir)?;
    let quests_and_npcs = audit_quests_and_npcs(data_dir)?;
    let active_skills_coverage = audit_active_skills_coverage(data_dir)?;
    let html_bypass_integrity = audit_html_bypass_integrity(repo_root, data_dir)?;
    let town_npc_counter_geodata = audit_town_npc_counter_geodata(data_dir)?;
    let bot_all_classes_skill_legality = audit_bot_all_classes_skill_legality(repo_root, data_dir)?;

    let section_counts = [
        items_catalog.violations,
        quests_and_npcs.violations,
        active_skills_coverage.violations,
        html_bypass_integrity.violations,
        town_npc_counter_geodata.violations,
        bot_all_classes_skill_legality.violations,
    ];
    let total_violations: usize = section_counts.iter().sum();
    let failing_sections = section_counts.iter().filter(|&&c| c > 0).count();

    Ok(TrueC4AuditReport {
        ok: total_violations == 0,
        total_violations,
        failing_sections,
        items_catalog,
        quests_and_npcs,
        active_skills_coverage,
        html_bypass_integrity,
        town_npc_counter_geodata,
        bot_all_classes_skill_legality,
    })
}

pub fn format_true_c4_audit_human(r: &TrueC4AuditReport) -> String {
    let mut out = String::new();
    let status = if r.ok { "PASS" } else { "FAIL" };
    let _ = writeln!(
        out,
        "=== True C4 Completeness & Fidelity Audit: {status} ({} total violation(s), {}/6 sections failing) ===",
        r.total_violations, r.failing_sections
    );
    let _ = writeln!(
        out,
        "{:<34} {:<6} {:>10}  Details",
        "Section", "Status", "Violations"
    );
    let _ = writeln!(out, "{}", "-".repeat(108));

    let badge = |ok: bool| if ok { "PASS" } else { "FAIL" };

    let ic = &r.items_catalog;
    let _ = writeln!(
        out,
        "{:<34} {:<6} {:>10}  snapshot={} local={} (+{} overlay) missing={} missing_stackable={} dup={}",
        "1. items_catalog",
        badge(ic.ok),
        ic.violations,
        ic.snapshot_items,
        ic.local_unique_ids,
        ic.overlay_ids,
        ic.missing_items,
        ic.missing_stackable_in_data_items,
        ic.duplicate_ids,
    );

    let qn = &r.quests_and_npcs;
    let _ = writeln!(
        out,
        "{:<34} {:<6} {:>10}  disabled_quests={} missing_npc_tpl={} unspawned_npcs={} missing_mob_tpl={} unspawned_mobs={}",
        "2. quests_and_npcs",
        badge(qn.ok),
        qn.violations,
        qn.disabled_quests,
        qn.missing_npc_templates.len(),
        qn.unspawned_quest_npcs.len(),
        qn.missing_mob_templates.len(),
        qn.unspawned_quest_mobs.len(),
    );

    let sk = &r.active_skills_coverage;
    let _ = writeln!(
        out,
        "{:<34} {:<6} {:>10}  active={} rules={} unruled={} (tree={} sub2k={} item={} mob4k+={})",
        "3. active_skills_coverage",
        badge(sk.ok),
        sk.violations,
        sk.total_active_skills,
        sk.explicit_rule_count,
        sk.total_unruled,
        sk.player_class_tree,
        sk.other_sub_2000,
        sk.item_skills_2000_3999,
        sk.mob_raid_skills_4000_plus,
    );

    let hb = &r.html_bypass_integrity;
    let _ = writeln!(
        out,
        "{:<34} {:<6} {:>10}  files={} pages={} links={} unknown_verbs={} broken_html={}",
        "4. html_bypass_integrity",
        badge(hb.ok),
        hb.violations,
        hb.scanned_files,
        hb.indexed_html_pages,
        hb.total_bypass_links,
        hb.unknown_verb_count,
        hb.broken_html_target_count,
    );

    let geo = &r.town_npc_counter_geodata;
    let anchors_failed = geo.anchor_checks.iter().filter(|a| !a.reachable).count();
    let _ = writeln!(
        out,
        "{:<34} {:<6} {:>10}  TALK_RANGE={:.1} regions={} service_npcs={} counters={} unreachable={} anchors_failed={}/{}",
        "5. town_npc_counter_geodata",
        badge(geo.ok),
        geo.violations,
        geo.talk_range,
        geo.loaded_regions,
        geo.checked_service_npcs,
        geo.counter_separated_npcs,
        geo.unreachable_service_npcs,
        anchors_failed,
        geo.anchor_checks.len(),
    );

    let bot = &r.bot_all_classes_skill_legality;
    let _ = writeln!(
        out,
        "{:<34} {:<6} {:>10}  classes={} pairs={} guards(undead={},seed={},item={},reuse={}) reasons={:?}",
        "6. bot_all_classes_skill_legality",
        badge(bot.ok),
        bot.violations,
        bot.classes_audited,
        bot.pairs_checked,
        bot.guards.filters_undead_only,
        bot.guards.filters_elemental_seeds,
        bot.guards.filters_item_consume,
        bot.guards.filters_long_reuse,
        bot.by_reason,
    );

    if !geo.anchor_checks.is_empty() {
        let _ = writeln!(out, "\nCounter anchor checks (TALK_RANGE = {:.1}):", geo.talk_range);
        for a in &geo.anchor_checks {
            let _ = writeln!(
                out,
                "  [{}] {} (id={}, r={:.0}): dist={:.2}u vs effective_range={:.2}u (walkable={})",
                badge(a.reachable),
                a.label,
                a.npc_id,
                a.npc_radius,
                a.distance_2d,
                a.effective_talk_range,
                a.player_cell_walkable,
            );
        }
    }

    if !hb.issues.is_empty() {
        let _ = writeln!(out, "\nHTML bypass violations (showing up to 15 of {}):", hb.issues.len());
        for issue in hb.issues.iter().take(15) {
            let _ = writeln!(
                out,
                "  - {} [{}] verb='{}' link='{}'",
                issue.file, issue.kind, issue.verb, issue.link
            );
        }
    }

    if !bot.sample_violations.is_empty() {
        let _ = writeln!(
            out,
            "\nBot skill legality sample violations (showing up to 15 of {}):",
            bot.violations
        );
        for v in bot.sample_violations.iter().take(15) {
            let _ = writeln!(
                out,
                "  - class={} lv={} selected {} ({}, reuse={}ms): {:?}",
                v.class_id, v.level, v.skill_id, v.skill_name, v.reuse_ms, v.reasons
            );
        }
    }

    out
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn read_json_value(path: &Path) -> Result<Value, String> {
    let raw = fs::read_to_string(path)
        .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    serde_json::from_str(&raw).map_err(|e| format!("failed to parse {}: {e}", path.display()))
}

fn parent_profession_class(class_id: u32) -> Option<u32> {
    if let Some(route) = l2_quest_core::third_profession::ROUTES
        .iter()
        .find(|route| u32::try_from(route.class_id).ok() == Some(class_id))
    {
        return u32::try_from(route.parent_class_id).ok();
    }
    for &(parent, options) in SECOND_PROFESSION_OPTIONS {
        if options.contains(&class_id) {
            return Some(parent);
        }
    }
    for &(starter, options) in FIRST_PROFESSION_OPTIONS {
        if options.contains(&class_id) {
            return Some(starter);
        }
    }
    None
}

fn class_lineage(class_id: u32) -> Vec<u32> {
    let mut chain = vec![class_id];
    let mut cur = class_id;
    for _ in 0..3 {
        match parent_profession_class(cur) {
            Some(parent) if !chain.contains(&parent) => {
                chain.push(parent);
                cur = parent;
            }
            _ => break,
        }
    }
    chain.reverse();
    chain
}

// ---------------------------------------------------------------------------
// Audit 1: items_catalog
// ---------------------------------------------------------------------------

fn audit_items_catalog(repo_root: &Path, data_dir: &Path) -> Result<ItemsCatalogAudit, String> {
    let snap_path = repo_root.join(ITEM_SNAPSHOT_REL);
    let snap_doc = read_json_value(&snap_path)?;
    let snap_items = snap_doc
        .get("items")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("{} missing 'items' array", snap_path.display()))?;

    let mut snap_ids: BTreeSet<i64> = BTreeSet::new();
    for row in snap_items {
        if let Some(id) = row.get("id").and_then(Value::as_i64) {
            snap_ids.insert(id);
        }
    }

    let mut first_row_by_id: BTreeMap<i64, Value> = BTreeMap::new();
    let mut dup_ids: BTreeSet<i64> = BTreeSet::new();

    for sub in ["Armors", "Weapons", "Others"] {
        let dir = data_dir.join("Items").join(sub);
        if !dir.is_dir() {
            continue;
        }
        let mut names: Vec<String> = fs::read_dir(&dir)
            .map_err(|e| format!("failed to read {}: {e}", dir.display()))?
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".json") && !n.starts_with('.'))
            .collect();
        names.sort_by(|a, b| {
            u8::from(a.starts_with("c4_"))
                .cmp(&u8::from(b.starts_with("c4_")))
                .then_with(|| a.cmp(b))
        });
        for name in names {
            let doc = read_json_value(&dir.join(&name))?;
            if let Some(arr) = doc.as_array() {
                for row in arr {
                    if let Some(sid) = row.get("selfId").and_then(Value::as_i64) {
                        match first_row_by_id.entry(sid) {
                            std::collections::btree_map::Entry::Occupied(_) => {
                                dup_ids.insert(sid);
                            }
                            std::collections::btree_map::Entry::Vacant(v) => {
                                v.insert(row.clone());
                            }
                        }
                    }
                }
            }
        }
    }

    let mut missing_stackable_ids = Vec::new();
    let mut bad_stackable_values = 0usize;
    for (&sid, row) in &first_row_by_id {
        match row
            .get("etc")
            .and_then(Value::as_object)
            .and_then(|etc| etc.get("stackable"))
        {
            None => missing_stackable_ids.push(sid),
            Some(Value::Bool(_)) => {}
            Some(_) => bad_stackable_values += 1,
        }
    }

    let mut full_ids: BTreeSet<i64> = first_row_by_id.keys().copied().collect();
    let mut overlay_ids = 0usize;
    let gb_path = data_dir.join("RaidBoss").join("c4_grand_bosses.json");
    let gb_path = if gb_path.is_file() {
        gb_path
    } else {
        repo_root.join(GRAND_BOSS_REL)
    };
    if gb_path.is_file() {
        let gb_doc = read_json_value(&gb_path)?;
        if let Some(items) = gb_doc.get("items").and_then(Value::as_array) {
            for item in items {
                if let Some(sid) = item.get("selfId").and_then(Value::as_i64)
                    && full_ids.insert(sid)
                {
                    overlay_ids += 1;
                }
            }
        }
    }

    let missing_ids: Vec<i64> = snap_ids
        .iter()
        .copied()
        .filter(|id| !full_ids.contains(id))
        .collect();

    let missing_items = missing_ids.len();
    let missing_stackable_in_data_items = missing_stackable_ids.len();
    let duplicate_ids = dup_ids.len();
    let violations =
        missing_items + missing_stackable_in_data_items + bad_stackable_values + duplicate_ids;

    Ok(ItemsCatalogAudit {
        ok: violations == 0,
        violations,
        snapshot_items: snap_ids.len(),
        local_unique_ids: first_row_by_id.len(),
        overlay_ids,
        local_full_ids: full_ids.len(),
        missing_items,
        missing_stackable_in_data_items,
        bad_stackable_values,
        duplicate_ids,
        duplicate_id_list: dup_ids.into_iter().collect(),
        sample_missing_ids: missing_ids.into_iter().take(25).collect(),
        sample_missing_stackable_ids: missing_stackable_ids.into_iter().take(25).collect(),
    })
}

// ---------------------------------------------------------------------------
// Audit 2: quests_and_npcs
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct NpcTemplateInfo {
    name: String,
    title: String,
    kind: String,
    hostile: bool,
    radius: f64,
}

#[derive(Clone, Debug)]
struct NpcSpawnEntry {
    self_id: i32,
    x: i32,
    y: i32,
    z: i32,
    head: i32,
}

fn load_all_npc_templates(data_dir: &Path) -> Result<BTreeMap<i32, NpcTemplateInfo>, String> {
    let mut out = BTreeMap::new();
    let npcs_dir = data_dir.join("Npcs");
    let mut paths = Vec::new();
    for entry in fs::read_dir(&npcs_dir)
        .map_err(|e| format!("failed to read {}: {e}", npcs_dir.display()))?
    {
        let entry = entry.map_err(|e| format!("dir entry {}: {e}", npcs_dir.display()))?;
        let p = entry.path();
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if p.extension().and_then(|e| e.to_str()) == Some("json")
            && !name.starts_with('.')
            && !matches!(
                name,
                "ai.json"
                    | "aggro-ranges.json"
                    | "wander-exclusions.json"
                    | "c4_goddard_rune_source.json"
            )
            && !name.contains("shops")
        {
            paths.push(p);
        }
    }
    paths.sort();

    let insert_row = |map: &mut BTreeMap<i32, NpcTemplateInfo>, row: &Value| {
        let Some(sid) = row
            .get("selfId")
            .and_then(Value::as_i64)
            .and_then(|v| i32::try_from(v).ok())
        else {
            return;
        };
        let tmpl = row.get("template");
        let name = tmpl
            .and_then(|t| t.get("name"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let title = tmpl
            .and_then(|t| t.get("title"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let kind = tmpl
            .and_then(|t| t.get("kind"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let hostile = tmpl
            .and_then(|t| t.get("hostile"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let radius = row
            .get("collision")
            .and_then(|c| c.get("radius"))
            .and_then(Value::as_f64)
            .filter(|r| r.is_finite() && *r > 0.0)
            .unwrap_or(8.0);
        map.insert(
            sid,
            NpcTemplateInfo {
                name,
                title,
                kind,
                hostile,
                radius,
            },
        );
    };

    for path in paths {
        let doc = read_json_value(&path)?;
        if let Some(arr) = doc.as_array() {
            for row in arr {
                insert_row(&mut out, row);
            }
        }
    }

    let quest_npcs_path = data_dir.join("Pets").join("c4-quest-npcs.json");
    if quest_npcs_path.is_file() {
        let doc = read_json_value(&quest_npcs_path)?;
        if let Some(arr) = doc.get("npcs").and_then(Value::as_array) {
            for row in arr {
                insert_row(&mut out, row);
            }
        }
    }

    let gb_path = data_dir.join("RaidBoss").join("c4_grand_bosses.json");
    if gb_path.is_file() {
        let doc = read_json_value(&gb_path)?;
        for key in ["bosses", "minions", "npcs"] {
            if let Some(arr) = doc.get(key).and_then(Value::as_array) {
                for row in arr {
                    insert_row(&mut out, row);
                }
            }
        }
    }

    for &(sid, name, title, kind, _, _, _) in DYNAMIC_RUNTIME_SPAWNS {
        out.entry(sid).or_insert_with(|| NpcTemplateInfo {
            name: name.to_string(),
            title: title.to_string(),
            kind: kind.to_string(),
            hostile: false,
            radius: 8.0,
        });
    }

    Ok(out)
}

fn load_all_npc_spawns(data_dir: &Path) -> Result<(Vec<NpcSpawnEntry>, BTreeSet<i32>), String> {
    let mut entries = Vec::new();
    let mut spawned_ids = BTreeSet::new();

    let spawns_dir = data_dir.join("Npcs").join("Spawns");
    if spawns_dir.is_dir() {
        let mut paths = Vec::new();
        for entry in fs::read_dir(&spawns_dir)
            .map_err(|e| format!("failed to read {}: {e}", spawns_dir.display()))?
        {
            let p = entry
                .map_err(|e| format!("dir entry {}: {e}", spawns_dir.display()))?
                .path();
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if p.extension().and_then(|e| e.to_str()) == Some("json") && !name.starts_with('.') {
                paths.push(p);
            }
        }
        paths.sort();

        for path in paths {
            let doc = read_json_value(&path)?;
            let Some(areas) = doc.as_array() else {
                continue;
            };
            for area in areas {
                let Some(spawns) = area.get("spawns").and_then(Value::as_array) else {
                    continue;
                };
                for sp in spawns {
                    let Some(sid) = sp
                        .get("selfId")
                        .and_then(Value::as_i64)
                        .and_then(|v| i32::try_from(v).ok())
                    else {
                        continue;
                    };
                    spawned_ids.insert(sid);
                    if let Some(coords) = sp.get("coords").and_then(Value::as_array) {
                        for c in coords {
                            let (Some(x), Some(y), Some(z)) = (
                                c.get("locX").and_then(Value::as_i64).and_then(|v| i32::try_from(v).ok()),
                                c.get("locY").and_then(Value::as_i64).and_then(|v| i32::try_from(v).ok()),
                                c.get("locZ").and_then(Value::as_i64).and_then(|v| i32::try_from(v).ok()),
                            ) else {
                                continue;
                            };
                            let head = c
                                .get("head")
                                .and_then(Value::as_i64)
                                .and_then(|v| i32::try_from(v).ok())
                                .unwrap_or(0);
                            entries.push(NpcSpawnEntry {
                                self_id: sid,
                                x,
                                y,
                                z,
                                head,
                            });
                        }
                    }
                }
            }
        }
    }

    // Castle services (Manor Managers, Chamberlains, Siege Heralds, etc.)
    let _ = load_castle_service_spawns(data_dir, &mut entries, &mut spawned_ids)?;

    // Seven Signs NPCs
    let _ = load_seven_signs_spawns(data_dir, &mut entries, &mut spawned_ids)?;

    // Grand Boss + minion + ambient spawns
    let _ = load_grand_boss_spawns(data_dir, &mut entries, &mut spawned_ids)?;

    // Group-leader minions (spawned dynamically with their leader in world)
    let minions_path = data_dir.join("Npcs").join("c4_group_leader_minions.json");
    if minions_path.is_file()
        && let Ok(doc) = read_json_value(&minions_path)
        && let Some(arr) = doc.as_array()
    {
        for row in arr {
            if let Some(sid) = row
                .get("selfId")
                .and_then(Value::as_i64)
                .and_then(|v| i32::try_from(v).ok())
            {
                spawned_ids.insert(sid);
            }
        }
    }

    for &(sid, _, _, _, x, y, z) in DYNAMIC_RUNTIME_SPAWNS {
        spawned_ids.insert(sid);
        entries.push(NpcSpawnEntry {
            self_id: sid,
            x,
            y,
            z,
            head: 0,
        });
    }

    Ok((entries, spawned_ids))
}

fn load_castle_service_spawns(
    data_dir: &Path,
    entries: &mut Vec<NpcSpawnEntry>,
    spawned_ids: &mut BTreeSet<i32>,
) -> Result<usize, String> {
    let castle_path = data_dir.join("World").join("c4_castle_services.json");
    if !castle_path.is_file() {
        return Ok(0);
    }
    let doc = read_json_value(&castle_path)?;
    let mut loaded = 0usize;
    if let Some(castles) = doc.get("castles").and_then(Value::as_array) {
        for castle in castles {
            // `castles[*].npcs[*]` are 6-element arrays `[role, npcId, locX, locY, locZ, head]`.
            if let Some(npcs) = castle.get("npcs").and_then(Value::as_array) {
                for npc in npcs {
                    if let Some(arr) = npc.as_array()
                        && let Some(sid) = arr
                            .get(1)
                            .and_then(Value::as_i64)
                            .and_then(|v| i32::try_from(v).ok())
                    {
                        spawned_ids.insert(sid);
                        loaded += 1;
                        if let (Some(x), Some(y), Some(z)) = (
                            arr.get(2).and_then(Value::as_i64).and_then(|v| i32::try_from(v).ok()),
                            arr.get(3).and_then(Value::as_i64).and_then(|v| i32::try_from(v).ok()),
                            arr.get(4).and_then(Value::as_i64).and_then(|v| i32::try_from(v).ok()),
                        ) {
                            let head = arr
                                .get(5)
                                .and_then(Value::as_i64)
                                .and_then(|v| i32::try_from(v).ok())
                                .unwrap_or(0);
                            entries.push(NpcSpawnEntry {
                                self_id: sid,
                                x,
                                y,
                                z,
                                head,
                            });
                        }
                    }
                }
            }
        }
    }
    Ok(loaded)
}

fn load_seven_signs_spawns(
    data_dir: &Path,
    entries: &mut Vec<NpcSpawnEntry>,
    spawned_ids: &mut BTreeSet<i32>,
) -> Result<usize, String> {
    let ss_path = data_dir.join("World").join("c4_seven_signs.json");
    if !ss_path.is_file() {
        return Ok(0);
    }
    let doc = read_json_value(&ss_path)?;
    let mut loaded = 0usize;
    // `doc["locations"]` maps `"<npcId>" -> [[x, y, z, head], ...]`.
    if let Some(locs) = doc.get("locations").and_then(Value::as_object) {
        for (id_str, coords_val) in locs {
            let Ok(sid) = id_str.parse::<i32>() else {
                continue;
            };
            let Some(coords) = coords_val.as_array() else {
                continue;
            };
            spawned_ids.insert(sid);
            for pt in coords {
                let Some(arr) = pt.as_array() else {
                    continue;
                };
                if let (Some(x), Some(y), Some(z)) = (
                    arr.first().and_then(Value::as_i64).and_then(|v| i32::try_from(v).ok()),
                    arr.get(1).and_then(Value::as_i64).and_then(|v| i32::try_from(v).ok()),
                    arr.get(2).and_then(Value::as_i64).and_then(|v| i32::try_from(v).ok()),
                ) {
                    let head = arr
                        .get(3)
                        .and_then(Value::as_i64)
                        .and_then(|v| i32::try_from(v).ok())
                        .unwrap_or(0);
                    entries.push(NpcSpawnEntry {
                        self_id: sid,
                        x,
                        y,
                        z,
                        head,
                    });
                    loaded += 1;
                }
            }
        }
    }
    Ok(loaded)
}

fn load_grand_boss_spawns(
    data_dir: &Path,
    entries: &mut Vec<NpcSpawnEntry>,
    spawned_ids: &mut BTreeSet<i32>,
) -> Result<usize, String> {
    let gb_path = data_dir.join("RaidBoss").join("c4_grand_bosses.json");
    if !gb_path.is_file() {
        return Ok(0);
    }
    let doc = read_json_value(&gb_path)?;
    let mut loaded = 0usize;

    let push_coord_objs = |sid: i32,
                           coords: &[Value],
                           entries: &mut Vec<NpcSpawnEntry>,
                           loaded: &mut usize| {
        for c in coords {
            if let (Some(x), Some(y), Some(z)) = (
                c.get("locX").and_then(Value::as_i64).and_then(|v| i32::try_from(v).ok()),
                c.get("locY").and_then(Value::as_i64).and_then(|v| i32::try_from(v).ok()),
                c.get("locZ").and_then(Value::as_i64).and_then(|v| i32::try_from(v).ok()),
            ) {
                let head = c
                    .get("head")
                    .and_then(Value::as_i64)
                    .and_then(|v| i32::try_from(v).ok())
                    .unwrap_or(0);
                entries.push(NpcSpawnEntry {
                    self_id: sid,
                    x,
                    y,
                    z,
                    head,
                });
                *loaded += 1;
            }
        }
    };

    // `doc["locations"]` maps `"<npcId>" -> [{locX, locY, locZ, head}, ...]`.
    if let Some(locs) = doc.get("locations").and_then(Value::as_object) {
        for (id_str, coords_val) in locs {
            let Ok(sid) = id_str.parse::<i32>() else {
                continue;
            };
            spawned_ids.insert(sid);
            if let Some(coords) = coords_val.as_array() {
                push_coord_objs(sid, coords, entries, &mut loaded);
            }
        }
    }

    // `doc["npcs"]` contains Grand Boss & raid templates.
    if let Some(npcs) = doc.get("npcs").and_then(Value::as_array) {
        for row in npcs {
            if let Some(sid) = row
                .get("selfId")
                .and_then(Value::as_i64)
                .and_then(|v| i32::try_from(v).ok())
            {
                spawned_ids.insert(sid);
                loaded += 1;
            }
        }
    }

    // `doc["minions"][*]["minionId"]` + `coords`.
    if let Some(minions) = doc.get("minions").and_then(Value::as_array) {
        for row in minions {
            if let Some(sid) = row
                .get("minionId")
                .or_else(|| row.get("selfId"))
                .and_then(Value::as_i64)
                .and_then(|v| i32::try_from(v).ok())
            {
                spawned_ids.insert(sid);
                if let Some(coords) = row.get("coords").and_then(Value::as_array) {
                    push_coord_objs(sid, coords, entries, &mut loaded);
                } else {
                    loaded += 1;
                }
            }
        }
    }

    // `doc["ambientSpawns"][*]["selfId"]` + `coords`.
    if let Some(ambient) = doc.get("ambientSpawns").and_then(Value::as_array) {
        for sp in ambient {
            if let Some(sid) = sp
                .get("selfId")
                .and_then(Value::as_i64)
                .and_then(|v| i32::try_from(v).ok())
            {
                spawned_ids.insert(sid);
                if let Some(coords) = sp.get("coords").and_then(Value::as_array) {
                    push_coord_objs(sid, coords, entries, &mut loaded);
                } else {
                    loaded += 1;
                }
            }
        }
    }

    Ok(loaded)
}

fn audit_quests_and_npcs(data_dir: &Path) -> Result<QuestsAndNpcsAudit, String> {
    let templates = load_all_npc_templates(data_dir)?;
    let (_spawn_entries, spawned_ids) = load_all_npc_spawns(data_dir)?;

    let disabled_quest_entries: Vec<DisabledQuestEntry> = DISABLED_QUEST_REASONS
        .iter()
        .map(|&(quest_id, reason)| DisabledQuestEntry {
            quest_id,
            reason: reason.to_string(),
        })
        .collect();

    let mut quest_npcs: BTreeSet<i32> = BTreeSet::new();
    let mut quest_mobs: BTreeSet<i32> = BTreeSet::new();
    let mut dynamic_quest_spawns: BTreeSet<i32> = BTreeSet::new();

    for def in beginner_defs::definitions()
        .iter()
        .chain(low_level_defs::definitions().iter())
    {
        let meta = declarative::compiled_meta(def);
        quest_npcs.extend(meta.npcs);
        quest_mobs.extend(meta.kill_npcs);
    }

    for ch in forest_watch::CHAPTERS {
        if let Some(meta) = forest_watch::meta(ch.id) {
            quest_npcs.extend(meta.npcs);
            quest_mobs.extend(meta.kill_npcs);
        }
    }

    for qid in scripted::all_ids() {
        if let Some(meta) = scripted::meta(qid) {
            quest_npcs.extend(meta.npcs.iter().copied());
            quest_mobs.extend(meta.kill_npcs.iter().copied());
            dynamic_quest_spawns.extend(meta.quest_spawns.iter().copied());
        }
    }

    for qid in mid_quest::all_ids() {
        if let Some(meta) = mid_quest::meta(qid) {
            quest_npcs.extend(meta.npcs.iter().copied());
            quest_mobs.extend(meta.kill_npcs.iter().copied());
            dynamic_quest_spawns.extend(meta.quest_spawns.iter().copied());
        }
    }

    for qid in second_prof::all_ids() {
        if let Some(meta) = second_prof::meta(qid) {
            quest_npcs.extend(meta.npcs.iter().copied());
            quest_mobs.extend(meta.kill_npcs.iter().copied());
            quest_mobs.extend(meta.attack_npcs.iter().copied());
            quest_mobs.extend(meta.skill_npcs.iter().copied());
            dynamic_quest_spawns.extend(meta.quest_spawns.iter().copied());
            dynamic_quest_spawns.extend(meta.personal_npcs.iter().copied());
            dynamic_quest_spawns.extend(meta.exclusive_spawns.iter().copied());
        }
    }

    for &qid in recipe_quests_a::IDS {
        if let Some(meta) = recipe_quests_a::meta(qid) {
            quest_npcs.extend(meta.npcs.iter().copied());
            quest_mobs.extend(meta.kill_npcs.iter().copied());
        }
    }

    for &qid in recipe_quests_s::all_ids() {
        if let Some(meta) = recipe_quests_s::meta(qid) {
            quest_npcs.extend(meta.npcs.iter().copied());
            quest_mobs.extend(meta.kill_npcs.iter().copied());
        }
    }

    // Clan quests Q501 / Q503, Q1001 Temple Priests, and Q1007-Q1013 recipe contracts.
    for &npc_id in &[7756i32, 7759, 7760, 7645, 7764, 7868] {
        quest_npcs.insert(npc_id);
    }
    quest_npcs.extend(TEMPLE_PRIEST_IDS.iter().copied());
    quest_npcs.extend(recipe_contract::ACTIVE_CONTRACT_NPC_IDS.iter().copied());

    let seal_set: HashSet<i32> = SEAL_MANAGED_NPC_IDS.iter().copied().collect();

    let missing_npc_templates: Vec<i32> = quest_npcs
        .iter()
        .copied()
        .filter(|id| !templates.contains_key(id))
        .collect();
    let unspawned_quest_npcs: Vec<i32> = quest_npcs
        .iter()
        .copied()
        .filter(|id| {
            !spawned_ids.contains(id)
                && !dynamic_quest_spawns.contains(id)
                && !seal_set.contains(id)
        })
        .collect();

    let missing_mob_templates: Vec<i32> = quest_mobs
        .iter()
        .copied()
        .filter(|id| !templates.contains_key(id))
        .collect();
    let unspawned_quest_mobs: Vec<i32> = quest_mobs
        .iter()
        .copied()
        .filter(|id| !spawned_ids.contains(id) && !dynamic_quest_spawns.contains(id))
        .collect();

    let disabled_quests = disabled_quest_entries.len();
    let violations = disabled_quests
        + missing_npc_templates.len()
        + unspawned_quest_npcs.len()
        + missing_mob_templates.len()
        + unspawned_quest_mobs.len();

    Ok(QuestsAndNpcsAudit {
        ok: violations == 0,
        violations,
        disabled_quests,
        disabled_quest_entries,
        checked_quest_npcs: quest_npcs.len(),
        checked_quest_mobs: quest_mobs.len(),
        missing_npc_templates,
        unspawned_quest_npcs,
        missing_mob_templates,
        unspawned_quest_mobs,
    })
}

// ---------------------------------------------------------------------------
// Audit 3: active_skills_coverage
// ---------------------------------------------------------------------------

fn audit_active_skills_coverage(data_dir: &Path) -> Result<ActiveSkillsCoverageAudit, String> {
    let active_path = data_dir.join("Skills").join("Active").join("active.json");
    let tree_path = data_dir.join("Skills").join("Tree").join("tree.json");
    let active_doc = read_json_value(&active_path)?;
    let tree_doc = read_json_value(&tree_path)?;

    let active_arr = active_doc
        .as_array()
        .ok_or_else(|| format!("{} is not a JSON array", active_path.display()))?;
    let tree_arr = tree_doc
        .as_array()
        .ok_or_else(|| format!("{} is not a JSON array", tree_path.display()))?;

    let mut tree_skill_ids: HashSet<i32> = HashSet::new();
    for cls in tree_arr {
        if let Some(skills) = cls.get("skills").and_then(Value::as_array) {
            for sk in skills {
                if let Some(sid) = sk
                    .get("selfId")
                    .and_then(Value::as_i64)
                    .and_then(|v| i32::try_from(v).ok())
                {
                    tree_skill_ids.insert(sid);
                }
            }
        }
    }

    let explicit_rule_ids: HashSet<i32> = RULES.iter().map(|r| r.skill_id).collect();

    let mut player_class_tree = Vec::new();
    let mut other_sub_2000 = Vec::new();
    let mut item_skills_2000_3999 = Vec::new();
    let mut mob_raid_skills_4000_plus = Vec::new();

    for row in active_arr {
        let Some(sid) = row
            .get("selfId")
            .and_then(Value::as_i64)
            .and_then(|v| i32::try_from(v).ok())
        else {
            continue;
        };
        if explicit_rule_ids.contains(&sid) {
            continue;
        }
        if tree_skill_ids.contains(&sid) {
            player_class_tree.push(sid);
        } else if sid < 2000 {
            other_sub_2000.push(sid);
        } else if sid < 4000 {
            item_skills_2000_3999.push(sid);
        } else {
            mob_raid_skills_4000_plus.push(sid);
        }
    }

    player_class_tree.sort_unstable();
    other_sub_2000.sort_unstable();
    item_skills_2000_3999.sort_unstable();
    mob_raid_skills_4000_plus.sort_unstable();

    let total_unruled = player_class_tree.len()
        + other_sub_2000.len()
        + item_skills_2000_3999.len()
        + mob_raid_skills_4000_plus.len();

    Ok(ActiveSkillsCoverageAudit {
        ok: total_unruled == 0,
        violations: total_unruled,
        total_active_skills: active_arr.len(),
        explicit_rule_count: explicit_rule_ids.len(),
        total_unruled,
        player_class_tree: player_class_tree.len(),
        other_sub_2000: other_sub_2000.len(),
        item_skills_2000_3999: item_skills_2000_3999.len(),
        mob_raid_skills_4000_plus: mob_raid_skills_4000_plus.len(),
        sample_player_class_tree: player_class_tree.into_iter().take(20).collect(),
        sample_other_sub_2000: other_sub_2000.into_iter().take(20).collect(),
        sample_item_skills_2000_3999: item_skills_2000_3999.into_iter().take(20).collect(),
        sample_mob_raid_skills_4000_plus: mob_raid_skills_4000_plus.into_iter().take(20).collect(),
    })
}

// ---------------------------------------------------------------------------
// Audit 4: html_bypass_integrity
// ---------------------------------------------------------------------------

fn is_safe_html_target(target: &str) -> bool {
    !target.is_empty()
        && target.split('/').all(|seg| {
            !seg.is_empty()
                && seg
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        })
}

fn load_handled_bypass_verbs(repo_root: &Path) -> HashSet<String> {
    let dialog_rs = repo_root.join(NPC_DIALOG_RS_REL);
    if let Ok(src) = fs::read_to_string(&dialog_rs)
        && let Some(parse_start) = src.find("fn parse(command: &str) -> Option<Self>")
    {
        let tail = &src[parse_start..];
        if let Some(parse_end) = tail.find("_ => None") {
            let block = &tail[..parse_end];
            let mut verbs = HashSet::new();
            for line in block.lines() {
                let trimmed = line.trim();
                if let Some(rest) = trimmed.strip_prefix('"')
                    && let Some(end_q) = rest.find('"')
                {
                    let verb = &rest[..end_q];
                    if !verb.is_empty() && trimmed[end_q + 2..].contains("=> Some(Self::") {
                        verbs.insert(verb.to_string());
                    }
                }
            }
            if !verbs.is_empty() {
                return verbs;
            }
        }
    }
    FALLBACK_BYPASS_VERBS
        .iter()
        .map(|s| (*s).to_string())
        .collect()
}

fn walk_html_dir(
    dir: &Path,
    prefix: &str,
    pages: &mut HashSet<String>,
    files: &mut Vec<(String, std::path::PathBuf)>,
) -> Result<(), String> {
    let mut entries: Vec<_> = fs::read_dir(dir)
        .map_err(|e| format!("failed to read {}: {e}", dir.display()))?
        .filter_map(Result::ok)
        .collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let rel = if prefix.is_empty() {
            name.to_string()
        } else {
            format!("{prefix}/{name}")
        };
        if path.is_dir() {
            walk_html_dir(&path, &rel, pages, files)?;
        } else if path.is_file() {
            if let Some(stem) = name.strip_suffix(".html") {
                let key = if prefix.is_empty() {
                    stem.to_string()
                } else {
                    format!("{prefix}/{stem}")
                };
                pages.insert(key);
                files.push((rel, path));
            } else if name.ends_with(".htm") {
                files.push((rel, path));
            }
        }
    }
    Ok(())
}

/// Extracts all `bypass -h <cmd>` (and `bypass <cmd>` inside `action="..."`) links from HTML text.
fn extract_bypass_links(html: &str) -> Vec<String> {
    let mut out = Vec::new();
    let lower = html.to_ascii_lowercase();
    let mut pos = 0usize;
    while let Some(rel) = lower[pos..].find("action=") {
        let after_eq = pos + rel + "action=".len();
        let bytes = html.as_bytes();
        let Some(&quote) = bytes.get(after_eq) else {
            break;
        };
        if quote != b'"' && quote != b'\'' {
            pos = after_eq;
            continue;
        }
        let val_start = after_eq + 1;
        let Some(end_rel) = html[val_start..].find(quote as char) else {
            break;
        };
        let val_raw = html[val_start..val_start + end_rel].trim();
        let val_lower = val_raw.to_ascii_lowercase();
        if let Some(after_bypass) = val_lower.strip_prefix("bypass")
            && (after_bypass.is_empty() || after_bypass.starts_with(char::is_whitespace))
        {
            // Slice original case string preserving payload casing.
            let orig_after = val_raw["bypass".len()..].trim_start();
            let cmd = if let Some(rest) = orig_after.strip_prefix("-h") {
                if rest.is_empty() || rest.starts_with(char::is_whitespace) {
                    rest.trim()
                } else {
                    orig_after
                }
            } else if let Some(rest) = orig_after.strip_prefix("-H") {
                if rest.is_empty() || rest.starts_with(char::is_whitespace) {
                    rest.trim()
                } else {
                    orig_after
                }
            } else {
                orig_after
            };
            if !cmd.is_empty() {
                out.push(cmd.to_string());
            }
        }
        pos = val_start + end_rel + 1;
    }
    out
}

fn audit_html_bypass_integrity(
    repo_root: &Path,
    data_dir: &Path,
) -> Result<HtmlBypassIntegrityAudit, String> {
    let html_dir = data_dir.join("Html");
    let mut pages = HashSet::new();
    let mut files = Vec::new();
    if html_dir.is_dir() {
        walk_html_dir(&html_dir, "", &mut pages, &mut files)?;
    }
    if files.is_empty() {
        return Err(format!(
            "html_bypass_integrity found 0 .html/.htm files under {} (check --data-dir)",
            html_dir.display()
        ));
    }

    let handled_verbs = load_handled_bypass_verbs(repo_root);
    let mut total_bypass_links = 0usize;
    let mut unknown_verb_count = 0usize;
    let mut broken_html_target_count = 0usize;
    let mut issues = Vec::new();

    for (rel, path) in &files {
        let contents = fs::read_to_string(path)
            .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
        for link in extract_bypass_links(&contents) {
            total_bypass_links += 1;
            let parts: Vec<&str> = link.split_whitespace().collect();
            let Some(&verb) = parts.first() else {
                continue;
            };
            if !handled_verbs.contains(verb) {
                unknown_verb_count += 1;
                issues.push(HtmlBypassViolation {
                    file: format!("data/Html/{rel}"),
                    kind: "unknown_bypass_verb".to_string(),
                    verb: verb.to_string(),
                    link,
                });
                continue;
            }
            if verb == "html" {
                let target = parts.get(1).copied().unwrap_or("");
                let is_quest_shortcut = target
                    .strip_suffix("-quest")
                    .is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()));
                if !is_quest_shortcut && (!is_safe_html_target(target) || !pages.contains(target)) {
                    broken_html_target_count += 1;
                    issues.push(HtmlBypassViolation {
                        file: format!("data/Html/{rel}"),
                        kind: "broken_html_target".to_string(),
                        verb: verb.to_string(),
                        link,
                    });
                }
            }
        }
    }

    let violations = unknown_verb_count + broken_html_target_count;
    Ok(HtmlBypassIntegrityAudit {
        ok: violations == 0,
        violations,
        scanned_files: files.len(),
        indexed_html_pages: pages.len(),
        total_bypass_links,
        handled_verb_count: handled_verbs.len(),
        unknown_verb_count,
        broken_html_target_count,
        issues,
    })
}

// ---------------------------------------------------------------------------
// Audit 5: town_npc_counter_geodata
// ---------------------------------------------------------------------------

fn is_peaceful_service_npc(tpl: &NpcTemplateInfo) -> bool {
    if tpl.hostile {
        return false;
    }
    let kind = tpl.kind.as_str();
    if matches!(
        kind,
        "Monster" | "RaidBoss" | "GrandBoss" | "Guard" | "Minion" | "SiegeGuard" | "Pet" | "Summon"
    ) {
        return false;
    }
    if matches!(
        kind,
        "Merchant"
            | "Warehouse"
            | "Teleporter"
            | "Trainer"
            | "GuildMaster"
            | "SymbolMaker"
            | "Blacksmith"
            | "ManorManager"
            | "OlympiadManager"
            | "Fisherman"
    ) {
        return true;
    }
    let tl = tpl.title.to_ascii_lowercase();
    tl.contains("trader")
        || tl.contains("grocer")
        || tl.contains("merchant")
        || tl.contains("warehouse")
        || tl.contains("blacksmith")
        || tl.contains("gatekeeper")
        || tl.contains("grand master")
        || tl.contains("high priest")
        || tl.contains("prefect")
        || tl.contains("seer")
        || tl.contains("magister")
        || tl.contains("master")
        || tl.contains("symbol maker")
        || tl.contains("manor manager")
        || tl.contains("olympiad")
        || tl.contains("pet manager")
        || tl.contains("jeweler")
}

fn load_l2j_region_into(
    geo_dir: &Path,
    rx: i32,
    ry: i32,
    geo: &mut GeodataWorld,
    attempted: &mut HashSet<(i32, i32)>,
) -> Result<bool, String> {
    if !attempted.insert((rx, ry)) {
        return Ok(geo.has_region_entry(rx, ry));
    }
    let path = geo_dir.join(format!("{rx}_{ry}.l2j"));
    if !path.is_file() {
        return Ok(false);
    }
    let bytes =
        fs::read(&path).map_err(|e| format!("failed reading {}: {e}", path.display()))?;
    if bytes.is_empty() {
        return Ok(false);
    }
    let mut index = vec![0i32; 256 * 256];
    let mut offset = 0usize;
    for slot in &mut index {
        *slot = i32::try_from(offset)
            .map_err(|_| format!("{}: offset overflow", path.display()))?;
        let &kind = bytes
            .get(offset)
            .ok_or_else(|| format!("{}: truncated block header", path.display()))?;
        offset += 1;
        match kind {
            0 => {
                offset = offset
                    .checked_add(2)
                    .filter(|&n| n <= bytes.len())
                    .ok_or_else(|| format!("{}: truncated flat block", path.display()))?;
            }
            1 => {
                offset = offset
                    .checked_add(128)
                    .filter(|&n| n <= bytes.len())
                    .ok_or_else(|| format!("{}: truncated complex block", path.display()))?;
            }
            2 => {
                for _ in 0..64 {
                    let &layers = bytes
                        .get(offset)
                        .ok_or_else(|| format!("{}: truncated multilayer cell", path.display()))?;
                    let step = 1usize.saturating_add(usize::from(layers) * 2);
                    offset = offset
                        .checked_add(step)
                        .filter(|&n| n <= bytes.len())
                        .ok_or_else(|| format!("{}: truncated multilayer payload", path.display()))?;
                }
            }
            other => {
                return Err(format!(
                    "{}: unknown block type {other}",
                    path.display()
                ));
            }
        }
    }
    geo.register_region(rx, ry, index, bytes)
        .map_err(|e| format!("{}: register_region failed: {e}", path.display()))?;
    Ok(true)
}

/// Searches outward from an NPC (never using the NPC's own cell) across real `.l2j` cells
/// to detect whether a counter/obstacle separates the NPC from the player side and returns
/// `(has_counter_barrier, nearest_player_side_cell_coords, nearest_dist)`.
///
/// Prefers unobstructed open front cells (especially within the NPC's facing cone) over a
/// back-wall ray that pierced a building wall behind the NPC.
fn probe_service_npc_front_cell(
    geo: &GeodataWorld,
    sp: &NpcSpawnEntry,
) -> (bool, Option<([i32; 3], f64)>) {
    let heading_rad = f64::from(sp.head) * std::f64::consts::TAU / 65_536.0;
    let facing_angles: [f64; 5] = [
        heading_rad,
        heading_rad + 0.35,
        heading_rad - 0.35,
        heading_rad + 0.70,
        heading_rad - 0.70,
    ];
    let compass_angles: [f64; 8] = std::array::from_fn(|k| {
        f64::from(k as u32) * std::f64::consts::FRAC_PI_4
    });

    let mut best_facing_open: Option<([i32; 3], f64)> = None;
    let mut best_facing_counter: Option<([i32; 3], f64)> = None;
    let mut best_any_open: Option<([i32; 3], f64)> = None;
    let mut best_any_counter: Option<([i32; 3], f64)> = None;

    let mut scan_ray = |ang: f64, is_facing: bool| {
        let cos_a = ang.cos();
        let sin_a = ang.sin();
        let mut saw_counter_barrier = false;

        for step in 1..=9 {
            let d = f64::from(step * 16);
            let px = sp.x + (cos_a * d).round() as i32;
            let py = sp.y + (sin_a * d).round() as i32;
            if !geo.has_loaded_region(px, py) {
                break;
            }
            let floor_z = geo.floor_z(px, py, sp.z);
            let walkable = geo.stand_point_walkable(px, py, sp.z, 48).unwrap_or(false);
            let z_jump = floor_z.is_none_or(|fz| (fz - sp.z).abs() > 16);
            let straight_blocked = if step >= 2 {
                matches!(
                    geo.walk_straight(
                        f64::from(sp.x),
                        f64::from(sp.y),
                        f64::from(sp.z),
                        f64::from(px),
                        f64::from(py),
                        f64::from(sp.z),
                        DynamicBarriers {
                            garden_closed: false,
                            siege_masks: &[],
                            clan_hall_closed_mask: 0,
                        },
                    ),
                    WalkStraightOutcome::Result { reached: false, .. }
                )
            } else {
                false
            };

            if step <= 4 && (!walkable || z_jump || straight_blocked) {
                saw_counter_barrier = true;
            }

            if (48.0..=150.0).contains(&d) && walkable {
                let fz = floor_z.unwrap_or(sp.z);
                if (fz - sp.z).abs() <= 40 {
                    let dist = distance_2d(
                        f64::from(sp.x),
                        f64::from(sp.y),
                        f64::from(px),
                        f64::from(py),
                    );
                    if saw_counter_barrier || straight_blocked {
                        if is_facing && best_facing_counter.is_none_or(|(_, bd)| dist < bd) {
                            best_facing_counter = Some(([px, py, fz], dist));
                        }
                        if best_any_counter.is_none_or(|(_, bd)| dist < bd) {
                            best_any_counter = Some(([px, py, fz], dist));
                        }
                        break;
                    } else if d >= 64.0 {
                        if is_facing && best_facing_open.is_none_or(|(_, bd)| dist < bd) {
                            best_facing_open = Some(([px, py, fz], dist));
                        }
                        if best_any_open.is_none_or(|(_, bd)| dist < bd) {
                            best_any_open = Some(([px, py, fz], dist));
                        }
                    }
                }
            }
        }
    };

    for &ang in &facing_angles {
        scan_ray(ang, true);
    }
    for &ang in &compass_angles {
        scan_ray(ang, false);
    }

    // Prefer an unobstructed open front cell in the NPC's facing cone first; only classify as
    // counter-separated when the facing cone is obstructed by a counter/barrier (not a wall behind the NPC).
    if let Some(open_hit) = best_facing_open {
        (false, Some(open_hit))
    } else if let Some(counter_hit) = best_facing_counter {
        (true, Some(counter_hit))
    } else if let Some(open_hit) = best_any_open {
        (false, Some(open_hit))
    } else if let Some(counter_hit) = best_any_counter {
        (true, Some(counter_hit))
    } else {
        (false, None)
    }
}

fn audit_town_npc_counter_geodata(data_dir: &Path) -> Result<TownNpcCounterGeodataAudit, String> {
    let geo_dir = data_dir.join("Geodata");
    let templates = load_all_npc_templates(data_dir)?;
    let (spawns, _spawned_ids) = load_all_npc_spawns(data_dir)?;

    let mut geo = GeodataWorld::new();
    let mut attempted = HashSet::new();
    let mut loaded_regions = 0usize;

    // Explicit mandatory anchors: Dion Sabrin (7060) & Dion Casey (7061)
    let anchors_spec: &[(&str, i32, [i32; 3], [i32; 3])] = &[
        (
            "Dion Sabrin (Trader)",
            7060,
            [17_999, 144_484, -3_046],
            [18_036, 144_427, -3_048],
        ),
        (
            "Dion Casey (Trader)",
            7061,
            [17_948, 144_560, -3_046],
            [18_008, 144_600, -3_048],
        ),
    ];

    let mut anchor_checks = Vec::new();
    let mut anchor_failures = 0usize;
    for &(label, npc_id, npc_coords, player_coords) in anchors_spec {
        let rx = region_x_of(player_coords[0]);
        let ry = region_y_of(player_coords[1]);
        if !attempted.contains(&(rx, ry))
            && load_l2j_region_into(&geo_dir, rx, ry, &mut geo, &mut attempted)?
        {
            loaded_regions += 1;
        }
        let npc_radius = templates.get(&npc_id).map(|t| t.radius).unwrap_or(8.0);
        let dist = distance_2d(
            f64::from(npc_coords[0]),
            f64::from(npc_coords[1]),
            f64::from(player_coords[0]),
            f64::from(player_coords[1]),
        );
        let eff = effective_range(PLAYER_COLLISION_RADIUS, npc_radius, TALK_RANGE);
        let walkable = geo
            .stand_point_walkable(player_coords[0], player_coords[1], player_coords[2], 48)
            .unwrap_or(false);
        let reachable = walkable && dist <= eff;
        if !reachable {
            anchor_failures += 1;
        }
        anchor_checks.push(AnchorCounterCheck {
            label: label.to_string(),
            npc_id,
            npc_coords,
            player_coords,
            npc_radius,
            distance_2d: (dist * 100.0).round() / 100.0,
            effective_talk_range: eff,
            player_cell_walkable: walkable,
            reachable,
        });
    }

    let mut checked_service_npcs = 0usize;
    let mut counter_separated_npcs = 0usize;
    let mut unreachable = Vec::new();
    let mut seen_spawn_keys: HashSet<(i32, i32, i32)> = HashSet::new();

    for sp in &spawns {
        let Some(tpl) = templates.get(&sp.self_id) else {
            continue;
        };
        if !is_peaceful_service_npc(tpl) {
            continue;
        }
        if !seen_spawn_keys.insert((sp.self_id, sp.x, sp.y)) {
            continue;
        }
        let rx = region_x_of(sp.x);
        let ry = region_y_of(sp.y);
        if !attempted.contains(&(rx, ry))
            && load_l2j_region_into(&geo_dir, rx, ry, &mut geo, &mut attempted)?
        {
            loaded_regions += 1;
        }
        if !geo.has_loaded_region(sp.x, sp.y) {
            continue;
        }
        checked_service_npcs += 1;
        let eff = effective_range(PLAYER_COLLISION_RADIUS, tpl.radius, TALK_RANGE);
        let (has_counter, front_opt) = probe_service_npc_front_cell(&geo, sp);
        if has_counter {
            counter_separated_npcs += 1;
        }
        match front_opt {
            None => {
                unreachable.push(UnreachableServiceNpc {
                    npc_id: sp.self_id,
                    name: tpl.name.clone(),
                    title: tpl.title.clone(),
                    kind: tpl.kind.clone(),
                    npc_coords: [sp.x, sp.y, sp.z],
                    npc_radius: tpl.radius,
                    nearest_front_coords: None,
                    nearest_front_dist: None,
                    effective_talk_range: eff,
                    reason: "no walkable player-side cell found within 150u in real .l2j geodata"
                        .to_string(),
                });
            }
            Some((coords, dist)) if dist > eff => {
                let kind_label = if has_counter {
                    "counter-separated player cell"
                } else {
                    "walkable front standoff cell"
                };
                unreachable.push(UnreachableServiceNpc {
                    npc_id: sp.self_id,
                    name: tpl.name.clone(),
                    title: tpl.title.clone(),
                    kind: tpl.kind.clone(),
                    npc_coords: [sp.x, sp.y, sp.z],
                    npc_radius: tpl.radius,
                    nearest_front_coords: Some(coords),
                    nearest_front_dist: Some((dist * 100.0).round() / 100.0),
                    effective_talk_range: eff,
                    reason: format!(
                        "{kind_label} at {:.1}u exceeds effective_range(8,{:.0},{:.0})={:.1}u",
                        dist, tpl.radius, TALK_RANGE, eff
                    ),
                });
            }
            Some(_) => {}
        }
    }

    let unreachable_service_npcs = unreachable.len();
    let violations = anchor_failures + unreachable_service_npcs;

    Ok(TownNpcCounterGeodataAudit {
        ok: violations == 0,
        violations,
        talk_range: TALK_RANGE,
        loaded_regions,
        checked_service_npcs,
        counter_separated_npcs,
        unreachable_service_npcs,
        anchor_checks,
        sample_unreachable: unreachable.into_iter().take(25).collect(),
    })
}

// ---------------------------------------------------------------------------
// Audit 6: bot_all_classes_skill_legality
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct ActiveSkillData {
    self_id: i32,
    name: String,
    passive: bool,
    spell: bool,
    distance: f64,
    reuse: f64,
    buff: f64,
    levels: Vec<ActiveSkillLevelData>,
}

#[derive(Clone, Debug)]
struct ActiveSkillLevelData {
    level: i32,
    power: f64,
    reuse: Option<f64>,
    item_id: i32,
    item_count: i32,
}

#[derive(Clone, Debug)]
struct TreeEntryData {
    self_id: i32,
    levels: Vec<(i32, i32)>, // (level, p_level)
}

#[derive(Clone, Debug)]
struct EvaluatedSkill {
    skill_id: i32,
    name: String,
    level: i32,
    p_level: i32,
    magic: bool,
    power: f64,
    reuse_ms: f64,
    undead_only: bool,
    requires_seed: bool,
    consumes_semantic_item: bool,
    consumes_level_item: bool,
}

/// Inspects `bot_visibility.rs` via real `syn` AST guard expressions (`if` conditions,
/// `match` scrutinees/guards, `.filter(...)` closures, and boolean-returning helper predicates)
/// to determine which legality guards `offensive_skill_from` / `class_offensive_skill` /
/// `pick_bot_combat_skill` actually enforce. Fails closed if the source cannot be read or parsed.
fn inspect_bot_selector_guards(repo_root: &Path) -> Result<BotSelectorGuards, String> {
    let path = repo_root.join(BOT_VISIBILITY_RS_REL);
    let src = fs::read_to_string(&path)
        .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    inspect_bot_selector_guards_from_src(&src)
        .map_err(|e| format!("{}: {e}", path.display()))
}

fn inspect_bot_selector_guards_from_src(src: &str) -> Result<BotSelectorGuards, String> {
    use syn::visit::{self, Visit};

    let file = syn::parse_file(src).map_err(|e| format!("failed to parse Rust AST: {e}"))?;

    let mut fns_by_name: HashMap<String, &syn::ItemFn> = HashMap::new();
    for item in &file.items {
        if let syn::Item::Fn(func) = item {
            fns_by_name.insert(func.sig.ident.to_string(), func);
        }
    }

    let roots = [
        "offensive_skill_from",
        "class_offensive_skill",
        "pick_bot_combat_skill",
    ];
    if !fns_by_name.contains_key("offensive_skill_from")
        || !fns_by_name.contains_key("class_offensive_skill")
    {
        return Err(
            "expected functions `offensive_skill_from` and `class_offensive_skill` in bot_visibility.rs"
                .to_string(),
        );
    }

    // Collect root selector functions plus 1-hop local helper functions called by them.
    struct CalleeCollector(HashSet<String>);
    impl<'ast> Visit<'ast> for CalleeCollector {
        fn visit_expr_call(&mut self, node: &'ast syn::ExprCall) {
            if let syn::Expr::Path(ep) = node.func.as_ref()
                && let Some(seg) = ep.path.segments.last()
            {
                self.0.insert(seg.ident.to_string());
            }
            visit::visit_expr_call(self, node);
        }
    }

    let mut inspected_names: HashSet<String> = HashSet::new();
    let mut callees = CalleeCollector(HashSet::new());
    for root in roots {
        if let Some(&func) = fns_by_name.get(root) {
            inspected_names.insert(root.to_string());
            callees.visit_block(&func.block);
        }
    }
    for callee in callees.0 {
        if fns_by_name.contains_key(&callee) {
            inspected_names.insert(callee);
        }
    }

    #[derive(Default)]
    struct GuardExprInspector {
        undead_only: bool,
        elemental_seeds: bool,
        semantic_item_consume: bool,
        level_item_consume: bool,
        long_reuse_cmp: bool,
    }

    impl GuardExprInspector {
        fn expr_mentions_reuse(expr: &syn::Expr) -> bool {
            struct ReuseFinder(bool);
            impl<'ast> Visit<'ast> for ReuseFinder {
                fn visit_ident(&mut self, i: &'ast syn::Ident) {
                    let s = i.to_string().to_ascii_lowercase();
                    if s.contains("reuse") {
                        self.0 = true;
                    }
                }
                fn visit_field_pat(&mut self, node: &'ast syn::FieldPat) {
                    visit::visit_field_pat(self, node);
                }
            }
            let mut rf = ReuseFinder(false);
            rf.visit_expr(expr);
            rf.0
        }

        fn expr_has_reuse_bound_or_const(expr: &syn::Expr) -> bool {
            struct BoundFinder(bool);
            impl<'ast> Visit<'ast> for BoundFinder {
                fn visit_lit_int(&mut self, i: &'ast syn::LitInt) {
                    if let Ok(v) = i.base10_parse::<u64>()
                        && (1_000..=60_000).contains(&v)
                    {
                        self.0 = true;
                    }
                }
                fn visit_lit_float(&mut self, f: &'ast syn::LitFloat) {
                    if let Ok(v) = f.base10_parse::<f64>()
                        && (1_000.0..=60_000.0).contains(&v)
                    {
                        self.0 = true;
                    }
                }
                fn visit_ident(&mut self, i: &'ast syn::Ident) {
                    let s = i.to_string();
                    if s.contains("REUSE") || s.contains("SPAMMABLE") || s.contains("long_reuse") {
                        self.0 = true;
                    }
                }
            }
            let mut bf = BoundFinder(false);
            bf.visit_expr(expr);
            bf.0
        }

        fn inspect_cond_expr(&mut self, expr: &syn::Expr) {
            struct CondLeafVisitor<'a>(&'a mut GuardExprInspector);
            impl<'ast> Visit<'ast> for CondLeafVisitor<'_> {
                fn visit_expr_field(&mut self, node: &'ast syn::ExprField) {
                    if let syn::Member::Named(ident) = &node.member {
                        match ident.to_string().as_str() {
                            "undead_only" => self.0.undead_only = true,
                            "elemental_seeds" => self.0.elemental_seeds = true,
                            "item_consume_id" => self.0.semantic_item_consume = true,
                            "item_id" => self.0.level_item_consume = true,
                            _ => {}
                        }
                    }
                    visit::visit_expr_field(self, node);
                }

                fn visit_expr_binary(&mut self, node: &'ast syn::ExprBinary) {
                    let is_cmp = matches!(
                        node.op,
                        syn::BinOp::Lt(_)
                            | syn::BinOp::Le(_)
                            | syn::BinOp::Gt(_)
                            | syn::BinOp::Ge(_)
                    );
                    if is_cmp {
                        let l_reuse = GuardExprInspector::expr_mentions_reuse(&node.left);
                        let r_reuse = GuardExprInspector::expr_mentions_reuse(&node.right);
                        let l_bound = GuardExprInspector::expr_has_reuse_bound_or_const(&node.left);
                        let r_bound = GuardExprInspector::expr_has_reuse_bound_or_const(&node.right);
                        if (l_reuse && r_bound) || (r_reuse && l_bound) {
                            self.0.long_reuse_cmp = true;
                        }
                    }
                    visit::visit_expr_binary(self, node);
                }
            }
            let mut leaf = CondLeafVisitor(self);
            leaf.visit_expr(expr);
        }
    }

    struct FunctionGuardWalker<'a> {
        inspector: &'a mut GuardExprInspector,
        bool_helper: bool,
    }

    impl<'ast> Visit<'ast> for FunctionGuardWalker<'_> {
        fn visit_expr_if(&mut self, node: &'ast syn::ExprIf) {
            self.inspector.inspect_cond_expr(&node.cond);
            visit::visit_expr_if(self, node);
        }

        fn visit_expr_match(&mut self, node: &'ast syn::ExprMatch) {
            self.inspector.inspect_cond_expr(&node.expr);
            for arm in &node.arms {
                if let Some((_, guard)) = &arm.guard {
                    self.inspector.inspect_cond_expr(guard);
                }
            }
            visit::visit_expr_match(self, node);
        }

        fn visit_expr_method_call(&mut self, node: &'ast syn::ExprMethodCall) {
            let method = node.method.to_string();
            if matches!(method.as_str(), "filter" | "any" | "all") {
                for arg in &node.args {
                    self.inspector.inspect_cond_expr(arg);
                }
            }
            visit::visit_expr_method_call(self, node);
        }

        fn visit_expr_return(&mut self, node: &'ast syn::ExprReturn) {
            if self.bool_helper
                && let Some(expr) = &node.expr
            {
                self.inspector.inspect_cond_expr(expr);
            }
            visit::visit_expr_return(self, node);
        }

        fn visit_local(&mut self, node: &'ast syn::Local) {
            // Also inspect explicit boolean guard bindings like `let is_long_reuse = base_reuse >= 20_000.0;`
            if let Some(init) = &node.init
                && let syn::Pat::Ident(pi) = &node.pat
            {
                let name = pi.ident.to_string().to_ascii_lowercase();
                if name.contains("reuse")
                    || name.contains("spammable")
                    || name.contains("core_cd")
                    || name.contains("cooldown")
                    || name.contains("legal")
                    || name.contains("consumes_item")
                    || name.contains("has_seed")
                {
                    self.inspector.inspect_cond_expr(&init.expr);
                }
            }
            visit::visit_local(self, node);
        }
    }

    let mut inspector = GuardExprInspector::default();
    for name in &inspected_names {
        let Some(&func) = fns_by_name.get(name) else {
            continue;
        };
        let returns_bool = matches!(
            &func.sig.output,
            syn::ReturnType::Type(_, ty)
                if matches!(ty.as_ref(), syn::Type::Path(tp) if tp.path.is_ident("bool"))
        );
        let mut walker = FunctionGuardWalker {
            inspector: &mut inspector,
            bool_helper: returns_bool,
        };
        walker.visit_block(&func.block);
        if returns_bool
            && let Some(syn::Stmt::Expr(tail, None)) = func.block.stmts.last()
        {
            inspector.inspect_cond_expr(tail);
        }
    }

    Ok(BotSelectorGuards {
        inspected_source: true,
        filters_undead_only: inspector.undead_only,
        filters_elemental_seeds: inspector.elemental_seeds,
        filters_semantic_item_consume: inspector.semantic_item_consume,
        filters_level_item_consume: inspector.level_item_consume,
        filters_item_consume: inspector.semantic_item_consume && inspector.level_item_consume,
        filters_long_reuse: inspector.long_reuse_cmp,
    })
}

fn audit_bot_all_classes_skill_legality(
    repo_root: &Path,
    data_dir: &Path,
) -> Result<BotClassSkillLegalityAudit, String> {
    let guards = inspect_bot_selector_guards(repo_root)?;
    let active_doc = read_json_value(&data_dir.join("Skills").join("Active").join("active.json"))?;
    let tree_doc = read_json_value(&data_dir.join("Skills").join("Tree").join("tree.json"))?;

    let mut active_by_id: HashMap<i32, ActiveSkillData> = HashMap::new();
    for row in active_doc.as_array().ok_or("active.json is not array")? {
        let Some(sid) = row
            .get("selfId")
            .and_then(Value::as_i64)
            .and_then(|v| i32::try_from(v).ok())
        else {
            continue;
        };
        let tpl = row.get("template");
        let time = row.get("time");
        let name = tpl
            .and_then(|t| t.get("name"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let passive = tpl
            .and_then(|t| t.get("passive"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let spell = tpl
            .and_then(|t| t.get("spell"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let distance = tpl
            .and_then(|t| t.get("distance"))
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        let reuse = time
            .and_then(|t| t.get("reuse"))
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        let buff = time
            .and_then(|t| t.get("buff"))
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        let mut levels = Vec::new();
        if let Some(arr) = row.get("levels").and_then(Value::as_array) {
            for lv in arr {
                let level = lv
                    .get("level")
                    .and_then(Value::as_i64)
                    .and_then(|v| i32::try_from(v).ok())
                    .unwrap_or(1);
                let power = lv.get("power").and_then(Value::as_f64).unwrap_or(0.0);
                let lv_reuse = lv.get("reuse").and_then(Value::as_f64);
                let item_id = lv
                    .get("itemId")
                    .and_then(Value::as_i64)
                    .and_then(|v| i32::try_from(v).ok())
                    .unwrap_or(0);
                let item_count = lv
                    .get("itemCount")
                    .and_then(Value::as_i64)
                    .and_then(|v| i32::try_from(v).ok())
                    .unwrap_or(0);
                levels.push(ActiveSkillLevelData {
                    level,
                    power,
                    reuse: lv_reuse,
                    item_id,
                    item_count,
                });
            }
        }
        active_by_id.insert(
            sid,
            ActiveSkillData {
                self_id: sid,
                name,
                passive,
                spell,
                distance,
                reuse,
                buff,
                levels,
            },
        );
    }

    let mut trees: BTreeMap<u32, Vec<TreeEntryData>> = BTreeMap::new();
    for cls in tree_doc.as_array().ok_or("tree.json is not array")? {
        let Some(cid) = cls
            .get("classId")
            .and_then(Value::as_u64)
            .and_then(|v| u32::try_from(v).ok())
        else {
            continue;
        };
        let mut entries = Vec::new();
        if let Some(skills) = cls.get("skills").and_then(Value::as_array) {
            for sk in skills {
                let Some(sid) = sk
                    .get("selfId")
                    .and_then(Value::as_i64)
                    .and_then(|v| i32::try_from(v).ok())
                else {
                    continue;
                };
                let mut lvs = Vec::new();
                if let Some(arr) = sk.get("levels").and_then(Value::as_array) {
                    for lv in arr {
                        let level = lv
                            .get("level")
                            .and_then(Value::as_i64)
                            .and_then(|v| i32::try_from(v).ok())
                            .unwrap_or(1);
                        let p_level = lv
                            .get("pLevel")
                            .and_then(Value::as_i64)
                            .and_then(|v| i32::try_from(v).ok())
                            .unwrap_or(1);
                        lvs.push((level, p_level));
                    }
                }
                entries.push(TreeEntryData {
                    self_id: sid,
                    levels: lvs,
                });
            }
        }
        trees.insert(cid, entries);
    }

    let mut pairs_checked = 0usize;
    let mut by_reason: BTreeMap<String, usize> = BTreeMap::new();
    let mut all_violations: Vec<BotSkillLegalityViolation> = Vec::new();

    for &class_id in trees.keys() {
        let lineage = class_lineage(class_id);
        for &level in BOT_AUDIT_LEVELS {
            pairs_checked += 1;
            let mut candidates: Vec<EvaluatedSkill> = Vec::new();

            for &cid in &lineage {
                let Some(entries) = trees.get(&cid) else {
                    continue;
                };
                for entry in entries {
                    let Some(&(sk_level, p_level)) = entry
                        .levels
                        .iter()
                        .filter(|&&(_, pl)| pl <= level)
                        .max_by_key(|&&(lv, _)| lv)
                    else {
                        continue;
                    };
                    let Some(def) = active_by_id.get(&entry.self_id) else {
                        continue;
                    };
                    if def.passive {
                        continue;
                    }
                    let Some(lv_def) = def
                        .levels
                        .iter()
                        .find(|l| l.level == sk_level)
                        .or_else(|| def.levels.last())
                    else {
                        continue;
                    };
                    let semantic = resolve_rule(
                        def.self_id,
                        lv_def.level,
                        &def.name,
                        lv_def.power,
                        def.buff,
                        def.spell,
                        def.distance,
                    );
                    if semantic.target != "enemy"
                        || !matches!(
                            semantic.skill_type.as_str(),
                            "damage" | "damageEffect" | "deathLink" | "fatal"
                        )
                    {
                        continue;
                    }
                    let magic = semantic.is_magic.unwrap_or(def.spell);
                    let power = semantic.power.unwrap_or(lv_def.power);
                    let reuse_ms = semantic
                        .reuse_time
                        .or(lv_def.reuse)
                        .unwrap_or(def.reuse);
                    let undead_only = semantic.undead_only;
                    let requires_seed = semantic
                        .condition
                        .as_ref()
                        .is_some_and(|c| !c.elemental_seeds.is_empty());
                    let consumes_semantic_item =
                        semantic.item_consume_id.is_some_and(|id| id > 0.0);
                    let consumes_level_item = lv_def.item_id > 0 && lv_def.item_count > 0;

                    candidates.push(EvaluatedSkill {
                        skill_id: def.self_id,
                        name: def.name.clone(),
                        level: lv_def.level,
                        p_level,
                        magic,
                        power,
                        reuse_ms,
                        undead_only,
                        requires_seed,
                        consumes_semantic_item,
                        consumes_level_item,
                    });
                }
            }

            if candidates.is_empty() {
                continue;
            }

            // Determine whether this class/level has a legal spammable core offensive skill
            // of the same magic/phys mode.
            let has_spammable_magic = candidates.iter().any(|c| {
                c.magic
                    && !c.undead_only
                    && !c.requires_seed
                    && !c.consumes_semantic_item
                    && !c.consumes_level_item
                    && c.reuse_ms < LONG_REUSE_THRESHOLD_MS
            });
            let has_spammable_phys = candidates.iter().any(|c| {
                !c.magic
                    && !c.undead_only
                    && !c.requires_seed
                    && !c.consumes_semantic_item
                    && !c.consumes_level_item
                    && c.reuse_ms < LONG_REUSE_THRESHOLD_MS
            });

            // Simulate the EXACT selection currently implemented in `bot_visibility.rs::class_offensive_skill`.
            let selected = candidates
                .iter()
                .filter(|c| {
                    if guards.filters_undead_only && c.undead_only {
                        return false;
                    }
                    if guards.filters_elemental_seeds && c.requires_seed {
                        return false;
                    }
                    if guards.filters_semantic_item_consume && c.consumes_semantic_item {
                        return false;
                    }
                    if guards.filters_level_item_consume && c.consumes_level_item {
                        return false;
                    }
                    if guards.filters_long_reuse && c.reuse_ms >= LONG_REUSE_THRESHOLD_MS {
                        let has_spam = if c.magic {
                            has_spammable_magic
                        } else {
                            has_spammable_phys
                        };
                        if has_spam {
                            return false;
                        }
                    }
                    true
                })
                .max_by_key(|c| (c.magic, c.p_level, c.power.round() as i64, c.level));

            let Some(chosen) = selected else {
                continue;
            };

            let mut reasons = Vec::new();
            if chosen.undead_only {
                reasons.push("undead_only".to_string());
            }
            if chosen.requires_seed {
                reasons.push("elemental_seed_required".to_string());
            }
            if chosen.consumes_semantic_item || chosen.consumes_level_item {
                reasons.push("item_consume_without_items".to_string());
            }
            let has_spam_same_mode = if chosen.magic {
                has_spammable_magic
            } else {
                has_spammable_phys
            };
            if chosen.reuse_ms >= LONG_REUSE_THRESHOLD_MS && has_spam_same_mode {
                reasons.push("long_reuse_over_spammable_nuke".to_string());
            }

            if !reasons.is_empty() {
                for r in &reasons {
                    *by_reason.entry(r.clone()).or_insert(0) += 1;
                }
                all_violations.push(BotSkillLegalityViolation {
                    class_id,
                    level,
                    skill_id: chosen.skill_id,
                    skill_name: chosen.name.clone(),
                    reuse_ms: chosen.reuse_ms,
                    reasons,
                });
            }
        }
    }

    let violations = all_violations.len();
    // Build a representative sample covering every triggered legality reason (undead_only,
    // elemental_seed_required, item_consume_without_items, long_reuse_over_spammable_nuke)
    // so key mage/nuke violations (Disrupt Undead, Inferno, Death Spike, Shadow Spark) are always visible.
    let mut sample_violations = Vec::new();
    let mut seen_idx = HashSet::new();
    for priority_reason in [
        "undead_only",
        "elemental_seed_required",
        "item_consume_without_items",
        "long_reuse_over_spammable_nuke",
    ] {
        let mut taken = 0usize;
        // Prefer magic skills first when sampling long_reuse so Spark/nuke bugs surface immediately.
        for pass in 0..2 {
            for (idx, v) in all_violations.iter().enumerate() {
                if taken >= 10 || sample_violations.len() >= 40 {
                    break;
                }
                if seen_idx.contains(&idx) || !v.reasons.iter().any(|r| r == priority_reason) {
                    continue;
                }
                let is_mage_like = v.skill_id >= 1000;
                if (pass == 0 && !is_mage_like) || (pass == 1 && is_mage_like) {
                    continue;
                }
                seen_idx.insert(idx);
                sample_violations.push(v.clone());
                taken += 1;
            }
        }
    }

    Ok(BotClassSkillLegalityAudit {
        ok: violations == 0,
        violations,
        classes_audited: trees.len(),
        levels_per_class: BOT_AUDIT_LEVELS.len(),
        pairs_checked,
        guards,
        by_reason,
        sample_violations,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_bypass_links_handles_h_and_bare_variants() {
        let html = r#"
            <html><body>
            <a action="bypass -h buy-shop npc">Buy</a>
            <a action="bypass -h html 7060-1">More</a>
            <a action="bypass -h player_help fishing/7561-1.htm">Help</a>
            <a action="bypass talk_select">Quest</a>
            <a action="bypass -h ui-test">Lab</a>
            </body></html>
        "#;
        let links = extract_bypass_links(html);
        assert_eq!(
            links,
            vec![
                "buy-shop npc",
                "html 7060-1",
                "player_help fishing/7561-1.htm",
                "talk_select",
                "ui-test",
            ]
        );
    }

    #[test]
    fn class_lineage_walks_third_to_starter() {
        assert_eq!(class_lineage(94), vec![10, 11, 12, 94]); // Archmage -> Sorcerer -> Human Wizard -> Human Mystic
        assert_eq!(class_lineage(13), vec![10, 11, 13]); // Necromancer
        assert_eq!(class_lineage(16), vec![10, 15, 16]); // Bishop
        assert_eq!(class_lineage(0), vec![0]);
    }

    #[test]
    fn ast_guard_inspector_enforces_real_guards_and_fails_closed() {
        // 1. Fail closed on invalid Rust syntax or missing selector functions.
        assert!(inspect_bot_selector_guards_from_src("fn broken(").is_err());
        assert!(inspect_bot_selector_guards_from_src("fn unrelated() {}").is_err());

        // 2. Bare comments / unused locals mentioning fields do NOT count as real guards.
        let decoy = r#"
            fn offensive_skill_from() {
                // semantic.undead_only, elemental_seeds, item_consume_id, item_id, base_reuse >= 20_000.0
                let _unused = (semantic.undead_only, semantic.item_consume_id, level_def.item_id);
            }
            fn class_offensive_skill() {}
        "#;
        let g_decoy = inspect_bot_selector_guards_from_src(decoy).expect("parse decoy");
        assert!(!g_decoy.filters_undead_only);
        assert!(!g_decoy.filters_elemental_seeds);
        assert!(!g_decoy.filters_semantic_item_consume);
        assert!(!g_decoy.filters_level_item_consume);
        assert!(!g_decoy.filters_item_consume);
        assert!(!g_decoy.filters_long_reuse);

        // 3. Partial item guard (`item_consume_id` without `level_def.item_id`) leaves combined false.
        let partial = r#"
            fn offensive_skill_from() -> Option<i32> {
                if semantic.undead_only { return None; }
                if semantic.item_consume_id.is_some() { return None; }
                Some(1)
            }
            fn class_offensive_skill() {}
        "#;
        let g_partial = inspect_bot_selector_guards_from_src(partial).expect("parse partial");
        assert!(g_partial.filters_undead_only);
        assert!(g_partial.filters_semantic_item_consume);
        assert!(!g_partial.filters_level_item_consume);
        assert!(!g_partial.filters_item_consume);

        // 4. Full AST guards across root + helper function all register true.
        let full = r#"
            fn is_skill_ok() -> bool {
                !semantic.undead_only
                    && semantic.condition.as_ref().is_none_or(|c| c.elemental_seeds.is_empty())
                    && semantic.item_consume_id.is_none()
                    && level_def.item_id == 0
            }
            fn offensive_skill_from() -> Option<i32> {
                if !is_skill_ok() { return None; }
                if base_reuse >= 20_000.0 { return None; }
                Some(1)
            }
            fn class_offensive_skill() {}
        "#;
        let g_full = inspect_bot_selector_guards_from_src(full).expect("parse full");
        assert!(g_full.filters_undead_only);
        assert!(g_full.filters_elemental_seeds);
        assert!(g_full.filters_semantic_item_consume);
        assert!(g_full.filters_level_item_consume);
        assert!(g_full.filters_item_consume);
        assert!(g_full.filters_long_reuse);
    }

    #[test]
    fn overlay_spawn_loaders_parse_nonzero_counts_from_real_data() {
        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(Path::parent)
            .expect("repo root")
            .join("data");
        let mut entries = Vec::new();
        let mut ids = BTreeSet::new();

        let castle_n = load_castle_service_spawns(&data_dir, &mut entries, &mut ids)
            .expect("castle services");
        let ss_n = load_seven_signs_spawns(&data_dir, &mut entries, &mut ids)
            .expect("seven signs");
        let gb_n = load_grand_boss_spawns(&data_dir, &mut entries, &mut ids)
            .expect("grand bosses");

        assert!(castle_n > 0, "expected >0 castle service spawns, got {castle_n}");
        assert!(ss_n > 0, "expected >0 seven signs spawns, got {ss_n}");
        assert!(gb_n > 0, "expected >0 grand boss/minion/ambient spawns, got {gb_n}");
        assert!(!entries.is_empty(), "expected coordinate entries from overlays");
        assert!(!ids.is_empty(), "expected spawned_ids from overlays");
    }
}
