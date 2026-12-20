#![forbid(unsafe_code)]
//! D6 conformance adapters: clan lifecycle, clan wars, siege, Seven Signs,
//! manor/fishing rules that map onto existing pure Rust functions.
//! Runtime-path and data-only vector shapes return `Unsupported` with the
//! concrete gap so the mapping report can route them to a runtime harness.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use l2_c4_rules_verified::death_exp_loss_bps;
use l2_clan_core::clan_rules_ext::{c4_war_declaration, war_declaration, war_relation, WarClanRef, WarRelation};
use l2_clan_core::rules::{member_limit, normalize_name, validate_clan_name};
use l2_cold_world_core::death::{death_no_penalty_reason, DeathPenaltyContext};
use l2_items_core::enchant_rules::valid_enchant_target;
use l2_items_core::extractable_items::{
    parse_extractable_csv, roll_products, ExtractableItemAmount, ExtractableProductGroup,
};
use l2_siege_core::catalog_data::{CASTLE_DEFS, GLUDIO_DEF, GUARD_SKILLS, SIEGE_NPC_TEMPLATES};
use l2_siege_core::manor::{
    harvest_items, harvest_success_chance, seed_by_id, sow_success_chance, strong_multiplier,
};
use l2_siege_core::manor_data::MANOR_SEEDS;
use l2_siege_core::profiles_data::Point3;
use l2_siege_core::rules::{
    contains_area, contains_zone, side, territory_castle_id, SiegeSide, ZoneArea,
};
use l2_siege_core::tax::tax_limit_pct;
use serde_json::{json, Value};

use crate::{
    as_f64, as_i64, b, cmp_b, cmp_f, cmp_i, cmp_s, f, finish, i, s, AdapterFn, Outcome,
};

/// Resolve an adapter for a rule id in this domain.
pub fn adapter(rule: &str) -> Option<AdapterFn> {
    match rule {
        "clan.member_limit" => Some(clan_member_limit),
        "clan.name_validation" => Some(clan_name_validation),
        "clan.creation_requirements" => Some(clan_creation_requirements),
        "clan.invite_conditions" => Some(clan_invite_conditions),
        "clan.invite_acceptance" => Some(clan_invite_acceptance),
        "clan.join_cooldown" => Some(clan_join_cooldown_adapter),
        "clan.membership_exit" => Some(clan_membership_exit),
        "clan.dissolve" => Some(clan_dissolve),
        "clan.privileges" => Some(clan_privileges),
        "clan.title_and_crest" => Some(clan_title_and_crest),
        "clan.level_requirements" => Some(clan_level_requirements),
        "clan.level_up_cost" => Some(clan_level_up_cost),
        "clan_war.declaration_requirements" => Some(clan_war_declaration_requirements),
        "clan_war.direction_and_state" => Some(clan_war_direction_and_state),
        "clan_war.quartering_input" => Some(clan_war_quartering_input),
        "clan_war.relation_bits" => Some(clan_war_relation_bits),
        "siege.side_and_participant" => Some(siege_side_and_participant),
        "siege.zone_and_territory" => Some(siege_zone_and_territory),
        "siege.death_and_restart" => Some(siege_death_and_restart),
        "siege.headquarters_and_siege_skills" => Some(siege_headquarters_and_siege_skills),
        "siege.registration_eligibility" => Some(siege_registration_eligibility),
        "siege.relation_bits" => Some(siege_relation_bits),
        "manor.seed_catalog" => Some(manor_seed_catalog),
        "manor.sow_chance" => Some(manor_sow_chance),
        "manor.harvest_chance_and_yield" => Some(manor_harvest_chance_and_yield),
        "fishing.rod_and_shot" => Some(fishing_rod_and_shot),
        "fishing.extractable_catch" => Some(fishing_extractable_catch),
        "seven_signs.strife_effects" => Some(seven_signs_strife_effects),
        _ => None,
    }
}

fn parts(vector: &Value) -> Option<(&Value, &Value)> {
    let inputs = vector.get("inputs").filter(|v| v.is_object())?;
    let expected = vector.get("expected").filter(|v| v.is_object())?;
    Some((inputs, expected))
}

fn input_num_or_nan(v: Option<&Value>) -> Option<f64> {
    match v {
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::String(raw)) if raw == "NaN" => Some(f64::NAN),
        Some(Value::String(raw)) => raw.parse::<f64>().ok(),
        _ => None,
    }
}

fn flag(v: &Value, key: &str) -> bool {
    match v.get(key) {
        Some(Value::Bool(x)) => *x,
        Some(x) => as_i64(x) == Some(1),
        None => false,
    }
}

fn cmp_opt_s(label: &str, expected: Option<&str>, actual: Option<&str>, diffs: &mut Vec<String>) {
    match (expected, actual) {
        (None, None) => {}
        (Some(e), Some(a)) => cmp_s(label, e, a, diffs),
        (None, Some(a)) => diffs.push(format!("{label}: expected null, actual {a:?}")),
        (Some(e), None) => diffs.push(format!("{label}: expected {e:?}, actual null")),
    }
}

// ---------------------------------------------------------------------------
// clan.member_limit
// ---------------------------------------------------------------------------

fn clan_member_limit(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    let Some(level) = input_num_or_nan(inputs.get("level")) else {
        return Outcome::Unsupported("missing numeric level".into());
    };
    let Some(exp) = expected.get("limit").and_then(as_i64) else {
        return Outcome::Unsupported("expected.limit missing".into());
    };
    let mut diffs = Vec::new();
    cmp_i("limit", exp, member_limit(level) as i64, &mut diffs);
    finish(diffs)
}

// ---------------------------------------------------------------------------
// clan.name_validation
// ---------------------------------------------------------------------------

fn clan_name_validation(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    let raw = match inputs.get("name") {
        Some(Value::String(x)) => x.clone(),
        Some(Value::Null) | None => String::new(),
        _ => return Outcome::Unsupported("name input is not a string".into()),
    };
    let normalized = normalize_name(&raw);
    let result = validate_clan_name(&raw);
    let mut diffs = Vec::new();
    if let Some(exp_ok) = expected.get("ok").and_then(Value::as_bool) {
        cmp_b("ok", exp_ok, result.is_ok(), &mut diffs);
    }
    if let Some(exp_name) = expected.get("name").and_then(Value::as_str) {
        cmp_s("name", exp_name, normalized, &mut diffs);
    }
    if let Some(exp_err) = expected.get("error").and_then(Value::as_str) {
        match &result {
            Ok(_) => diffs.push(format!("error: expected {exp_err:?}, actual null")),
            Err(actual) => cmp_s("error", exp_err, actual, &mut diffs),
        }
    }
    finish(diffs)
}

// ---------------------------------------------------------------------------
// clan_war.declaration_requirements
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn parse_war_clan(
    inputs: &Value,
    exists_key: &str,
    id_key: &str,
    level_key: &str,
    members_key: &str,
    ally_key: &str,
    dissolving_key: &str,
    forced_id: Option<f64>,
) -> Option<WarClanRef> {
    if b(inputs, exists_key) == Some(true) {
        Some(WarClanRef {
            id: Some(forced_id.unwrap_or_else(|| f(inputs, id_key).unwrap_or(0.0))),
            level: f(inputs, level_key).unwrap_or(0.0),
            members: f(inputs, members_key).unwrap_or(0.0),
            ally_id: f(inputs, ally_key).unwrap_or(0.0),
            dissolving_expiry_time: f(inputs, dissolving_key).unwrap_or(0.0),
        })
    } else {
        None
    }
}

fn clan_war_declaration_requirements(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    if b(inputs, "hasWarPrivilege") == Some(false) {
        return Outcome::Unsupported(
            "pure war_declaration has no war-privilege parameter (privilege gate is l2-server runtime)".into(),
        );
    }
    let clan_id = f(inputs, "clanId").unwrap_or(0.0);
    let target_id = f(inputs, "targetId").unwrap_or(0.0);
    let same_clan = b(inputs, "sameClan").unwrap_or(false);
    let resolved_target_id = if same_clan { clan_id } else { target_id };
    let clan = parse_war_clan(
        inputs,
        "clanExists",
        "clanId",
        "clanLevel",
        "clanMembers",
        "allyId",
        "clanDissolving",
        None,
    );
    let target = parse_war_clan(
        inputs,
        "targetExists",
        "targetId",
        "targetLevel",
        "targetMembers",
        "targetAllyId",
        "targetDissolving",
        Some(resolved_target_id),
    );
    let reason = if let Some(mc_enabled) = b(inputs, "memberCountEnabled") {
        c4_war_declaration(
            clan.as_ref(),
            target.as_ref(),
            f(inputs, "outgoingCount").unwrap_or(0.0),
            b(inputs, "replying").unwrap_or(false),
            mc_enabled,
        )
    } else {
        war_declaration(
            clan.as_ref(),
            target.as_ref(),
            f(inputs, "outgoingCount").unwrap_or(0.0),
            b(inputs, "manual").unwrap_or(false),
            b(inputs, "replying").unwrap_or(false),
        )
    };
    let mut diffs = Vec::new();
    if expected.get("reason").is_some() {
        let exp_reason = expected.get("reason").and_then(Value::as_str);
        cmp_opt_s("reason", exp_reason, reason, &mut diffs);
    }
    if let Some(exp_accepted) = expected.get("accepted").and_then(Value::as_bool) {
        cmp_b("accepted", exp_accepted, reason.is_none(), &mut diffs);
    }
    finish(diffs)
}

// ---------------------------------------------------------------------------
// clan_war.direction_and_state
// ---------------------------------------------------------------------------

fn relation_from(v: &Value) -> WarRelation {
    war_relation(
        flag(v, "outgoing"),
        f(v, "outRevision").unwrap_or(0.0),
        flag(v, "incoming"),
        f(v, "inRevision").unwrap_or(0.0),
    )
}

fn check_relation(expected: &Value, rel: &WarRelation, prefix: &str, diffs: &mut Vec<String>) {
    let label = |key: &str| {
        if prefix.is_empty() {
            key.to_string()
        } else {
            format!("{prefix}.{key}")
        }
    };
    if let Some(x) = expected.get("outgoing").and_then(Value::as_bool) {
        cmp_b(&label("outgoing"), x, rel.outgoing, diffs);
    }
    if let Some(x) = expected.get("incoming").and_then(Value::as_bool) {
        cmp_b(&label("incoming"), x, rel.incoming, diffs);
    }
    if let Some(x) = expected.get("mutual").and_then(Value::as_bool) {
        cmp_b(&label("mutual"), x, rel.mutual, diffs);
    }
    if let Some(x) = expected.get("revision").and_then(as_f64) {
        cmp_f(&label("revision"), x, rel.revision, diffs);
    }
    if let Some(x) = expected.get("status").and_then(Value::as_str) {
        cmp_s(&label("status"), x, rel.status, diffs);
    }
}

fn clan_war_direction_and_state(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    let mut diffs = Vec::new();
    if let Some(before) = inputs.get("before").filter(|v| v.is_object()) {
        if let Some(exp_before) = expected.get("before") {
            check_relation(exp_before, &relation_from(before), "before", &mut diffs);
        }
        if let Some(after) = inputs.get("after").filter(|v| v.is_object()) {
            if let Some(exp_after) = expected.get("after") {
                check_relation(exp_after, &relation_from(after), "after", &mut diffs);
            }
        }
        return finish(diffs);
    }
    if let Some(reply) = inputs.get("reply").filter(|v| v.is_object()) {
        let rel = relation_from(reply);
        if let Some(exp_mutual) = expected.get("mutual").and_then(Value::as_bool) {
            cmp_b("mutual", exp_mutual, rel.mutual, &mut diffs);
        }
        return finish(diffs);
    }
    check_relation(expected, &relation_from(inputs), "", &mut diffs);
    finish(diffs)
}

// ---------------------------------------------------------------------------
// clan_war.quartering_input
// ---------------------------------------------------------------------------

fn clan_war_quartering_input(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    let Some(level) = i(inputs, "victimLevel") else {
        return Outcome::Unsupported("missing victimLevel".into());
    };
    let quarter = flag(inputs, "outgoing");
    let bps = death_exp_loss_bps(level.max(0) as u32, quarter);
    let mut diffs = Vec::new();
    if let Some(exp_bps) = expected.get("bps").and_then(as_i64) {
        cmp_i("bps", exp_bps, bps as i64, &mut diffs);
    } else {
        return Outcome::Unsupported("expected.bps missing".into());
    }
    finish(diffs)
}

// ---------------------------------------------------------------------------
// siege.side_and_participant
// ---------------------------------------------------------------------------

fn siege_side_and_participant(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    if let Some(exp_side) = expected.get("side") {
        let owner = i(inputs, "owner").unwrap_or(0) as i32;
        let actor = i(inputs, "actor").unwrap_or(0) as i32;
        let reg = s(inputs, "reg");
        let has_battle = b(inputs, "hasBattle").unwrap_or(false);
        let former = b(inputs, "formerOwner").unwrap_or(false);
        let original = i(inputs, "originalOwner").unwrap_or(0) as i32;
        let actual = side(owner, actor, reg, has_battle, original, former);
        let actual_str = match actual {
            None => None,
            Some(SiegeSide::Defender) => Some("defender"),
            Some(SiegeSide::Attacker) => Some("attacker"),
        };
        let exp_str = if exp_side.is_null() { None } else { exp_side.as_str() };
        if !exp_side.is_null() && exp_str.is_none() {
            return Outcome::Unsupported("expected.side is neither null nor string".into());
        }
        let mut diffs = Vec::new();
        cmp_opt_s("side", exp_str, actual_str, &mut diffs);
        return finish(diffs);
    }
    if expected.get("participant").is_some() {
        return Outcome::Unsupported(
            "siege participant/admitted derivation has no pure fn (l2-server Siege.Runtime); side() covers only the side truth table".into(),
        );
    }
    Outcome::Unsupported("unrecognized siege.side_and_participant shape".into())
}

// ---------------------------------------------------------------------------
// siege.zone_and_territory
// ---------------------------------------------------------------------------

fn parse_zone_area(v: &Value) -> Option<ZoneArea> {
    let bounds_arr = v.get("bounds")?.as_array()?;
    if bounds_arr.len() != 6 {
        return None;
    }
    let mut bounds = [0.0_f64; 6];
    for (k, x) in bounds_arr.iter().enumerate() {
        bounds[k] = as_f64(x)?;
    }
    let mut points = Vec::new();
    if let Some(pts) = v.get("points").and_then(Value::as_array) {
        for p in pts {
            let pair = p.as_array()?;
            if pair.len() < 2 {
                return None;
            }
            points.push([as_f64(&pair[0])?, as_f64(&pair[1])?]);
        }
    }
    Some(ZoneArea { bounds, points })
}

fn count_tax_regions() -> i64 {
    let mut count = 0_i64;
    for rx in 0..=40 {
        for ry in 0..=40 {
            let loc_x = (rx - 20) * 32768 + 1;
            let loc_y = (ry - 18) * 32768 + 1;
            if territory_castle_id(loc_x, loc_y).is_some() {
                count += 1;
            }
        }
    }
    count
}

fn siege_zone_and_territory(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    let mut diffs = Vec::new();
    if let Some(zone) = inputs.get("zone").filter(|v| v.is_object()) {
        let point = Point3 {
            loc_x: f(inputs, "x").unwrap_or(0.0),
            loc_y: f(inputs, "y").unwrap_or(0.0),
            loc_z: f(inputs, "z").unwrap_or(0.0),
        };
        let nested = zone.get("areas").and_then(Value::as_array);
        let inside = if let Some(areas) = nested {
            let mut parsed = Vec::new();
            for a in areas {
                let Some(area) = parse_zone_area(a) else {
                    return Outcome::Unsupported("unsupported nested zone area shape".into());
                };
                parsed.push(area);
            }
            contains_zone(point, &parsed)
        } else {
            let Some(area) = parse_zone_area(zone) else {
                return Outcome::Unsupported("unsupported zone shape".into());
            };
            contains_area(point, &area)
        };
        if let Some(exp_inside) = expected.get("inside").and_then(Value::as_bool) {
            cmp_b("inside", exp_inside, inside, &mut diffs);
        } else {
            return Outcome::Unsupported("expected.inside missing".into());
        }
        return finish(diffs);
    }
    if inputs.get("locX").is_some() && inputs.get("locY").is_some() {
        let loc_x = i(inputs, "locX").unwrap_or(0) as i32;
        let loc_y = i(inputs, "locY").unwrap_or(0) as i32;
        let actual = territory_castle_id(loc_x, loc_y);
        if expected.get("castleId").is_some() {
            let exp = expected.get("castleId").and_then(as_i64);
            match (exp, actual) {
                (None, None) => {}
                (Some(e), Some(a)) => cmp_i("castleId", e, a as i64, &mut diffs),
                (None, Some(a)) => diffs.push(format!("castleId: expected null, actual {a}")),
                (Some(e), None) => diffs.push(format!("castleId: expected {e}, actual null")),
            }
        }
        return finish(diffs);
    }
    if inputs.get("source").is_some() {
        let castles = 1 + CASTLE_DEFS.len() as i64;
        let doors: i64 =
            GLUDIO_DEF.doors.len() as i64 + CASTLE_DEFS.iter().map(|c| c.doors.len() as i64).sum::<i64>();
        let towers: i64 =
            GLUDIO_DEF.towers.len() as i64 + CASTLE_DEFS.iter().map(|c| c.towers.len() as i64).sum::<i64>();
        let artifacts: i64 =
            1 + CASTLE_DEFS.iter().map(|c| c.artifacts.len() as i64).sum::<i64>();
        let npc_templates = SIEGE_NPC_TEMPLATES.len() as i64;
        let unique_guard_skills: HashSet<u32> = GUARD_SKILLS.iter().map(|g| g.skill_id).collect();
        let guard_skills = unique_guard_skills.len() as i64;
        let tax_regions = count_tax_regions();
        let checks = [
            ("castles", castles),
            ("taxRegions", tax_regions),
            ("artifacts", artifacts),
            ("doors", doors),
            ("towers", towers),
            ("npcTemplates", npc_templates),
            ("guardSkills", guard_skills),
        ];
        for (key, actual) in checks {
            if let Some(exp) = expected.get(key).and_then(as_i64) {
                cmp_i(key, exp, actual, &mut diffs);
            }
        }
        if !diffs.is_empty() {
            diffs.push(
                "note: artifacts/doors/towers/npcTemplates expected values (9/81/36/38) equal catalog_data type-brace counts INCLUDING the one struct definition line (CatalogArtifactDef 9=1+8, CatalogDoorDef 81=1+80, CatalogTowerDef 36=1+35, SiegeNpcTemplateDef 38=1+37); pure instance counts across GLUDIO_DEF + CASTLE_DEFS are 8/80/35, SIEGE_NPC_TEMPLATES has 37 rows (no omission: GLUDIO_DEF artifact=1, doors=9, towers=5 are included); gen-d67-vectors.mjs:484 hardcodes 9/81/36/38 and guardSkills=7; GUARD_SKILLS has 82 rows / 37 distinct npc_ids / 4 distinct skill_ids (4026,4027,4045,4290), so guardSkills=7 matches none of the pure catalog counts".to_string(),
            );
        }
        // supportTiers is data-file content not exposed by a pure core function.
        return finish(diffs);
    }
    Outcome::Unsupported("unrecognized siege.zone_and_territory shape".into())
}

// ---------------------------------------------------------------------------
// siege.death_and_restart
// ---------------------------------------------------------------------------

fn siege_death_and_restart(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    if inputs.get("siegeZone").is_some() {
        let level = i(inputs, "level").unwrap_or(0) as i32;
        let ctx = DeathPenaltyContext {
            arena: b(inputs, "arena").unwrap_or(false),
            pvp_zone: b(inputs, "pvpZone").unwrap_or(false),
            siege_zone: b(inputs, "siegeZone").unwrap_or(false),
            siege_participant: b(inputs, "siegeParticipant").unwrap_or(false),
            killer_playable: b(inputs, "killerPlayable").unwrap_or(false),
            killer_siege_npc: b(inputs, "killerSiegeNpc").unwrap_or(false),
            clan_war: b(inputs, "clanWar").unwrap_or(false),
            festival: b(inputs, "festival").unwrap_or(false),
            ..Default::default()
        };
        let reason = death_no_penalty_reason(level, ctx);
        let mut diffs = Vec::new();
        if let Some(exp_np) = expected.get("noPenalty").and_then(Value::as_bool) {
            cmp_b("noPenalty", exp_np, reason.is_some(), &mut diffs);
        }
        if expected.get("reason").is_some() {
            let exp_reason = expected.get("reason").and_then(Value::as_str);
            cmp_opt_s("reason", exp_reason, reason, &mut diffs);
        }
        return finish(diffs);
    }
    if inputs.get("attackerHqAlive").is_some() {
        return Outcome::Unsupported(
            "siege restart destination selection has no pure fn (runtime Siege restartOptions); death_no_penalty_reason covers only death vectors".into(),
        );
    }
    Outcome::Unsupported("unrecognized siege.death_and_restart shape".into())
}

// ---------------------------------------------------------------------------
// manor.seed_catalog
// ---------------------------------------------------------------------------

fn manor_seed_catalog(vector: &Value) -> Outcome {
    let Some((_inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    let mut diffs = Vec::new();
    if let Some(exp) = expected.get("totalSeeds").and_then(as_i64) {
        cmp_i("totalSeeds", exp, MANOR_SEEDS.len() as i64, &mut diffs);
    }
    if let Some(exp) = expected.get("disjointSeedIds").and_then(Value::as_bool) {
        let unique: HashSet<i32> = MANOR_SEEDS.iter().map(|s| s.seed_id).collect();
        cmp_b("disjointSeedIds", exp, unique.len() == MANOR_SEEDS.len(), &mut diffs);
    }
    if let Some(exp) = expected.get("nonC4SeedsAbsent").and_then(Value::as_bool) {
        let absent = seed_by_id(5045).is_none() && seed_by_id(5679).is_none();
        cmp_b("nonC4SeedsAbsent", exp, absent, &mut diffs);
    }
    for (key, seed_id) in [("seed5016", 5016_i32), ("seed6734", 6734_i32)] {
        if let Some(exp) = expected.get(key).and_then(Value::as_object) {
            let actual = seed_by_id(seed_id);
            if let Some(exp_crop) = exp.get("cropId").and_then(as_i64) {
                let got = actual.map(|s| s.crop_id as i64).unwrap_or(-1);
                cmp_i(&format!("{key}.cropId"), exp_crop, got, &mut diffs);
            }
            if let Some(exp_limit) = exp.get("seedLimit").and_then(as_i64) {
                let got = actual.map(|s| s.seed_limit as i64).unwrap_or(-1);
                cmp_i(&format!("{key}.seedLimit"), exp_limit, got, &mut diffs);
            }
            if let Some(exp_limit) = exp.get("cropLimit").and_then(as_i64) {
                let got = actual.map(|s| s.crop_limit as i64).unwrap_or(-1);
                cmp_i(&format!("{key}.cropLimit"), exp_limit, got, &mut diffs);
            }
        }
    }
    // perCastle distribution, mature/primary/secondary IDs and item-catalog
    // presence are data-file fields not exposed by the pure seed catalog.
    finish(diffs)
}

// ---------------------------------------------------------------------------
// manor.sow_chance
// ---------------------------------------------------------------------------

fn manor_sow_chance(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    let Some(player) = i(inputs, "playerLevel") else {
        return Outcome::Unsupported("missing playerLevel".into());
    };
    let Some(target) = i(inputs, "targetLevel") else {
        return Outcome::Unsupported("missing targetLevel".into());
    };
    let seed_id = if let Some(id) = i(inputs, "seedId") {
        id as i32
    } else {
        let Some(seed_level) = i(inputs, "seedLevel") else {
            return Outcome::Unsupported("missing seedLevel".into());
        };
        let alt = b(inputs, "alternative").unwrap_or(false);
        let Some(seed) = MANOR_SEEDS
            .iter()
            .find(|s| s.level as i64 == seed_level && s.alternative == alt)
        else {
            return Outcome::Unsupported("no C4 seed matches seedLevel/alternative".into());
        };
        seed.seed_id
    };
    let actual = sow_success_chance(seed_id, player as i32, target as i32);
    let mut diffs = Vec::new();
    if let Some(exp) = expected.get("chance").and_then(as_i64) {
        cmp_i("chance", exp, actual as i64, &mut diffs);
    } else {
        return Outcome::Unsupported("expected.chance missing".into());
    }
    finish(diffs)
}

// ---------------------------------------------------------------------------
// manor.harvest_chance_and_yield
// ---------------------------------------------------------------------------

fn skill_ids(inputs: &Value) -> Vec<i32> {
    inputs
        .get("skillIds")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(as_i64).map(|x| x as i32).collect())
        .unwrap_or_default()
}

fn manor_harvest_chance_and_yield(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    let mut diffs = Vec::new();
    if inputs.get("seedId").is_some() {
        let Some(seed_id) = i(inputs, "seedId") else {
            return Outcome::Unsupported("bad seedId".into());
        };
        let Some(target) = i(inputs, "targetLevel") else {
            return Outcome::Unsupported("missing targetLevel".into());
        };
        let skills = skill_ids(inputs);
        let mult = strong_multiplier(&skills);
        let item = harvest_items(seed_id as i32, target as i32, &skills);
        if expected.get("item").is_some() {
            match (&item, expected.get("item")) {
                (None, Some(Value::Null)) => {}
                (Some(it), Some(Value::Null)) => diffs.push(format!(
                    "item: expected null, actual {{ selfId: {}, amount: {} }}",
                    it.self_id, it.amount
                )),
                _ => return Outcome::Unsupported("unsupported expected.item shape".into()),
            }
            return finish(diffs);
        }
        if let Some(exp) = expected.get("cropId").and_then(as_i64) {
            match item {
                Some(it) => cmp_i("cropId", exp, it.self_id as i64, &mut diffs),
                None => diffs.push(format!("cropId: expected {exp}, actual no seed")),
            }
        }
        if let Some(exp) = expected.get("amount").and_then(as_i64) {
            match item {
                Some(it) => cmp_i("amount", exp, it.amount as i64, &mut diffs),
                None => diffs.push(format!("amount: expected {exp}, actual no seed")),
            }
        }
        if let Some(exp) = expected.get("multiplier").and_then(as_i64) {
            cmp_i("multiplier", exp, mult as i64, &mut diffs);
        }
        if let Some(exp) = expected.get("targetBonus").and_then(as_i64) {
            let bonus = item.map(|it| it.amount as i64 - mult as i64).unwrap_or(0);
            cmp_i("targetBonus", exp, bonus, &mut diffs);
        }
        return finish(diffs);
    }
    if expected.get("chance").is_some() {
        let Some(player) = i(inputs, "playerLevel") else {
            return Outcome::Unsupported("missing playerLevel".into());
        };
        let Some(target) = i(inputs, "targetLevel") else {
            return Outcome::Unsupported("missing targetLevel".into());
        };
        let actual = harvest_success_chance(player as i32, target as i32);
        if let Some(exp) = expected.get("chance").and_then(as_i64) {
            cmp_i("chance", exp, actual as i64, &mut diffs);
        }
        return finish(diffs);
    }
    if expected.get("multiplier").is_some() {
        let actual = strong_multiplier(&skill_ids(inputs));
        if let Some(exp) = expected.get("multiplier").and_then(as_i64) {
            cmp_i("multiplier", exp, actual as i64, &mut diffs);
        }
        if let Some(exp) = expected.get("expected").and_then(as_i64) {
            cmp_i("expected", exp, actual as i64, &mut diffs);
        }
        return finish(diffs);
    }
    Outcome::Unsupported("unrecognized manor.harvest_chance_and_yield shape".into())
}

// ---------------------------------------------------------------------------
// fishing.rod_and_shot
// ---------------------------------------------------------------------------

fn fishing_rod_and_shot(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    if let Some(item_id) = i(inputs, "itemId") {
        let immune = !valid_enchant_target(
            Some("weapon"),
            Some("weapon"),
            "d",
            "d",
            item_id as i32,
            1,
        );
        let mut diffs = Vec::new();
        if let Some(exp) = expected.get("enchantImmune").and_then(Value::as_bool) {
            cmp_b("enchantImmune", exp, immune, &mut diffs);
        } else {
            return Outcome::Unsupported("expected.enchantImmune missing".into());
        }
        return finish(diffs);
    }
    if expected.get("grades").is_some() {
        return Outcome::Unsupported(
            "rod grade table and item-template presence require the item catalog; no pure fn".into(),
        );
    }
    if inputs.get("hasRod").is_some() {
        return Outcome::Unsupported(
            "fishing shot charge state machine is l2-server runtime (backpack/active skills); no pure fn".into(),
        );
    }
    if inputs.get("skillIds").is_some() {
        return Outcome::Unsupported(
            "fishing shot skill catalog requires active-skill data; no pure fn".into(),
        );
    }
    Outcome::Unsupported("unrecognized fishing.rod_and_shot shape".into())
}

// ---------------------------------------------------------------------------
// fishing.extractable_catch
// ---------------------------------------------------------------------------

fn repo_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        roots.push(cwd);
    }
    roots.push(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    roots
}

fn read_repo_text(rel: &str) -> Option<String> {
    for root in repo_roots() {
        let path = root.join(rel);
        if let Ok(text) = fs::read_to_string(&path) {
            return Some(text);
        }
    }
    None
}

fn chance_value(chance: f64) -> Value {
    if chance.fract() == 0.0 {
        json!(chance as i64)
    } else {
        json!(chance)
    }
}

fn group_to_value(group: &ExtractableProductGroup) -> Option<Value> {
    let single = group.single?;
    if !group.items.is_empty() {
        return None;
    }
    Some(json!({
        "item": single.self_id,
        "amount": single.amount,
        "chance": chance_value(group.chance),
    }))
}

fn fishing_extractable_catch(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    let mut diffs = Vec::new();
    if let Some(rng) = f(inputs, "rng") {
        let Some(pcts) = inputs.get("groupChancesPercent").and_then(Value::as_array) else {
            return Outcome::Unsupported("missing groupChancesPercent".into());
        };
        let mut groups = Vec::new();
        for (k, pct) in pcts.iter().enumerate() {
            let Some(chance) = as_f64(pct) else {
                return Outcome::Unsupported("bad group chance".into());
            };
            groups.push(ExtractableProductGroup {
                single: Some(ExtractableItemAmount {
                    self_id: 1000 + k as i32,
                    amount: 1,
                }),
                items: Vec::new(),
                chance,
            });
        }
        let actual = roll_products(&groups, rng);
        let Some(exp_products) = expected.get("products").and_then(Value::as_array) else {
            return Outcome::Unsupported("expected.products missing".into());
        };
        let actual_json: Vec<Value> = actual
            .iter()
            .map(|p| json!({"item": p.self_id, "amount": p.amount}))
            .collect();
        if actual_json.len() != exp_products.len() {
            diffs.push(format!(
                "products: expected {exp_products:?}, actual {actual_json:?}"
            ));
        } else {
            for (idx, (e, a)) in exp_products.iter().zip(actual_json.iter()).enumerate() {
                if e != a {
                    diffs.push(format!("products[{idx}]: expected {e}, actual {a}"));
                }
            }
        }
        return finish(diffs);
    }
    if expected.get("rows").is_some() {
        let Some(text) = read_repo_text("data/ExtractableItems/extractable_items.csv") else {
            return Outcome::Unsupported("cannot read data/ExtractableItems/extractable_items.csv".into());
        };
        let entries = parse_extractable_csv(&text);
        if let Some(exp_rows) = expected.get("rows").and_then(as_i64) {
            cmp_i("rows", exp_rows, entries.len() as i64, &mut diffs);
        }
        for key in ["sample6481", "sample7631", "sample7757"] {
            let Some(exp) = expected.get(key).and_then(Value::as_object) else {
                continue;
            };
            let Some(self_id) = exp.get("selfId").and_then(as_i64) else {
                continue;
            };
            let Some(entry) = entries.iter().find(|e| e.self_id as i64 == self_id) else {
                diffs.push(format!("{key}: entry {self_id} not parsed"));
                continue;
            };
            if let Some(exp_groups) = exp.get("groups").and_then(Value::as_array) {
                if exp_groups.len() != entry.products.len() {
                    diffs.push(format!(
                        "{key}.groups: expected {} groups, actual {}",
                        exp_groups.len(),
                        entry.products.len()
                    ));
                }
                for (idx, (eg, ag)) in exp_groups.iter().zip(entry.products.iter()).enumerate() {
                    let Some(agv) = group_to_value(ag) else {
                        return Outcome::Unsupported(format!(
                            "{key}.groups[{idx}]: multi-item extractable group shape not covered"
                        ));
                    };
                    if eg != &agv {
                        diffs.push(format!("{key}.groups[{idx}]: expected {eg}, actual {agv}"));
                    }
                }
            }
        }
        return finish(diffs);
    }
    Outcome::Unsupported("unrecognized fishing.extractable_catch shape".into())
}

// ---------------------------------------------------------------------------
// seven_signs.strife_effects
// ---------------------------------------------------------------------------

fn seven_signs_strife_effects(vector: &Value) -> Outcome {
    let Some((_inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    if let Some(limits) = expected.get("limits").and_then(Value::as_object) {
        let mut diffs = Vec::new();
        for (key, strife) in [("0", 0_u8), ("1", 1_u8), ("2", 2_u8)] {
            if let Some(exp) = limits.get(key).and_then(as_i64) {
                cmp_i(&format!("limits.{key}"), exp, tax_limit_pct(strife), &mut diffs);
            }
        }
        return finish(diffs);
    }
    Outcome::Unsupported(
        "seven_signs strife state, door-damage scaling and mercenary rows are runtime/data-only; only tax_limit_pct exists in pure core".into(),
    )
}

// ---------------------------------------------------------------------------
// clan.creation_requirements
// ---------------------------------------------------------------------------

fn strict_cmp(expected: &Value, actual: &Value) -> Outcome {
    if expected.as_object().is_some_and(|m| m.is_empty()) {
        return Outcome::Unsupported("empty expected object".into());
    }
    let mut diffs = Vec::new();
    super::d4::cmp_value("out", expected, actual, &mut diffs);
    finish(diffs)
}

fn strict_flag(v: &Value, key: &str) -> Result<bool, String> {
    match v.get(key) {
        Some(Value::Bool(x)) => Ok(*x),
        Some(x) => match as_i64(x) {
            Some(0) => Ok(false),
            Some(1) => Ok(true),
            _ => Err(format!("{key}: expected bool or 0/1, got {x}")),
        },
        None => Err(format!("{key}: missing")),
    }
}

fn clan_creation_requirements(vector: &Value) -> Outcome {
    use l2_clan_core::lifecycle::check_clan_creation;
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    let (Some(level_i), Some(clan_id), Some(name), Some(now), Some(join_exp), Some(create_exp), Some(name_exists)) = (
        i(inputs, "level"),
        i(inputs, "clanId"),
        s(inputs, "name"),
        i(inputs, "now"),
        i(inputs, "joinExpiry"),
        i(inputs, "createExpiry"),
        b(inputs, "nameExists"),
    ) else {
        return Outcome::Unsupported("clan.creation_requirements: incomplete inputs".into());
    };
    let Ok(level) = i32::try_from(level_i) else {
        return Outcome::Unsupported("clan.creation_requirements: level out of i32".into());
    };
    let res = check_clan_creation(level, clan_id, name, now, join_exp, create_exp, name_exists);
    if res.ok {
        strict_cmp(
            expected,
            &json!({
                "ok": true,
                "name": res.name,
                "level": res.level,
                "privileges": res.privileges,
                "joinExpiry": res.join_expiry,
                "createExpiry": res.create_expiry,
            }),
        )
    } else {
        let mut obj = serde_json::Map::new();
        obj.insert("ok".into(), json!(false));
        obj.insert("code".into(), json!(res.code));
        if expected.get("name").is_some() {
            obj.insert("name".into(), json!(res.name));
        }
        strict_cmp(expected, &Value::Object(obj))
    }
}

// ---------------------------------------------------------------------------
// clan.invite_conditions
// ---------------------------------------------------------------------------

fn clan_invite_conditions(vector: &Value) -> Outcome {
    use l2_clan_core::lifecycle::check_clan_invite;
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    let (
        Some(in_clan),
        Some(priv_i),
        Some(target_exists),
        Some(target_self),
        Some(penalty),
        Some(target_clan_id),
        Some(target_join_expiry),
        Some(member_count),
        Some(clan_level_i),
        Some(now),
    ) = (
        b(inputs, "inClan"),
        i(inputs, "privileges"),
        b(inputs, "targetExists"),
        b(inputs, "targetSelf"),
        i(inputs, "clanInvitePenalty"),
        i(inputs, "targetClanId"),
        i(inputs, "targetJoinExpiry"),
        i(inputs, "memberCount"),
        i(inputs, "clanLevel"),
        i(inputs, "now"),
    ) else {
        return Outcome::Unsupported("clan.invite_conditions: incomplete inputs".into());
    };
    let (Ok(privileges), Ok(clan_level)) = (i32::try_from(priv_i), i32::try_from(clan_level_i)) else {
        return Outcome::Unsupported("clan.invite_conditions: integer out of i32".into());
    };
    match check_clan_invite(
        in_clan,
        privileges,
        target_exists,
        target_self,
        penalty,
        target_clan_id,
        target_join_expiry,
        member_count,
        clan_level,
        now,
    ) {
        Ok(()) => strict_cmp(expected, &json!({ "ok": true })),
        Err(code) => strict_cmp(expected, &json!({ "ok": false, "code": code })),
    }
}

fn clan_invite_acceptance(vector: &Value) -> Outcome {
    use l2_clan_core::lifecycle::check_clan_invite_acceptance;
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    let (
        Some(answer_i),
        Some(invite_valid),
        Some(target_still_clanless),
        Some(inviter_still_in_clan),
        Some(inviter_priv_i),
        Some(target_join_expiry),
        Some(member_count),
        Some(clan_level_i),
        Some(now),
    ) = (
        i(inputs, "answer"),
        b(inputs, "inviteValid"),
        b(inputs, "targetStillClanless"),
        b(inputs, "inviterStillInClan"),
        i(inputs, "inviterPrivileges"),
        i(inputs, "targetJoinExpiry"),
        i(inputs, "memberCount"),
        i(inputs, "clanLevel"),
        i(inputs, "now"),
    ) else {
        return Outcome::Unsupported("clan.invite_acceptance: incomplete inputs".into());
    };
    let (Ok(answer), Ok(inviter_privileges), Ok(clan_level)) = (
        i32::try_from(answer_i),
        i32::try_from(inviter_priv_i),
        i32::try_from(clan_level_i),
    ) else {
        return Outcome::Unsupported("clan.invite_acceptance: integer out of i32".into());
    };
    match check_clan_invite_acceptance(
        answer,
        invite_valid,
        target_still_clanless,
        inviter_still_in_clan,
        inviter_privileges,
        target_join_expiry,
        member_count,
        clan_level,
        now,
    ) {
        Ok(out) => strict_cmp(
            expected,
            &json!({
                "ok": true,
                "code": Value::Null,
                "applied": out.applied,
                "privileges": out.privileges,
                "joinExpiry": out.join_expiry,
                "createExpiry": out.create_expiry,
            }),
        ),
        Err(code) => strict_cmp(
            expected,
            &json!({
                "ok": false,
                "code": code,
                "applied": false,
            }),
        ),
    }
}

fn clan_join_cooldown_adapter(vector: &Value) -> Outcome {
    use l2_clan_core::lifecycle::clan_join_cooldown;
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    let (Some(removed_at), Some(now)) = (i(inputs, "removedAt"), i(inputs, "now")) else {
        return Outcome::Unsupported("clan.join_cooldown: missing removedAt/now".into());
    };
    let st = clan_join_cooldown(removed_at, now);
    strict_cmp(
        expected,
        &json!({
            "joinExpiry": st.join_expiry,
            "remainingMs": st.remaining_ms,
            "canJoin": st.can_join,
            "canCreate": st.can_create,
            "remainingText": st.remaining_text,
        }),
    )
}

fn clan_membership_exit(vector: &Value) -> Outcome {
    use l2_clan_core::lifecycle::check_clan_exit;
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    let (Some(action), Some(in_clan), Some(is_leader), Some(actor_is_leader), Some(target_self), Some(target_exists), Some(now)) = (
        s(inputs, "action"),
        b(inputs, "inClan"),
        b(inputs, "isLeader"),
        b(inputs, "actorIsLeader"),
        b(inputs, "targetSelf"),
        b(inputs, "targetExists"),
        i(inputs, "now"),
    ) else {
        return Outcome::Unsupported("clan.membership_exit: incomplete inputs".into());
    };
    match check_clan_exit(action, in_clan, is_leader, actor_is_leader, target_self, target_exists, now) {
        Ok(out) => strict_cmp(
            expected,
            &json!({
                "ok": true,
                "code": Value::Null,
                "clanId": out.clan_id,
                "privileges": out.privileges,
                "title": out.title,
                "joinExpiry": out.join_expiry,
            }),
        ),
        Err(code) => strict_cmp(expected, &json!({ "ok": false, "code": code })),
    }
}

fn clan_dissolve(vector: &Value) -> Outcome {
    use l2_clan_core::lifecycle::check_clan_dissolve;
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    let (Some(in_clan), Some(is_leader), Some(hall)) = (
        b(inputs, "inClan"),
        b(inputs, "isLeader"),
        b(inputs, "hallOwnedOrBid"),
    ) else {
        return Outcome::Unsupported("clan.dissolve: incomplete inputs".into());
    };
    match check_clan_dissolve(in_clan, is_leader, hall) {
        Ok(()) => {
            if expected.get("nameReusable").is_some()
                || expected.get("memberClanId").is_some()
                || expected.get("memberPrivileges").is_some()
                || expected.get("memberTitle").is_some()
                || expected.get("memberJoinExpiry").is_some()
                || expected.get("memberCreateExpiry").is_some()
            {
                return Outcome::Unsupported(
                    "clan.dissolve: post-dissolve member/name-reuse contract not computed by pure check_clan_dissolve".into(),
                );
            }
            strict_cmp(expected, &json!({ "ok": true, "code": Value::Null }))
        }
        Err(code) => strict_cmp(expected, &json!({ "ok": false, "code": code })),
    }
}

fn clan_privileges(vector: &Value) -> Outcome {
    use l2_clan_core::lifecycle::*;
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    if inputs.get("constants").is_some() {
        return strict_cmp(
            expected,
            &json!({
                "constants": {
                    "JOIN": CLAN_PRIV_JOIN,
                    "GIVE_TITLE": CLAN_PRIV_GIVE_TITLE,
                    "VIEW_WAREHOUSE": CLAN_PRIV_VIEW_WAREHOUSE,
                    "MANAGE_CREST": CLAN_PRIV_MANAGE_CREST,
                    "CH_OPEN_DOOR": CLAN_PRIV_CH_OPEN_DOOR,
                    "CS_OPEN_DOOR": CLAN_PRIV_CS_OPEN_DOOR,
                    "CS_OTHER_RIGHTS": CLAN_PRIV_CS_OTHER_RIGHTS,
                    "CS_DISMISS": CLAN_PRIV_CS_DISMISS,
                    "CL_CLAN_WAR": CLAN_PRIV_CL_CLAN_WAR,
                    "ALL": CLAN_PRIV_ALL,
                },
                "mask": CLAN_PRIV_ALL,
            }),
        );
    }
    let (Some(is_leader), Some(actor_in_clan), Some(target_self), Some(target_in_clan), Some(raw)) = (
        b(inputs, "isLeader"),
        b(inputs, "actorInClan"),
        b(inputs, "targetSelf"),
        b(inputs, "targetInClan"),
        f(inputs, "raw"),
    ) else {
        return Outcome::Unsupported("clan.privileges: incomplete inputs".into());
    };
    match check_set_clan_privileges(is_leader, actor_in_clan, target_self, target_in_clan, raw) {
        Ok(value) => strict_cmp(expected, &json!({ "ok": true, "value": value })),
        Err(code) => strict_cmp(expected, &json!({ "ok": false, "code": code })),
    }
}

fn clan_title_and_crest(vector: &Value) -> Outcome {
    use l2_clan_core::lifecycle::{check_set_clan_crest, check_set_clan_title};
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    if let Some(title) = s(inputs, "title") {
        let (Some(in_clan), Some(priv_i), Some(lvl_i), Some(target_in_clan)) = (
            b(inputs, "inClan"),
            i(inputs, "privileges"),
            i(inputs, "clanLevel"),
            b(inputs, "targetInClan"),
        ) else {
            return Outcome::Unsupported("clan.title_and_crest: incomplete title inputs".into());
        };
        let (Ok(privileges), Ok(clan_level)) = (i32::try_from(priv_i), i32::try_from(lvl_i)) else {
            return Outcome::Unsupported("clan.title_and_crest: integer out of i32".into());
        };
        return match check_set_clan_title(in_clan, privileges, clan_level, target_in_clan, title) {
            Ok(()) => strict_cmp(expected, &json!({ "ok": true, "title": title })),
            Err(code) => strict_cmp(expected, &json!({ "ok": false, "code": code })),
        };
    }
    if let Some(len_i) = i(inputs, "length") {
        let (Some(in_clan), Some(priv_i), Some(dissolving), Some(lvl_i)) = (
            b(inputs, "inClan"),
            i(inputs, "privileges"),
            b(inputs, "dissolving"),
            i(inputs, "clanLevel"),
        ) else {
            return Outcome::Unsupported("clan.title_and_crest: incomplete crest inputs".into());
        };
        let (Ok(privileges), Ok(clan_level), Ok(length)) = (
            i32::try_from(priv_i),
            i32::try_from(lvl_i),
            usize::try_from(len_i),
        ) else {
            return Outcome::Unsupported("clan.title_and_crest: integer out of range".into());
        };
        return match check_set_clan_crest(in_clan, privileges, dissolving, clan_level, length) {
            Ok(true) => {
                if expected.get("crestId").is_some() {
                    return Outcome::Unsupported(
                        "clan.title_and_crest: crestId allocation/reset not computed by pure check_set_clan_crest".into(),
                    );
                }
                strict_cmp(expected, &json!({ "ok": true, "deleted": true }))
            }
            Ok(false) => {
                if expected.get("highRange").is_some() {
                    return Outcome::Unsupported(
                        "clan.title_and_crest: highRange crest ID allocator contract not computed by pure check_set_clan_crest".into(),
                    );
                }
                strict_cmp(
                    expected,
                    &json!({ "ok": true, "deleted": false, "byteLength": length }),
                )
            }
            Err(code) => strict_cmp(expected, &json!({ "ok": false, "code": code })),
        };
    }
    Outcome::Unsupported("clan.title_and_crest: unrecognized shape".into())
}

fn clan_level_requirements(vector: &Value) -> Outcome {
    use l2_clan_core::lifecycle::clan_level_requirement;
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    let Some(lvl_i) = i(inputs, "currentLevel") else {
        return Outcome::Unsupported("clan.level_requirements: missing currentLevel".into());
    };
    let Ok(lvl) = i32::try_from(lvl_i) else {
        return Outcome::Unsupported("clan.level_requirements: level out of i32".into());
    };
    match clan_level_requirement(lvl) {
        Some(req) => strict_cmp(
            expected,
            &json!({
                "nextLevel": req.next_level,
                "sp": req.sp,
                "adena": req.adena,
                "itemId": req.item_id,
                "cap": req.cap,
            }),
        ),
        None => strict_cmp(
            expected,
            &json!({
                "nextLevel": Value::Null,
                "sp": Value::Null,
                "adena": Value::Null,
                "itemId": Value::Null,
                "cap": l2_clan_core::lifecycle::CLAN_MAX_LEVEL,
            }),
        ),
    }
}

// ---------------------------------------------------------------------------
// clan.level_up_cost
// ---------------------------------------------------------------------------

fn clan_level_up_cost(vector: &Value) -> Outcome {
    use l2_clan_core::lifecycle::check_clan_level_up;
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    let eval_one = |obj: &Value| -> Option<Value> {
        let lvl = i32::try_from(i(obj, "level")?).ok()?;
        let is_leader = b(obj, "isLeader")?;
        let dissolving = b(obj, "dissolving")?;
        let sp = i(obj, "sp")?;
        let adena = i(obj, "adena")?;
        let proof = match obj.get("proofItemId") {
            None | Some(Value::Null) => None,
            Some(v) => Some(u32::try_from(as_i64(v)?).ok()?),
        };
        Some(match check_clan_level_up(lvl, is_leader, dissolving, sp, adena, proof) {
            Ok(out) => json!({
                "ok": true,
                "code": Value::Null,
                "nextLevel": out.next_level,
                "spAfter": out.sp_after,
                "adenaAfter": out.adena_after,
                "consumedItemId": out.consumed_item_id,
            }),
            Err(code) => json!({ "ok": false, "code": code }),
        })
    };
    if inputs.get("first").is_some() || inputs.get("second").is_some() {
        return Outcome::Unsupported(
            "clan.level_up_cost: sequential runtime atomicity/serialization not verified by pure check_clan_level_up".into(),
        );
    }
    if expected.get("rollback").is_some() || expected.get("atomic").is_some() {
        return Outcome::Unsupported(
            "clan.level_up_cost: rollback/atomicity contract not computed by pure check_clan_level_up".into(),
        );
    }
    let Some(res) = eval_one(inputs) else {
        return Outcome::Unsupported("clan.level_up_cost: incomplete inputs".into());
    };
    strict_cmp(expected, &res)
}

// ---------------------------------------------------------------------------
// clan_war.relation_bits
// ---------------------------------------------------------------------------

fn clan_war_relation_bits(vector: &Value) -> Outcome {
    use l2_clan_core::lifecycle::clan_war_relation_bits;
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    let (Some(outgoing), Some(incoming)) = (b(inputs, "outgoing"), b(inputs, "incoming")) else {
        return Outcome::Unsupported("clan_war.relation_bits: missing outgoing/incoming".into());
    };
    let (bits, auto_attackable, non_decl) = clan_war_relation_bits(outgoing, incoming);
    strict_cmp(
        expected,
        &json!({
            "bits": bits,
            "autoAttackable": auto_attackable,
            "nonDeclarationBitSet": non_decl,
        }),
    )
}

// ---------------------------------------------------------------------------
// siege.headquarters_and_siege_skills
// ---------------------------------------------------------------------------

fn siege_headquarters_and_siege_skills(vector: &Value) -> Outcome {
    use l2_siege_core::rules::{check_hq_placement, classify_siege_skill};
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    if inputs.get("inHqField").is_some() || inputs.get("existingHq").is_some() {
        if let Some(skill_v) = inputs.get("skillId") {
            let Ok(skill_id) = as_i64(skill_v).and_then(|v| i32::try_from(v).ok()).ok_or(()) else {
                return Outcome::Unsupported("siege.hq: invalid skillId".into());
            };
            if skill_id != l2_siege_core::rules::HEADQUARTERS {
                return Outcome::Unsupported("siege.hq: unexpected skillId for HQ branch".into());
            }
        }
        if expected.get("flagHpTemplateDriven").is_some()
            || expected.get("consumesSkillItem").is_some()
        {
            return Outcome::Unsupported(
                "siege.hq: consumesSkillItem/flagHpTemplateDriven runtime contract not yet implemented".into(),
            );
        }
        let (
            Some(active),
            Some(attacker),
            Some(leader),
            Some(level_i),
            Some(in_hq_field),
            Some(in_no_hq_area),
            Some(in_castle_grounds),
            Some(on_dry_ground),
            Some(existing_hq),
        ) = (
            b(inputs, "active"),
            b(inputs, "attacker"),
            b(inputs, "leader"),
            i(inputs, "level"),
            b(inputs, "inHqField"),
            b(inputs, "inNoHqArea"),
            b(inputs, "inCastleGrounds"),
            b(inputs, "onDryGround"),
            b(inputs, "existingHq"),
        ) else {
            return Outcome::Unsupported("siege.hq: incomplete inputs".into());
        };
        let Ok(level) = i32::try_from(level_i) else {
            return Outcome::Unsupported("siege.hq: level out of i32".into());
        };
        let ok = check_hq_placement(
            active,
            attacker,
            leader,
            level,
            in_hq_field,
            in_no_hq_area,
            in_castle_grounds,
            on_dry_ground,
            existing_hq,
        );
        return strict_cmp(expected, &json!({ "ok": ok }));
    }
    let (Some(skill_i), Some(attacker), Some(leader), Some(level_i), Some(active)) = (
        i(inputs, "skillId"),
        b(inputs, "attacker"),
        b(inputs, "leader"),
        i(inputs, "level"),
        b(inputs, "active"),
    ) else {
        return Outcome::Unsupported("siege.skills: incomplete inputs".into());
    };
    let (Ok(skill_id), Ok(level)) = (i32::try_from(skill_i), i32::try_from(level_i)) else {
        return Outcome::Unsupported("siege.skills: integer out of i32".into());
    };
    let (usable, door_only, consumes_item) =
        classify_siege_skill(skill_id, active, attacker, leader, level);
    strict_cmp(
        expected,
        &json!({
            "usable": usable,
            "doorOnly": door_only,
            "consumesItem": consumes_item,
        }),
    )
}

// ---------------------------------------------------------------------------
// siege.registration_eligibility
// ---------------------------------------------------------------------------

fn siege_registration_eligibility(vector: &Value) -> Outcome {
    use l2_siege_core::rules::check_siege_registration;
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    let has_clan = match strict_flag(inputs, "hasClan") {
        Ok(v) => v,
        Err(msg) => return Outcome::Unsupported(format!("siege.registration_eligibility: {msg}")),
    };
    let (
        Some(is_leader),
        Some(level_i),
        Some(active),
        Some(now),
        Some(starts_at),
        Some(lead),
        Some(owns_another_castle),
        Some(action),
        Some(has_player_owner),
        Some(is_owner),
    ) = (
        b(inputs, "isLeader"),
        i(inputs, "level"),
        b(inputs, "active"),
        i(inputs, "now"),
        i(inputs, "startsAt"),
        i(inputs, "lead"),
        b(inputs, "ownsAnotherCastle"),
        s(inputs, "action"),
        b(inputs, "hasPlayerOwner"),
        b(inputs, "isOwner"),
    ) else {
        return Outcome::Unsupported("siege.registration_eligibility: incomplete inputs".into());
    };
    let Ok(level) = i32::try_from(level_i) else {
        return Outcome::Unsupported("siege.registration_eligibility: level out of i32".into());
    };
    let res = check_siege_registration(
        has_clan,
        is_leader,
        level,
        active,
        now,
        starts_at,
        lead,
        owns_another_castle,
        action,
        has_player_owner,
        is_owner,
    );
    let mut obj = serde_json::Map::new();
    obj.insert("ok".into(), json!(res.ok));
    obj.insert("code".into(), json!(res.code));
    obj.insert("registrationOpen".into(), json!(res.registration_open));
    if let Some(p) = res.pending {
        obj.insert("pending".into(), json!(p));
    }
    if let Some(a) = res.approved {
        obj.insert("approved".into(), json!(a));
    }
    strict_cmp(expected, &Value::Object(obj))
}

// ---------------------------------------------------------------------------
// siege.relation_bits
// ---------------------------------------------------------------------------

fn siege_relation_bits(vector: &Value) -> Outcome {
    use l2_siege_core::rules::siege_relation_bits;
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    let (
        Some(active),
        Some(participant),
        Some(attacker),
        Some(viewer_active),
        Some(viewer_participant),
        Some(viewer_attacker),
        Some(same_clan),
    ) = (
        b(inputs, "active"),
        b(inputs, "participant"),
        b(inputs, "attacker"),
        b(inputs, "viewerActive"),
        b(inputs, "viewerParticipant"),
        b(inputs, "viewerAttacker"),
        b(inputs, "sameClan"),
    ) else {
        return Outcome::Unsupported("siege.relation_bits: incomplete inputs".into());
    };
    let (bits, auto_attackable) = siege_relation_bits(
        active,
        participant,
        attacker,
        viewer_active,
        viewer_participant,
        viewer_attacker,
        same_clan,
    );
    strict_cmp(
        expected,
        &json!({
            "bits": bits,
            "autoAttackable": auto_attackable,
        }),
    )
}

#[allow(dead_code)]
fn template(vector: &serde_json::Value) -> Outcome {
    let _ = vector;
    Outcome::Unsupported("not implemented".to_string())
}
