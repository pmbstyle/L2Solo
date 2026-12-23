//! Honest 8-group Base C4 client-perspective subsystem registry and validator.

use std::collections::HashSet;
use std::path::Path;

use serde::Serialize;

/// All 8 mandatory subsystem group IDs for Layer 1 Base C4 verification.
pub const REQUIRED_SUBSYSTEM_GROUP_IDS: [&str; 8] = [
    "lobby_relog_macros_shortcuts",
    "npc_dialogs_town_services",
    "combat_skills_sa_effects",
    "mob_ai_geodata_doors",
    "pets_summons_cubics",
    "economy_shops_wh_trade_craft_manor",
    "clans_wars_alliances_kh_sieges",
    "arena_olympiad_ssq_rift_fishing_epics",
];

const VALID_STATUSES: &str = "verified|partial|unchecked";

/// One subsystem group entry in the Base C4 verification registry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubsystemEntry {
    pub id: String,
    pub title: String,
    pub status: String,
    pub live_oracles: Vec<String>,
    pub open_issues: Vec<String>,
    pub gaps: Vec<String>,
}

/// Counts of subsystem groups by verification status.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct RegistryCounts {
    pub total: usize,
    pub verified: usize,
    pub partial: usize,
    pub unchecked: usize,
}

/// Result of validating the Base C4 subsystem registry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RegistryValidation {
    pub ok: bool,
    pub errors: Vec<String>,
    pub counts: RegistryCounts,
}

fn entry(
    id: &str,
    title: &str,
    status: &str,
    live_oracles: &[&str],
    open_issues: &[&str],
    gaps: &[&str],
) -> SubsystemEntry {
    SubsystemEntry {
        id: id.to_string(),
        title: title.to_string(),
        status: status.to_string(),
        live_oracles: live_oracles.iter().map(|s| (*s).to_string()).collect(),
        open_issues: open_issues.iter().map(|s| (*s).to_string()).collect(),
        gaps: gaps.iter().map(|s| (*s).to_string()).collect(),
    }
}

/// Returns the canonical 8-group Base C4 subsystem registry.
pub fn base_c4_subsystems() -> Vec<SubsystemEntry> {
    vec![
        entry(
            "lobby_relog_macros_shortcuts",
            "Lobby / Relog / Macros / Shortcuts",
            "partial",
            &[
                "crates/l2-base-c4-verifier/src/oracles/lobby_relog.rs",
                "crates/l2-base-c4-verifier/src/smokes/no_bots.rs",
                "crates/l2-base-c4-verifier/src/smokes/exp.rs",
            ],
            &["TON14/L2Solo#485"],
            &[
                "No full DoT/debuff/cooldown relogin persistence matrix (admin buffs persisted in characters.effects)",
                "Open enter_world/logout persistence race tracked in TON14/L2Solo#485",
            ],
        ),
        entry(
            "npc_dialogs_town_services",
            "NPC Dialogs & Town Services",
            "partial",
            &[
                "crates/l2-base-c4-verifier/src/oracles/town_npcs.rs",
                "crates/l2-base-c4-verifier/src/smokes/npc_dialog.rs",
                "crates/l2-base-c4-verifier/src/smokes/echelon2.rs",
            ],
            &[],
            &[
                "smokes/npc_dialog.rs focuses on Giran NPCs; non-Giran town service/bypass coverage incomplete",
            ],
        ),
        entry(
            "combat_skills_sa_effects",
            "Combat / Skills / SA / Effects",
            "partial",
            &[
                "crates/l2-base-c4-verifier/src/oracles/combat_ai_pets.rs",
                "crates/l2-base-c4-verifier/src/smokes/exp.rs",
                "crates/l2-base-c4-verifier/src/smokes/death_quest.rs",
                "crates/l2-base-c4-verifier/src/smokes/no_bots.rs",
            ],
            &[
                "TON14/L2Solo#293",
                "TON14/L2Solo#297",
                "TON14/L2Solo#298",
                "TON14/L2Solo#36",
            ],
            &[
                "Hot-skill heal/fear/confusion/soulshot/DoT-HoT follow-ups (TON14/L2Solo#293)",
                "Stats/posture/mid-cast mute/mid-leg speed follow-ups (TON14/L2Solo#297)",
                "Party loot modes/PartySpelled follow-ups (TON14/L2Solo#298)",
                "Paired ring/earring slot swap (TON14/L2Solo#36)",
                "Conformance unsupported: sa.weapon_procs, effect.damage_reflection (TON14/L2Solo#486), effect.expiry_persistence, damage.target_modifiers",
            ],
        ),
        entry(
            "mob_ai_geodata_doors",
            "Mob AI / Geodata / Doors",
            "partial",
            &[
                "crates/l2-base-c4-verifier/src/oracles/combat_ai_pets.rs",
                "crates/l2-base-c4-verifier/src/smokes/exp.rs",
            ],
            &[],
            &[
                "Missing dedicated live TCP oracle for mob aggro/social/return AI, geodata LoS, and doors",
                "Conformance unsupported: geodata.los, geodata.barrier_siege, geodata.barrier_garden_of_eva, npc.ai.combat_loop",
            ],
        ),
        entry(
            "pets_summons_cubics",
            "Pets / Summons / Cubics",
            "partial",
            &[
                "crates/l2-base-c4-verifier/src/oracles/combat_ai_pets.rs",
                "crates/l2-base-c4-verifier/src/smokes/e2e.rs",
            ],
            &["TON14/L2Solo#344"],
            &[
                "Native pet/cubic lifecycle, summon skill actions, and servitor attack mode missing (TON14/L2Solo#344)",
                "Conformance unsupported: summon.pet_cubic, summon.servitor_lifecycle",
            ],
        ),
        entry(
            "economy_shops_wh_trade_craft_manor",
            "Economy / Shops / Warehouse / CWH / Trade / Private Stores / Craft / Enchant / Manor",
            "partial",
            &[
                "crates/l2-base-c4-verifier/src/oracles/clans_economy_endgame.rs",
                "crates/l2-base-c4-verifier/src/smokes/party_trade.rs",
                "crates/l2-base-c4-verifier/src/smokes/echelon2.rs",
                "crates/l2-base-c4-verifier/src/smokes/e2e.rs",
                "crates/l2-base-c4-verifier/src/smokes/npc_dialog.rs",
            ],
            &["TON14/L2Solo#359", "TON14/L2Solo#485"],
            &[
                "Canonical C4 item and NPC shop numeric audit open (TON14/L2Solo#359)",
                "Private store revision and ground item TTL gaps tracked in TON14/L2Solo#485",
                "Missing dedicated 0-bot live TCP oracle for private stores, CWH, and craft workflows",
                "Conformance unsupported: shop.castle_tax, shop.price_resolution, manor.order_and_trade",
            ],
        ),
        entry(
            "clans_wars_alliances_kh_sieges",
            "Clans / Wars / Alliances / Clan Halls / Sieges",
            "partial",
            &[
                "crates/l2-base-c4-verifier/src/oracles/clans_economy_endgame.rs",
                "crates/l2-base-c4-verifier/src/smokes/e2e.rs",
                "crates/l2-base-c4-verifier/src/smokes/echelon2.rs",
            ],
            &["TON14/L2Solo#212", "TON14/L2Solo#297"],
            &[
                "Clan Hall upgrade fees and Bless Shield MP cost typos (TON14/L2Solo#212)",
                "Missing dedicated live TCP oracle for clan_hall functions, wars, alliances, and full siege artifact capture",
                "Conformance unsupported: clan.level_up_cost, clan_hall.functions, clan_war.period_and_cooldown, alliance.management, siege.artifacts_and_capture, siege.headquarters_and_siege_skills, zone.siege_battlefield",
            ],
        ),
        entry(
            "arena_olympiad_ssq_rift_fishing_epics",
            "Arena / Olympiad / Seven Signs / Rift / Fishing / Epic Bosses",
            "partial",
            &[
                "crates/l2-base-c4-verifier/src/oracles/clans_economy_endgame.rs",
                "crates/l2-base-c4-verifier/src/smokes/e2e.rs",
                "crates/l2-base-c4-verifier/src/smokes/echelon2.rs",
            ],
            &[],
            &[
                "Missing dedicated live TCP oracle for arena combat/death, full Olympiad matches, Rift runs, Fishing loop, and Epic Boss fights",
                "Conformance unsupported/not-executed: arena.giran_zone, olympiad.competition, olympiad.hero_selection_and_status, noblesse.grant_and_status, seven_signs.cycle_periods, seven_signs.dungeon_access, seven_signs.priest_blessing, seven_signs.record_item, fishing.activity, rift.passage_access, npc.grand_boss_overlay, spawn.grand_boss_respawn",
            ],
        ),
    ]
}

/// Validates uniqueness, required IDs, titles, statuses, and referenced oracle file paths.
pub fn validate_subsystem_registry(
    registry: &[SubsystemEntry],
    repo_root: &Path,
) -> RegistryValidation {
    let mut errors = Vec::new();
    let mut seen_ids = HashSet::new();
    let mut counts = RegistryCounts {
        total: registry.len(),
        ..RegistryCounts::default()
    };

    for item in registry {
        if item.id.is_empty() {
            errors.push("registry entry missing id".to_string());
            continue;
        }
        if !seen_ids.insert(item.id.as_str()) {
            errors.push(format!("duplicate subsystem group id: {}", item.id));
        }
        if item.title.trim().is_empty() {
            errors.push(format!("subsystem {} missing title", item.id));
        }
        match item.status.as_str() {
            "verified" => counts.verified += 1,
            "partial" => counts.partial += 1,
            "unchecked" => counts.unchecked += 1,
            other => {
                errors.push(format!(
                    "subsystem {} has invalid status: {other} (expected {VALID_STATUSES})",
                    item.id
                ));
            }
        }
        for oracle_path in &item.live_oracles {
            if oracle_path.is_empty() {
                errors.push(format!(
                    "subsystem {} contains empty liveOracles entry",
                    item.id
                ));
                continue;
            }
            if !repo_root.join(oracle_path).exists() {
                errors.push(format!(
                    "subsystem {} references missing script: {oracle_path}",
                    item.id
                ));
            }
        }
    }

    for req_id in REQUIRED_SUBSYSTEM_GROUP_IDS {
        if !seen_ids.contains(req_id) {
            errors.push(format!("missing required subsystem group: {req_id}"));
        }
    }

    RegistryValidation {
        ok: errors.is_empty(),
        errors,
        counts,
    }
}
