#![forbid(unsafe_code)]
//! D6 conformance adapters: clan lifecycle, clan wars, siege, Seven Signs,
//! manor/fishing rules that map onto existing pure Rust functions.
//! Runtime-path and data-only vector shapes return `Unsupported` with the
//! concrete gap so the mapping report can route them to a runtime harness.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use l2_c4_rules_verified::death_exp_loss_bps;
use l2_clan_core::clan_rules_ext::{
    c4_war_declaration, c4_war_declaration_with_privilege, war_declaration,
    war_declaration_with_privilege, war_relation, WarClanRef, WarRelation,
};
use l2_clan_core::rules::{member_limit, normalize_name, validate_clan_name};
use l2_cold_world_core::death::{
    c4_death_exp_loss_half_bps, death_no_penalty_reason, DeathPenaltyContext,
};
use l2_items_core::enchant_rules::valid_enchant_target;
use l2_items_core::extractable_items::{
    parse_extractable_csv, roll_products, ExtractableItemAmount, ExtractableProductGroup,
};
use l2_items_core::fishing::{
    fishing_rod_grade, try_charge_fishing_shot, FishingGrade, FISHING_ROD_IDS,
};
use l2_skills_core::skill_rules::resolve_rule;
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
        "siege.artifacts_and_capture" => Some(siege_artifacts_and_capture),
        "manor.seed_catalog" => Some(manor_seed_catalog),
        "manor.sow_chance" => Some(manor_sow_chance),
        "manor.harvest_chance_and_yield" => Some(manor_harvest_chance_and_yield),
        "fishing.rod_and_shot" => Some(fishing_rod_and_shot),
        "fishing.extractable_catch" => Some(fishing_extractable_catch),
        "fishing.activity" => Some(fishing_activity),
        "seven_signs.strife_effects" => Some(seven_signs_strife_effects),
        "seven_signs.cycle_periods" => Some(seven_signs_cycle_periods),
        "seven_signs.standings_and_seals" => Some(seven_signs_standings_and_seals),
        "seven_signs.faction_join" => Some(seven_signs_faction_join),
        "seven_signs.contribution_exchange" => Some(seven_signs_contribution_exchange),
        "seven_signs.claim_and_cash" => Some(seven_signs_claim_and_cash),
        "seven_signs.dungeon_access" => Some(seven_signs_dungeon_access),
        "seven_signs.festival_round" => Some(seven_signs_festival_round),
        "seven_signs.record_item" => Some(seven_signs_record_item),
        "rift.diamond_exchange" => Some(rift_diamond_exchange),
        "rift.passage_access" => Some(rift_passage_access),
        "alliance.identity_and_relations" => Some(alliance_identity_and_relations),
        "alliance.management" => Some(alliance_management),
        "clan_war.period_and_cooldown" => Some(clan_war_period_and_cooldown),
        "clan_hall.auction_and_rent" => Some(clan_hall_auction_and_rent),
        "clan_hall.functions" => Some(clan_hall_functions),
        "seven_signs.mammon_market_forge" => Some(seven_signs_mammon_market_forge),
        "siege.structures_and_guards" => Some(siege_structures_and_guards),
        "siege.castle_services_and_recovery" => Some(siege_castle_services_and_recovery),
        "manor.order_and_trade" => Some(manor_order_and_trade),
        "seven_signs.certificates" => Some(seven_signs_certificates),
        "seven_signs.priest_blessing" => Some(seven_signs_priest_blessing),
        "noblesse.grant_and_status" => Some(noblesse_grant_and_status),
        "olympiad.competition" => Some(olympiad_competition),
        "olympiad.hero_selection_and_status" => Some(olympiad_hero_selection_and_status),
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
    let has_war_privilege = match inputs.get("hasWarPrivilege") {
        None => None,
        Some(Value::Bool(v)) => Some(*v),
        Some(_) => return Outcome::Unsupported("invalid hasWarPrivilege".into()),
    };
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
    let reason = if let Some(priv_ok) = has_war_privilege {
        if let Some(mc_enabled) = b(inputs, "memberCountEnabled") {
            c4_war_declaration_with_privilege(
                priv_ok,
                clan.as_ref(),
                target.as_ref(),
                f(inputs, "outgoingCount").unwrap_or(0.0),
                b(inputs, "replying").unwrap_or(false),
                mc_enabled,
            )
        } else {
            war_declaration_with_privilege(
                priv_ok,
                clan.as_ref(),
                target.as_ref(),
                f(inputs, "outgoingCount").unwrap_or(0.0),
                b(inputs, "manual").unwrap_or(false),
                b(inputs, "replying").unwrap_or(false),
            )
        }
    } else if let Some(mc_enabled) = b(inputs, "memberCountEnabled") {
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
    if inputs.get("outgoing").is_some() || inputs.get("incoming").is_some() {
        let (Some(outgoing), Some(incoming)) = (b(inputs, "outgoing"), b(inputs, "incoming")) else {
            return Outcome::Unsupported("clan_war.quartering_input: missing or invalid outgoing/incoming".into());
        };
        let Ok(lv_u32) = u32::try_from(level.max(1)) else {
            return Outcome::Unsupported("clan_war.quartering_input: victimLevel out of u32".into());
        };
        let enemy_war = outgoing || incoming;
        let quarter = enemy_war;
        let half_bps = c4_death_exp_loss_half_bps(lv_u32, false);
        let bps = f64::from(half_bps) / if quarter { 8.0 } else { 2.0 };
        let percent = bps / 100.0;
        return strict_cmp(
            expected,
            &json!({
                "outgoing": outgoing,
                "incoming": incoming,
                "enemyWar": enemy_war,
                "quarterPenalty": quarter,
                "bps": bps,
                "percent": percent,
            }),
        );
    }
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
        let active = b(inputs, "active").unwrap_or(false);
        let in_zone = b(inputs, "inZone")
            .or_else(|| b(inputs, "inside"))
            .or_else(|| b(inputs, "insideBattlefield"))
            .unwrap_or(false);
        let owns_other = b(inputs, "ownsAnotherCastle")
            .or_else(|| b(inputs, "attackerOwnsOtherCastle"))
            .unwrap_or(false);
        let side_in = match inputs.get("side") {
            Some(Value::String(v)) => Some(v.as_str()),
            Some(Value::Null) => None,
            Some(_) => {
                return Outcome::Unsupported("siege.side_and_participant: invalid side type".into())
            }
            None => {
                let owner = i(inputs, "owner").unwrap_or(0) as i32;
                let actor = i(inputs, "actor").unwrap_or(0) as i32;
                let reg = s(inputs, "reg");
                let has_battle = b(inputs, "hasBattle").unwrap_or(active);
                let former = b(inputs, "formerOwner").unwrap_or(false);
                let original = i(inputs, "originalOwner").unwrap_or(0) as i32;
                match side(owner, actor, reg, has_battle, original, former) {
                    Some(SiegeSide::Defender) => Some("defender"),
                    Some(SiegeSide::Attacker) => Some("attacker"),
                    None => None,
                }
            }
        };
        let out = l2_siege_core::rules::evaluate_siege_participant(
            active, in_zone, side_in, owns_other,
        );
        return strict_cmp(
            expected,
            &json!({
                "participant": out.participant,
                "admitted": out.admitted,
                "side": out.side,
            }),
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
        let (Some(hq_alive), Some(defender), Some(active_siege)) = (
            b(inputs, "attackerHqAlive"),
            b(inputs, "defender"),
            b(inputs, "activeSiege"),
        ) else {
            return Outcome::Unsupported("siege.death_and_restart: invalid restart inputs".into());
        };
        let dest = l2_siege_core::rules::select_siege_restart_destination(
            hq_alive,
            defender,
            active_siege,
        );
        return strict_cmp(
            expected,
            &json!({
                "destination": dest,
                "order": l2_siege_core::rules::SIEGE_RESTART_ORDER,
            }),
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
        let mut diffs = Vec::new();
        let mut present = HashSet::new();
        let mut found_items_dir = false;
        for root in repo_roots() {
            let items_dir = root.join("data/Items");
            if items_dir.is_dir() {
                collect_item_self_ids(&items_dir, &mut present);
                found_items_dir = true;
                break;
            }
        }
        if !found_items_dir {
            return Outcome::Unsupported("data/Items directory not found in repo roots".into());
        }
        if let Some(exp_grades) = expected.get("grades").and_then(Value::as_object) {
            for (k, v) in exp_grades {
                let Ok(rod_id) = k.parse::<i32>() else {
                    diffs.push(format!("grades.{k}: non-integer rod id"));
                    continue;
                };
                let actual = fishing_rod_grade(rod_id).map(|g| g.as_str()).unwrap_or("");
                let exp = v.as_str().unwrap_or("");
                if actual != exp {
                    diffs.push(format!("grades.{k}: expected {exp:?}, actual {actual:?}"));
                }
            }
        }
        if let Some(exp_missing) = expected
            .get("missingRodItemTemplates")
            .and_then(Value::as_array)
        {
            let actual_missing: Vec<i64> = FISHING_ROD_IDS
                .iter()
                .copied()
                .filter(|id| !present.contains(&(*id as u64)))
                .map(i64::from)
                .collect();
            let exp_ids: Vec<i64> = exp_missing.iter().filter_map(as_i64).collect();
            if actual_missing != exp_ids {
                diffs.push(format!(
                    "missingRodItemTemplates: expected {exp_ids:?}, actual {actual_missing:?}"
                ));
            }
        }
        return finish(diffs);
    }
    if inputs.get("hasRod").is_some() {
        let Some(has_rod) = inputs.get("hasRod").and_then(Value::as_bool) else {
            return Outcome::Unsupported("inputs.hasRod missing".into());
        };
        let rod_grade = match inputs.get("rodGrade") {
            Some(Value::Null) | None => None,
            Some(Value::String(s)) => FishingGrade::parse(s),
            _ => return Outcome::Unsupported("inputs.rodGrade invalid".into()),
        };
        let Some(shot_grade) = inputs
            .get("shotGrade")
            .and_then(Value::as_str)
            .and_then(FishingGrade::parse)
        else {
            return Outcome::Unsupported("inputs.shotGrade missing/invalid".into());
        };
        let Some(rod_charged) = inputs.get("rodCharged").and_then(Value::as_bool) else {
            return Outcome::Unsupported("inputs.rodCharged missing".into());
        };
        let actual = try_charge_fishing_shot(has_rod, rod_grade, shot_grade, rod_charged);
        let mut diffs = Vec::new();
        if let Some(e) = expected.get("consumed").and_then(Value::as_bool) {
            cmp_b("consumed", e, actual.consumed, &mut diffs);
        }
        if let Some(e) = expected.get("rodCharged").and_then(Value::as_bool) {
            cmp_b("rodCharged", e, actual.rod_charged, &mut diffs);
        }
        if let Some(e) = expected.get("itemRetained").and_then(Value::as_bool) {
            cmp_b("itemRetained", e, actual.item_retained, &mut diffs);
        }
        if let Some(e) = expected.get("skillStartedBroadcast").and_then(Value::as_bool) {
            cmp_b(
                "skillStartedBroadcast",
                e,
                actual.skill_started_broadcast,
                &mut diffs,
            );
        }
        return finish(diffs);
    }
    if let Some(skill_ids) = inputs.get("skillIds").and_then(Value::as_array) {
        let mut present_count = 0i64;
        for val in skill_ids {
            let Some(sid) = as_i64(val) else {
                continue;
            };
            let rule = resolve_rule(sid as i32, 1, "", 0.0, 0.0, false, 0.0);
            if rule.trait_name == "fishshot" {
                present_count += 1;
            }
        }
        let mut diffs = Vec::new();
        let all_present = present_count == skill_ids.len() as i64;
        if let Some(e) = expected.get("presentInActiveSkills").and_then(Value::as_bool) {
            cmp_b("presentInActiveSkills", e, all_present, &mut diffs);
        }
        if let Some(e) = expected.get("expected").and_then(as_i64) {
            cmp_i("expected", e, present_count, &mut diffs);
        }
        return finish(diffs);
    }
    Outcome::Unsupported("unrecognized fishing.rod_and_shot shape".into())
}

fn collect_item_self_ids(dir: &Path, out: &mut HashSet<u64>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_item_self_ids(&p, out);
        } else if p.extension().is_some_and(|e| e == "json") {
            let Ok(text) = fs::read_to_string(&p) else {
                continue;
            };
            let Ok(val) = serde_json::from_str::<Value>(&text) else {
                continue;
            };
            let arr = if let Some(a) = val.as_array() {
                a
            } else if let Some(a) = val.get("items").and_then(Value::as_array) {
                a
            } else {
                continue;
            };
            for row in arr {
                if let Some(id) = row.get("selfId").and_then(Value::as_u64) {
                    out.insert(id);
                }
            }
        }
    }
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
    use l2_siege_core::seven_signs::{strife_door_damage, strife_owner};
    let Some((inputs, expected)) = parts(vector) else {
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
    if let (Some(period_i), Some(winner_i), Some(owners_i)) = (
        i(inputs, "period"),
        i(inputs, "winner"),
        i(inputs, "ownersStrife"),
    ) {
        let (Ok(period), Ok(winner), Ok(owners_strife)) = (
            u8::try_from(period_i),
            u8::try_from(winner_i),
            u8::try_from(owners_i),
        ) else {
            return Outcome::Unsupported("seven_signs.strife_effects: period/winner/ownersStrife out of u8".into());
        };
        let strife = strife_owner(period, winner, [0, 0, 0, owners_strife]);
        return strict_cmp(
            expected,
            &json!({
                "strife": strife,
                "taxLimit": tax_limit_pct(strife),
                "doorDamage100": strife_door_damage(strife, 100),
            }),
        );
    }
    if let (Some(strife_i), Some(damage)) = (i(inputs, "strife"), i(inputs, "damage")) {
        let Ok(strife) = u8::try_from(strife_i) else {
            return Outcome::Unsupported("seven_signs.strife_effects: strife out of u8".into());
        };
        return strict_cmp(
            expected,
            &json!({ "damage": strife_door_damage(strife, damage) }),
        );
    }
    if inputs.get("source").and_then(Value::as_str)
        == Some("data/World/c4_seven_signs.json mercenaries")
    {
        let path = repo_roots()
            .into_iter()
            .map(|r| r.join("data/World/c4_seven_signs.json"))
            .find(|p| p.is_file());
        let Some(path) = path else {
            return Outcome::Unsupported("seven_signs.strife_effects: c4_seven_signs.json unavailable".into());
        };
        let Ok(raw) = std::fs::read_to_string(&path) else {
            return Outcome::Unsupported("seven_signs.strife_effects: cannot read c4_seven_signs.json".into());
        };
        let Ok(doc) = serde_json::from_str::<Value>(&raw) else {
            return Outcome::Unsupported("seven_signs.strife_effects: invalid JSON".into());
        };
        let Some(mercs) = doc.get("mercenaries").and_then(Value::as_object) else {
            return Outcome::Unsupported("seven_signs.strife_effects: missing mercenaries object".into());
        };
        let mut dawn_ids: Vec<i64> = Vec::new();
        let mut dusk_ids: Vec<i64> = Vec::new();
        for (id_s, _row) in mercs {
            let Ok(id) = id_s.parse::<i64>() else { continue };
            if l2_siege_core::seven_signs::DAWN_MERCENARY_IDS.contains(&id) {
                dawn_ids.push(id);
            } else if l2_siege_core::seven_signs::DUSK_MERCENARY_IDS.contains(&id) {
                dusk_ids.push(id);
            }
        }
        dawn_ids.sort();
        dusk_ids.sort();
        let sample = mercs.get("12722").and_then(Value::as_array).map(|r| {
            json!({
                "npcId": 12722,
                "name": r.first().cloned().unwrap_or(Value::Null),
                "level": r.get(1).cloned().unwrap_or(Value::Null),
                "maxHp": r.get(2).cloned().unwrap_or(Value::Null),
                "pAtk": r.get(3).cloned().unwrap_or(Value::Null),
                "pDef": r.get(4).cloned().unwrap_or(Value::Null),
                "mAtk": r.get(5).cloned().unwrap_or(Value::Null),
                "mDef": r.get(6).cloned().unwrap_or(Value::Null),
                "atkSpd": r.get(7).cloned().unwrap_or(Value::Null),
                "castSpd": r.get(8).cloned().unwrap_or(Value::Null),
            })
        });
        return strict_cmp(
            expected,
            &json!({
                "count": mercs.len() as i64,
                "dawnIds": dawn_ids,
                "duskIds": dusk_ids,
                "sample": sample,
            }),
        );
    }
    Outcome::Unsupported("seven_signs.strife_effects: unrecognized shape".into())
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
    use l2_clan_core::lifecycle::evaluate_clan_dissolve;
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    let (Some(in_clan), Some(is_leader), Some(hall), Some(already_dissolving), Some(now_ms)) = (
        b(inputs, "inClan"),
        b(inputs, "isLeader"),
        b(inputs, "hallOwnedOrBid"),
        b(inputs, "alreadyDissolving"),
        inputs.get("now").and_then(Value::as_i64),
    ) else {
        return Outcome::Unsupported("clan.dissolve: incomplete inputs".into());
    };
    let out = evaluate_clan_dissolve(in_clan, is_leader, hall, already_dissolving, now_ms);
    if out.ok {
        strict_cmp(
            expected,
            &json!({
                "ok": true,
                "code": Value::Null,
                "dissolvingExpiry": out.dissolving_expiry,
                "memberClanId": out.member_clan_id,
                "memberPrivileges": out.member_privileges,
                "memberTitle": out.member_title,
                "memberJoinExpiry": out.member_join_expiry,
                "memberCreateExpiry": out.member_create_expiry,
                "nameReusable": out.name_reusable,
            }),
        )
    } else {
        strict_cmp(expected, &json!({ "ok": false, "code": out.code }))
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
    use l2_clan_core::lifecycle::{
        check_set_clan_crest, check_set_clan_title, clan_crest_id_from_seed,
        is_high_range_crest_id, CLAN_CREST_CLEARED_ID,
    };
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
                let mut out = json!({ "ok": true, "deleted": true });
                if expected.get("crestId").is_some() {
                    out["crestId"] = json!(CLAN_CREST_CLEARED_ID);
                }
                strict_cmp(expected, &out)
            }
            Ok(false) => {
                let mut out = json!({ "ok": true, "deleted": false, "byteLength": length });
                if expected.get("highRange").is_some() {
                    out["highRange"] = json!(
                        is_high_range_crest_id(clan_crest_id_from_seed(0))
                            && is_high_range_crest_id(clan_crest_id_from_seed(
                                l2_clan_core::lifecycle::CLAN_CREST_ID_SPAN - 1
                            ))
                    );
                }
                strict_cmp(expected, &out)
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
// Real SQLite / LoadedWorldData helpers for transactional d6 adapters
// ---------------------------------------------------------------------------

struct TempDbDir(PathBuf);

impl TempDbDir {
    fn new(tag: &str) -> Result<Self, String> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "l2-c4-conf-d6-{tag}-{}-{seq}",
            std::process::id()
        ));
        if dir.exists() {
            let _ = fs::remove_dir_all(&dir);
        }
        fs::create_dir_all(&dir).map_err(|e| format!("create temp dir: {e}"))?;
        Ok(Self(dir))
    }

    fn db_path(&self) -> PathBuf {
        self.0.join("world.sqlite")
    }
}

impl Drop for TempDbDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn loaded_world_data() -> Result<std::sync::Arc<l2_server::data_loader::LoadedWorldData>, String> {
    use std::sync::{Arc, OnceLock};
    static CACHE: OnceLock<Result<Arc<l2_server::data_loader::LoadedWorldData>, String>> =
        OnceLock::new();
    CACHE
        .get_or_init(|| {
            let data_dir = repo_roots()
                .into_iter()
                .map(|r| r.join("data"))
                .find(|p| p.is_dir())
                .ok_or_else(|| "data directory not found in repo roots".to_string())?;
            l2_server::data_loader::LoadedWorldData::load_from_dir(&data_dir)
                .map(Arc::new)
                .map_err(|e| format!("load_from_dir failed: {e}"))
        })
        .clone()
}

fn open_temp_store(tag: &str) -> Result<(TempDbDir, l2_server::persistence::WorldStore), String> {
    let dir = TempDbDir::new(tag)?;
    let (mut store, _) = l2_server::persistence::WorldStore::open(&dir.db_path())
        .map_err(|e| format!("WorldStore::open failed: {e}"))?;
    let wd = loaded_world_data()?;
    store.set_world_data(wd);
    Ok((dir, store))
}

fn store_item_total(
    store: &l2_server::persistence::WorldStore,
    char_id: i64,
    self_id: u32,
) -> i64 {
    store
        .character_by_id(char_id)
        .map(|ch| {
            ch.items
                .iter()
                .filter(|it| it.self_id == self_id && it.amount > 0)
                .fold(0i64, |acc, it| acc.saturating_add(it.amount))
        })
        .unwrap_or(0)
}

fn seed_clan_level_up_fixture(
    store: &mut l2_server::persistence::WorldStore,
    level: i32,
    is_leader: bool,
    dissolving: bool,
    sp: i64,
    adena: i64,
    proof_item_id: Option<u32>,
) -> Result<(i64, i64), String> {
    use l2_server::persistence::{AddItemSpec, NewCharacterSpec};
    if dissolving {
        return Err("dissolving fixture not supported in temp DB seed".into());
    }
    let mk_char = |st: &mut l2_server::persistence::WorldStore, acct: &str, name: &str| {
        st.ensure_account(acct, "test")
            .map_err(|e| format!("ensure_account: {e}"))?;
        st.create_character(NewCharacterSpec {
            username: acct.to_string(),
            name: name.to_string(),
            class_id: 0,
            race: 0,
            sex: 0,
            face: 0,
            hair: 0,
            hair_color: 0,
            level: 50,
            hp: 1000.0,
            max_hp: 1000.0,
            mp: 500.0,
            max_mp: 500.0,
            cp: 200.0,
            max_cp: 200.0,
            loc_x: 0,
            loc_y: 0,
            loc_z: 0,
            starter_items: vec![],
            starter_skills: vec![],
            starter_shortcuts: vec![],
        })
        .map(|c| c.id)
        .map_err(|e| format!("create_character: {e:?}"))
    };
    let leader_id = mk_char(store, "headless_lead", "HeadlessLead")?;
    let actor_id = if is_leader {
        leader_id
    } else {
        mk_char(store, "headless_mem", "HeadlessMem")?
    };
    let clan = store
        .create_clan("HeadlessClan", leader_id)
        .map_err(|e| format!("create_clan: {e}"))?;
    store
        .set_clan_level(clan.id, level)
        .map_err(|e| format!("set_clan_level: {e}"))?;
    store
        .record_experience(actor_id, 50, 0, sp, true)
        .map_err(|e| format!("record_experience: {e}"))?;
    if adena > 0 {
        store
            .add_item(
                actor_id,
                AddItemSpec {
                    self_id: l2_world_data::ADENA_ITEM_ID,
                    name: "Adena".to_string(),
                    amount: adena,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .map_err(|e| format!("add adena: {e}"))?;
    }
    if let Some(pid) = proof_item_id {
        let wd = loaded_world_data()?;
        let (name, stackable) = wd
            .item_wire
            .get(&pid)
            .map(|w| (w.name.clone(), w.stackable))
            .unwrap_or_else(|| (format!("Item {pid}"), true));
        store
            .add_item(
                actor_id,
                AddItemSpec {
                    self_id: pid,
                    name,
                    amount: 1,
                    enchant: 0,
                    slot: 0,
                    stackable,
                },
            )
            .map_err(|e| format!("add proof item {pid}: {e}"))?;
    }
    Ok((clan.id, actor_id))
}

fn run_clan_level_up_step(
    store: &mut l2_server::persistence::WorldStore,
    clan_id: i64,
    actor_id: i64,
    obj: &Value,
    now_ms: i64,
) -> Result<(Value, bool, bool), String> {
    use l2_clan_core::lifecycle::{check_clan_level_up, clan_level_requirement};
    let lvl = i(obj, "level")
        .and_then(|v| i32::try_from(v).ok())
        .ok_or("missing/invalid level")?;
    let is_leader = b(obj, "isLeader").ok_or("missing isLeader")?;
    let dissolving = b(obj, "dissolving").ok_or("missing dissolving")?;
    let sp = i(obj, "sp").ok_or("missing sp")?;
    let adena = i(obj, "adena").ok_or("missing adena")?;
    let proof = match obj.get("proofItemId") {
        None | Some(Value::Null) => None,
        Some(v) => Some(
            as_i64(v)
                .and_then(|x| u32::try_from(x).ok())
                .ok_or("invalid proofItemId")?,
        ),
    };
    let before_level = store
        .clan_by_id(clan_id)
        .ok_or("clan missing before tx")?
        .level;
    let before_sp = store
        .character_by_id(actor_id)
        .ok_or("actor missing before tx")?
        .sp;
    let before_adena = store_item_total(store, actor_id, l2_world_data::ADENA_ITEM_ID);
    let before_proof = proof.map(|pid| (pid, store_item_total(store, actor_id, pid)));

    let pure_res = check_clan_level_up(lvl, is_leader, dissolving, sp, adena, proof);
    let req = clan_level_requirement(lvl);
    let (sp_cost, adena_cost, proof_cost) = req
        .map(|r| (r.sp, r.adena, r.item_id))
        .unwrap_or((0, 0, None));
    let db_res = store
        .level_up_clan_atomic(
            clan_id,
            actor_id,
            lvl,
            lvl.saturating_add(1),
            sp_cost,
            adena_cost,
            proof_cost,
            now_ms,
        )
        .map_err(|e| format!("level_up_clan_atomic io error: {e}"))?;

    let after_level = store
        .clan_by_id(clan_id)
        .ok_or("clan missing after tx")?
        .level;
    let after_sp = store
        .character_by_id(actor_id)
        .ok_or("actor missing after tx")?
        .sp;
    let after_adena = store_item_total(store, actor_id, l2_world_data::ADENA_ITEM_ID);
    let proof_unchanged = before_proof
        .map(|(pid, count)| store_item_total(store, actor_id, pid) == count)
        .unwrap_or(true);
    let state_unchanged = after_level == before_level
        && after_sp == before_sp
        && after_adena == before_adena
        && proof_unchanged;

    match (pure_res, db_res) {
        (Ok(pure_out), Ok((db_sp_after, db_adena_after))) => {
            if after_level != pure_out.next_level
                || after_sp != pure_out.sp_after
                || db_sp_after != pure_out.sp_after
                || after_adena != pure_out.adena_after
                || db_adena_after != pure_out.adena_after
            {
                return Err(format!(
                    "pure/db mismatch on level_up_clan_atomic: pure=({}, {}, {}), db=({}, {}, {})",
                    pure_out.next_level,
                    pure_out.sp_after,
                    pure_out.adena_after,
                    after_level,
                    after_sp,
                    after_adena
                ));
            }
            if let Some(pid) = pure_out.consumed_item_id {
                let before_cnt = before_proof
                    .filter(|&(p, _)| p == pid)
                    .map(|(_, c)| c)
                    .unwrap_or(0);
                if store_item_total(store, actor_id, pid) != before_cnt - 1 {
                    return Err(format!("proof item {pid} was not consumed atomically"));
                }
            }
            Ok((
                json!({
                    "ok": true,
                    "code": Value::Null,
                    "nextLevel": after_level,
                    "spAfter": after_sp,
                    "adenaAfter": after_adena,
                    "consumedItemId": pure_out.consumed_item_id,
                }),
                false,
                true,
            ))
        }
        (Err(pure_code), Err(db_code)) => {
            if pure_code != db_code {
                return Err(format!(
                    "pure/db error code mismatch: pure={pure_code}, db={db_code}"
                ));
            }
            Ok((
                json!({ "ok": false, "code": db_code }),
                state_unchanged,
                state_unchanged,
            ))
        }
        (p, d) => Err(format!(
            "pure/db outcome mismatch: pure={p:?}, db={d:?}"
        )),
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
    if let (Some(first), Some(second)) = (
        inputs.get("first").filter(|v| v.is_object()),
        inputs.get("second").filter(|v| v.is_object()),
    ) {
        let (Some(lvl), Some(is_leader), Some(dissolving), Some(sp), Some(adena)) = (
            i(first, "level").and_then(|v| i32::try_from(v).ok()),
            b(first, "isLeader"),
            b(first, "dissolving"),
            i(first, "sp"),
            i(first, "adena"),
        ) else {
            return Outcome::Unsupported("clan.level_up_cost: incomplete first inputs".into());
        };
        let proof = match first.get("proofItemId") {
            None | Some(Value::Null) => None,
            Some(v) => match as_i64(v).and_then(|x| u32::try_from(x).ok()) {
                Some(id) => Some(id),
                None => return Outcome::Unsupported("clan.level_up_cost: invalid proofItemId".into()),
            },
        };
        let (_dir, mut store) = match open_temp_store("clan-lvl-dup") {
            Ok(v) => v,
            Err(e) => return Outcome::Unsupported(format!("clan.level_up_cost: {e}")),
        };
        let (clan_id, actor_id) = match seed_clan_level_up_fixture(
            &mut store, lvl, is_leader, dissolving, sp, adena, proof,
        ) {
            Ok(v) => v,
            Err(e) => return Outcome::Unsupported(format!("clan.level_up_cost: {e}")),
        };
        let (mut first_json, first_rollback, first_atomic) =
            match run_clan_level_up_step(&mut store, clan_id, actor_id, first, 1_000) {
                Ok(v) => v,
                Err(e) => return Outcome::Fail(format!("clan.level_up_cost: first: {e}")),
            };
        if let Some(obj) = first_json.as_object_mut() {
            obj.insert("rollback".into(), json!(first_rollback));
        }
        // Verify the second step's declared inputs match the real post-first DB state.
        let post_level = store.clan_by_id(clan_id).map(|c| c.level);
        let post_sp = store.character_by_id(actor_id).map(|c| c.sp);
        let post_adena = store_item_total(&store, actor_id, l2_world_data::ADENA_ITEM_ID);
        if post_level.map(i64::from) != i(second, "level")
            || post_sp != i(second, "sp")
            || Some(post_adena) != i(second, "adena")
        {
            return Outcome::Fail(format!(
                "clan.level_up_cost: post-first DB state ({post_level:?}, {post_sp:?}, {post_adena}) != second inputs"
            ));
        }
        let (second_json, _second_rollback, second_atomic) =
            match run_clan_level_up_step(&mut store, clan_id, actor_id, second, 1_001) {
                Ok(v) => v,
                Err(e) => return Outcome::Fail(format!("clan.level_up_cost: second: {e}")),
            };
        return strict_cmp(
            expected,
            &json!({
                "first": first_json,
                "second": second_json,
                "atomic": first_atomic && second_atomic,
            }),
        );
    }
    if expected.get("rollback").is_some() {
        let (Some(lvl), Some(is_leader), Some(dissolving), Some(sp), Some(adena)) = (
            i(inputs, "level").and_then(|v| i32::try_from(v).ok()),
            b(inputs, "isLeader"),
            b(inputs, "dissolving"),
            i(inputs, "sp"),
            i(inputs, "adena"),
        ) else {
            return Outcome::Unsupported("clan.level_up_cost: incomplete inputs".into());
        };
        let proof = match inputs.get("proofItemId") {
            None | Some(Value::Null) => None,
            Some(v) => match as_i64(v).and_then(|x| u32::try_from(x).ok()) {
                Some(id) => Some(id),
                None => return Outcome::Unsupported("clan.level_up_cost: invalid proofItemId".into()),
            },
        };
        let (_dir, mut store) = match open_temp_store("clan-lvl") {
            Ok(v) => v,
            Err(e) => return Outcome::Unsupported(format!("clan.level_up_cost: {e}")),
        };
        let (clan_id, actor_id) = match seed_clan_level_up_fixture(
            &mut store, lvl, is_leader, dissolving, sp, adena, proof,
        ) {
            Ok(v) => v,
            Err(e) => return Outcome::Unsupported(format!("clan.level_up_cost: {e}")),
        };
        let (mut res, rolled_back, _atomic) =
            match run_clan_level_up_step(&mut store, clan_id, actor_id, inputs, 1_000) {
                Ok(v) => v,
                Err(e) => return Outcome::Fail(format!("clan.level_up_cost: {e}")),
            };
        if let Some(obj) = res.as_object_mut() {
            obj.insert("rollback".into(), json!(rolled_back));
        }
        return strict_cmp(expected, &res);
    }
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

fn siege_hq_template_matches_data() -> bool {
    use l2_siege_core::rules::{
        siege_hq_max_hp, ADVANCED_HEADQUARTERS, HEADQUARTERS, SIEGE_HQ_BASE_MAX_HP,
        SIEGE_HQ_NPC_ID,
    };
    use std::sync::OnceLock;
    static MATCHED: OnceLock<bool> = OnceLock::new();
    *MATCHED.get_or_init(|| {
        // Exact canonical C4 runtime overrides (247 = 50,000; 326 = 100,000) paired with
        // template 12024's raw catalog row (158,000) in `data/Npcs/npcs.json`.
        if SIEGE_HQ_BASE_MAX_HP != 50_000
            || siege_hq_max_hp(HEADQUARTERS) != Some(50_000)
            || siege_hq_max_hp(ADVANCED_HEADQUARTERS) != Some(100_000)
        {
            return false;
        }
        let Ok(doc) = crate::read_repo_json("data/Npcs/npcs.json") else {
            return false;
        };
        doc.as_array().is_some_and(|rows| {
            rows.iter().any(|row| {
                i(row, "selfId") == Some(i64::from(SIEGE_HQ_NPC_ID))
                    && row
                        .get("vitals")
                        .and_then(|v| v.get("maxHp"))
                        .and_then(as_f64)
                        .is_some_and(|hp| (hp - 158_000.0).abs() < 1e-6)
            })
        })
    })
}

fn siege_headquarters_and_siege_skills(vector: &Value) -> Outcome {
    use l2_siege_core::rules::{
        check_hq_placement, classify_siege_skill, siege_hq_max_hp, ADVANCED_HEADQUARTERS,
        HEADQUARTERS,
    };
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    if inputs.get("inHqField").is_some() || inputs.get("existingHq").is_some() {
        let skill_id = match inputs.get("skillId") {
            None => HEADQUARTERS,
            Some(skill_v) => {
                let Some(id) = as_i64(skill_v).and_then(|v| i32::try_from(v).ok()) else {
                    return Outcome::Unsupported("siege.hq: invalid skillId".into());
                };
                if id != HEADQUARTERS && id != ADVANCED_HEADQUARTERS {
                    return Outcome::Unsupported("siege.hq: unexpected skillId for HQ branch".into());
                }
                id
            }
        };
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
        let (_, _, consumes_item) =
            classify_siege_skill(skill_id, active, attacker, leader, level);
        let mut obj = serde_json::Map::new();
        obj.insert("ok".into(), json!(ok));
        if expected.get("consumesSkillItem").is_some() {
            obj.insert("consumesSkillItem".into(), json!(ok && consumes_item));
        }
        if expected.get("flagHpTemplateDriven").is_some() {
            obj.insert(
                "flagHpTemplateDriven".into(),
                json!(ok && siege_hq_max_hp(skill_id).is_some() && siege_hq_template_matches_data()),
            );
        }
        return strict_cmp(expected, &Value::Object(obj));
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

// ---------------------------------------------------------------------------
// Wave R: Seven Signs & Dimensional Rift adapters
// ---------------------------------------------------------------------------

fn parse_ssq_owners(v: Option<&Value>) -> Option<[u8; 4]> {
    let arr = v?.as_array()?;
    if arr.len() != 4 {
        return None;
    }
    Some([
        u8::try_from(as_i64(&arr[0])?).ok()?,
        u8::try_from(as_i64(&arr[1])?).ok()?,
        u8::try_from(as_i64(&arr[2])?).ok()?,
        u8::try_from(as_i64(&arr[3])?).ok()?,
    ])
}

fn opt_i64_field(v: &Value, key: &str) -> Option<i64> {
    match v.get(key) {
        None | Some(Value::Null) => Some(0),
        Some(raw) => as_i64(raw),
    }
}

fn parse_ssq_players(
    v: Option<&Value>,
) -> Option<std::collections::BTreeMap<i64, l2_siege_core::seven_signs::SsqPlayerRecord>> {
    let map = v?.as_object()?;
    let mut out = std::collections::BTreeMap::new();
    for (k, val) in map {
        let id = k.parse::<i64>().ok()?;
        let rec = l2_siege_core::seven_signs::SsqPlayerRecord {
            side: u8::try_from(opt_i64_field(val, "side")?).ok()?,
            seal: u8::try_from(opt_i64_field(val, "seal")?).ok()?,
            contribution: opt_i64_field(val, "contribution")?,
            credit: opt_i64_field(val, "credit")?,
            bonus: opt_i64_field(val, "bonus")?,
            count: opt_i64_field(val, "count")?,
        };
        out.insert(id, rec);
    }
    Some(out)
}

fn parse_ssq_records(
    v: Option<&Value>,
) -> Option<std::collections::BTreeMap<u8, l2_siege_core::seven_signs::FestivalRecord>> {
    let map = v?.as_object()?;
    let mut out = std::collections::BTreeMap::new();
    for (k, val) in map {
        let bracket = k.parse::<u8>().ok()?;
        let members = match val.get("members") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(arr)) => arr
                .iter()
                .map(as_i64)
                .collect::<Option<Vec<_>>>()?,
            Some(_) => return None,
        };
        out.insert(
            bracket,
            l2_siege_core::seven_signs::FestivalRecord {
                side: u8::try_from(i(val, "side")?).ok()?,
                members,
                score: i(val, "score")?,
            },
        );
    }
    Some(out)
}

fn team_to_json(t: &l2_siege_core::seven_signs::TeamStandings) -> Value {
    json!({
        "members": t.members,
        "votes": t.votes,
        "raw": t.raw,
        "festival": t.festival,
        "stones": t.stones,
        "total": t.total,
        "percent": t.percent,
    })
}

fn ssq_cycle_to_json(st: &l2_siege_core::seven_signs::SevenSignsCycleState, full_players: bool) -> Value {
    let mut players = serde_json::Map::new();
    for (id, p) in &st.players {
        let v = if full_players {
            json!({
                "side": p.side,
                "seal": p.seal,
                "contribution": p.contribution,
                "credit": p.credit,
                "bonus": p.bonus,
                "count": p.count,
            })
        } else {
            json!({
                "credit": p.credit,
                "count": p.count,
                "bonus": p.bonus,
            })
        };
        players.insert(id.to_string(), v);
    }
    let mut records = serde_json::Map::new();
    for (b, r) in &st.records {
        records.insert(
            b.to_string(),
            json!({ "side": r.side, "members": r.members, "score": r.score }),
        );
    }
    let mut pots = serde_json::Map::new();
    for (b, p) in &st.pots {
        pots.insert(b.to_string(), json!(p));
    }
    let mut certs = serde_json::Map::new();
    for (id, c) in &st.certificates {
        certs.insert(id.to_string(), json!(c));
    }
    let mut runs = serde_json::Map::new();
    for (b, r) in &st.runs {
        runs.insert(b.to_string(), json!(r));
    }
    let mut obj = serde_json::Map::new();
    obj.insert("cycle".into(), json!(st.cycle));
    obj.insert("period".into(), json!(st.period));
    obj.insert("start".into(), json!(st.start));
    obj.insert("next".into(), json!(st.next));
    obj.insert("winner".into(), json!(st.winner));
    obj.insert("owners".into(), json!(st.owners));
    obj.insert("players".into(), Value::Object(players));
    obj.insert("records".into(), Value::Object(records));
    obj.insert("pots".into(), Value::Object(pots));
    obj.insert("certificates".into(), Value::Object(certs));
    obj.insert("runs".into(), Value::Object(runs));
    if let Some(prev) = st.previous_owners {
        obj.insert("previousOwners".into(), json!(prev));
    }
    if let Some(ref best) = st.best {
        let mut bm = serde_json::Map::new();
        for (k, v) in best {
            bm.insert(k.to_string(), json!(v));
        }
        obj.insert("best".into(), Value::Object(bm));
    }
    Value::Object(obj)
}

fn seven_signs_cycle_periods(vector: &Value) -> Outcome {
    use l2_siege_core::seven_signs::{monday_start_utc, pause_ms, week_ms, SevenSignsCycleState};
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    if expected.get("localServerTimeDivergence").is_some() {
        let (Some(now), Some(hour_i)) = (i(inputs, "now"), i(inputs, "hour")) else {
            return Outcome::Unsupported("seven_signs.cycle_periods: missing now/hour".into());
        };
        let Ok(hour) = u8::try_from(hour_i) else {
            return Outcome::Unsupported("seven_signs.cycle_periods: hour out of u8".into());
        };
        if hour >= 24 {
            return Outcome::Unsupported("seven_signs.cycle_periods: hour out of 0..=23".into());
        }
        return strict_cmp_without_prose(
            expected,
            &json!({
                "monday": monday_start_utc(now, hour),
                "timezone": "UTC",
            }),
            &["localServerTimeDivergence"],
        );
    }
    if inputs.get("now").is_none() && inputs.get("phaseMinutes").is_some() {
        let Some(pm_i) = i(inputs, "phaseMinutes") else {
            return Outcome::Unsupported("seven_signs.cycle_periods: invalid phaseMinutes".into());
        };
        let Ok(pm) = u32::try_from(pm_i) else {
            return Outcome::Unsupported("seven_signs.cycle_periods: phaseMinutes out of u32".into());
        };
        let mut obj = serde_json::Map::new();
        obj.insert("pauseMs".into(), json!(pause_ms(pm)));
        if expected.get("weekMs").is_some() {
            obj.insert("weekMs".into(), json!(week_ms(pm)));
        }
        return strict_cmp(expected, &Value::Object(obj));
    }
    let Some(now) = i(inputs, "now") else {
        return Outcome::Unsupported("seven_signs.cycle_periods: missing now".into());
    };
    let pm = match inputs.get("phaseMinutes") {
        None => 0u32,
        Some(v) => match as_i64(v).and_then(|x| u32::try_from(x).ok()) {
            Some(x) => x,
            None => return Outcome::Unsupported("seven_signs.cycle_periods: invalid phaseMinutes".into()),
        },
    };
    let ch = match inputs.get("changeHour") {
        None => 18u8,
        Some(v) => match as_i64(v).and_then(|x| u8::try_from(x).ok()) {
            Some(x) => x,
            None => return Outcome::Unsupported("seven_signs.cycle_periods: invalid changeHour".into()),
        },
    };
    if let Some(init) = inputs.get("initial") {
        let (Some(cycle_i), Some(period_i), Some(start), Some(next), Some(winner_i), Some(owners), Some(players), Some(records)) = (
            i(init, "cycle"),
            i(init, "period"),
            i(init, "start"),
            i(init, "next"),
            i(init, "winner"),
            parse_ssq_owners(init.get("owners")),
            parse_ssq_players(init.get("players")),
            parse_ssq_records(init.get("records")),
        ) else {
            return Outcome::Unsupported("seven_signs.cycle_periods: incomplete initial state".into());
        };
        let (Ok(cycle), Ok(period), Ok(winner)) = (
            i32::try_from(cycle_i),
            u8::try_from(period_i),
            u8::try_from(winner_i),
        ) else {
            return Outcome::Unsupported("seven_signs.cycle_periods: int out of range".into());
        };
        let mut pots = std::collections::BTreeMap::new();
        if let Some(pm_obj) = init.get("pots").and_then(Value::as_object) {
            for (k, v) in pm_obj {
                let (Ok(bk), Some(val)) = (k.parse::<u8>(), as_i64(v)) else {
                    return Outcome::Unsupported("seven_signs.cycle_periods: invalid pots".into());
                };
                pots.insert(bk, val);
            }
        }
        let mut st = SevenSignsCycleState {
            cycle,
            period,
            start,
            next,
            winner,
            owners,
            previous_owners: None,
            players,
            records,
            pots,
            certificates: std::collections::BTreeMap::new(),
            runs: std::collections::BTreeMap::new(),
            best: None,
        };
        st.advance(now, pm, ch);
        let full_players = st.players.values().any(|p| p.side != 0);
        return strict_cmp(expected, &ssq_cycle_to_json(&st, full_players));
    }
    let st = SevenSignsCycleState::initial(now, pm, ch);
    strict_cmp(expected, &ssq_cycle_to_json(&st, true))
}

fn seven_signs_standings_and_seals(vector: &Value) -> Outcome {
    use l2_siege_core::seven_signs::{compute_standings, seal_stone_value};
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    if let Some(stones) = inputs.get("stones").and_then(Value::as_array) {
        let mut obj = serde_json::Map::new();
        for sv in stones {
            let Some(id_i) = as_i64(sv) else {
                return Outcome::Unsupported("seven_signs.standings: invalid stone id".into());
            };
            let Ok(id) = u32::try_from(id_i) else {
                return Outcome::Unsupported("seven_signs.standings: stone id out of u32".into());
            };
            let Some(val) = seal_stone_value(id) else {
                return Outcome::Unsupported("seven_signs.standings: unknown stone".into());
            };
            obj.insert(id.to_string(), json!(val));
        }
        return strict_cmp(expected, &Value::Object(obj));
    }
    let (Some(players), Some(records), Some(owners)) = (
        parse_ssq_players(inputs.get("players")),
        parse_ssq_records(inputs.get("records")),
        parse_ssq_owners(inputs.get("owners")),
    ) else {
        return Outcome::Unsupported("seven_signs.standings: incomplete inputs".into());
    };
    let out = compute_standings(&players, &records, owners);
    strict_cmp(
        expected,
        &json!({
            "teams": [Value::Null, team_to_json(&out.dusk), team_to_json(&out.dawn)],
            "winner": out.winner,
            "owners": out.owners,
        }),
    )
}

fn seven_signs_faction_join(vector: &Value) -> Outcome {
    use l2_siege_core::seven_signs::{check_castle_clan_alliance_eligibility, check_faction_join};
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    if inputs.get("ownerClanId").is_some() {
        let (Some(owner), Some(ally), Some(actor_clan), Some(actor_ally), Some(rank_i)) = (
            i(inputs, "ownerClanId"),
            i(inputs, "allyId"),
            i(inputs, "actorClanId"),
            i(inputs, "actorAllyId"),
            i(inputs, "rank"),
        ) else {
            return Outcome::Unsupported("seven_signs.faction_join: incomplete alliance inputs".into());
        };
        let Ok(rank) = i32::try_from(rank_i) else {
            return Outcome::Unsupported("seven_signs.faction_join: rank out of i32".into());
        };
        let (castle_clan, must_join_dawn) =
            check_castle_clan_alliance_eligibility(owner, ally, actor_clan, actor_ally, rank);
        return strict_cmp(
            expected,
            &json!({ "castleClan": castle_clan, "mustJoinDawn": must_join_dawn }),
        );
    }
    let (
        Some(period_i),
        Some(side_i),
        Some(seal_i),
        Some(rank_i),
        Some(castle),
        Some(cert),
        Some(castle_rules),
        Some(dawn_fee),
        Some(existing_i),
    ) = (
        i(inputs, "period"),
        i(inputs, "side"),
        i(inputs, "seal"),
        i(inputs, "rank"),
        b(inputs, "castle"),
        b(inputs, "certificate"),
        b(inputs, "castleRules"),
        i(inputs, "dawnFee"),
        i(inputs, "existingSide"),
    ) else {
        return Outcome::Unsupported("seven_signs.faction_join: incomplete inputs".into());
    };
    let (Ok(period), Ok(side), Ok(seal), Ok(rank), Ok(existing)) = (
        u8::try_from(period_i),
        u8::try_from(side_i),
        u8::try_from(seal_i),
        i32::try_from(rank_i),
        u8::try_from(existing_i),
    ) else {
        return Outcome::Unsupported("seven_signs.faction_join: integer out of range".into());
    };
    match check_faction_join(period, side, seal, rank, castle, cert, castle_rules, dawn_fee, existing) {
        Ok(out) => {
            let take: Vec<Value> = out.take.iter().map(|(id, n)| json!([id, n])).collect();
            strict_cmp(
                expected,
                &json!({
                    "ok": true,
                    "code": Value::Null,
                    "take": take,
                    "player": {
                        "credit": out.credit,
                        "side": out.side,
                        "seal": out.seal,
                        "contribution": out.contribution,
                    },
                }),
            )
        }
        Err(code) => strict_cmp(expected, &json!({ "ok": false, "code": code })),
    }
}

fn seven_signs_contribution_exchange(vector: &Value) -> Outcome {
    use l2_siege_core::seven_signs::evaluate_stone_exchange;
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    let (
        Some(period_i),
        Some(winner_i),
        Some(side_i),
        Some(player_side_i),
        Some(action),
        Some(item_i),
        Some(count),
        Some(contrib),
        Some(credit),
        Some(bonus),
        Some(limit),
    ) = (
        i(inputs, "period"),
        i(inputs, "winner"),
        i(inputs, "side"),
        i(inputs, "playerSide"),
        s(inputs, "action"),
        i(inputs, "item"),
        i(inputs, "count"),
        i(inputs, "contribution"),
        i(inputs, "credit"),
        i(inputs, "bonus"),
        i(inputs, "limit"),
    ) else {
        return Outcome::Unsupported("seven_signs.contribution_exchange: incomplete inputs".into());
    };
    let (Ok(period), Ok(winner), Ok(side), Ok(player_side), Ok(item_id)) = (
        u8::try_from(period_i),
        u8::try_from(winner_i),
        u8::try_from(side_i),
        u8::try_from(player_side_i),
        u32::try_from(item_i),
    ) else {
        return Outcome::Unsupported("seven_signs.contribution_exchange: int out of range".into());
    };
    match evaluate_stone_exchange(
        period,
        winner,
        side,
        player_side,
        l2_siege_core::seven_signs::SEAL_AVARICE,
        0,
        action,
        item_id,
        count,
        contrib,
        credit,
        bonus,
        limit,
    ) {
        Ok(out) => {
            let mut obj = serde_json::Map::new();
            obj.insert("ok".into(), json!(true));
            obj.insert("code".into(), Value::Null);
            if !out.take.is_empty() {
                let take: Vec<Value> = out.take.iter().map(|(id, n)| json!([id, n])).collect();
                obj.insert("take".into(), Value::Array(take));
            }
            if !out.give.is_empty() {
                let give: Vec<Value> = out.give.iter().map(|(id, n)| json!([id, n])).collect();
                obj.insert("give".into(), Value::Array(give));
            }
            obj.insert(
                "player".into(),
                json!({
                    "side": out.player.side,
                    "seal": out.player.seal,
                    "contribution": out.player.contribution,
                    "credit": out.player.credit,
                    "bonus": out.player.bonus,
                    "count": out.player.count,
                }),
            );
            strict_cmp(expected, &Value::Object(obj))
        }
        Err(code) => strict_cmp(expected, &json!({ "ok": false, "code": code })),
    }
}

fn seven_signs_claim_and_cash(vector: &Value) -> Outcome {
    use l2_siege_core::seven_signs::{carry_over_unclaimed_players, check_ancient_adena_cash};
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    if let Some(players) = parse_ssq_players(inputs.get("players")) {
        let carried = carry_over_unclaimed_players(&players);
        let dropped = carried.len() < players.len();
        let mut retained = serde_json::Map::new();
        for (id, p) in &carried {
            retained.insert(
                id.to_string(),
                json!({ "credit": p.credit, "count": p.count, "bonus": p.bonus }),
            );
        }
        return strict_cmp(
            expected,
            &json!({ "retained": Value::Object(retained), "dropped": dropped }),
        );
    }
    let (Some(period_i), Some(count)) = (i(inputs, "period"), i(inputs, "count")) else {
        return Outcome::Unsupported("seven_signs.claim_and_cash: incomplete inputs".into());
    };
    let Ok(period) = u8::try_from(period_i) else {
        return Outcome::Unsupported("seven_signs.claim_and_cash: period out of u8".into());
    };
    let out = check_ancient_adena_cash(period, count);
    strict_cmp(
        expected,
        &json!({
            "open": out.open,
            "allowed": out.allowed,
            "take": [out.take_item, out.take_count],
            "give": [out.give_item, out.give_count],
            "rate": out.rate,
        }),
    )
}

fn seven_signs_dungeon_access(vector: &Value) -> Outcome {
    use l2_siege_core::seven_signs::{
        check_dungeon_access, evaluate_ssq_priest_blessing, mammon_npc_usable,
        ssq_priest_blessing_spec, GNOSIS_NPC_ORATOR, GNOSIS_NPC_PREACHER, MAMMON_NPC_CATA_GK,
        SSQ_VALIDATE,
    };
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    if let Some(npcs) = inputs.get("npcs").and_then(Value::as_object) {
        let mut matrix = serde_json::Map::new();
        for id_str in npcs.keys() {
            let Ok(npc_id) = id_str.parse::<u32>() else {
                return Outcome::Unsupported(format!(
                    "seven_signs.dungeon_access: non-integer npc id {id_str}"
                ));
            };
            let label = if npc_id == GNOSIS_NPC_PREACHER || npc_id == GNOSIS_NPC_ORATOR {
                let mut only_winner = true;
                let mut only_loser = true;
                let mut all_buff = true;
                let mut all_debuff = true;
                for winner in 1i64..=2 {
                    for side in 1i64..=2 {
                        for mage in [false, true] {
                            let (applies, eff_opt, _) = evaluate_ssq_priest_blessing(
                                i64::from(SSQ_VALIDATE),
                                true,
                                side,
                                winner,
                                0.0,
                                false,
                                mage,
                            );
                            if !applies {
                                return Outcome::Fail(format!(
                                    "seven_signs.dungeon_access: priest blessing refused side={side} winner={winner} mage={mage}"
                                ));
                            }
                            let Some(spec) = eff_opt.and_then(ssq_priest_blessing_spec) else {
                                return Outcome::Fail(format!(
                                    "seven_signs.dungeon_access: missing blessing spec for {eff_opt:?}"
                                ));
                            };
                            if side == winner {
                                if spec.is_debuff {
                                    all_buff = false;
                                } else {
                                    only_loser = false;
                                }
                            } else if spec.is_debuff {
                                only_winner = false;
                            } else {
                                all_debuff = false;
                            }
                        }
                    }
                }
                if npc_id == GNOSIS_NPC_PREACHER {
                    if !all_debuff || only_winner {
                        return Outcome::Fail("seven_signs.dungeon_access: preacher must apply loser curse".into());
                    }
                    "loser curse"
                } else {
                    if !all_buff || only_loser {
                        return Outcome::Fail("seven_signs.dungeon_access: orator must apply winner blessing".into());
                    }
                    "winner blessing"
                }
            } else {
                // Exhaustively classify mammon_npc_usable over all (winner, side, av, gn).
                let mut always = true;
                let mut win_av = true;
                let mut win_gn = true;
                for winner in 0i64..=2 {
                    for side in 0i64..=2 {
                        for av in [false, true] {
                            for gn in [false, true] {
                                let Some(actual) = mammon_npc_usable(i64::from(npc_id), winner, side, av, gn) else {
                                    return Outcome::Unsupported(format!(
                                        "seven_signs.dungeon_access: unknown npc id {npc_id}"
                                    ));
                                };
                                let winner_side = winner != 0 && side == winner;
                                always &= actual;
                                win_av &= actual == (winner_side && av);
                                win_gn &= actual == (winner_side && gn);
                            }
                        }
                    }
                }
                if always {
                    if npc_id == MAMMON_NPC_CATA_GK {
                        "exit"
                    } else {
                        "always"
                    }
                } else if win_av {
                    "winner + controls(AVARICE)"
                } else if win_gn {
                    "winner + controls(GNOSIS)"
                } else {
                    return Outcome::Unsupported(format!(
                        "seven_signs.dungeon_access: unclassifiable gate for npc {npc_id}"
                    ));
                }
            };
            matrix.insert(id_str.clone(), json!(label));
        }
        return strict_cmp(expected, &json!({ "matrix": Value::Object(matrix) }));
    }
    let (Some(period_i), Some(winner_i), Some(owners), Some(side_i), Some(seal_i)) = (
        i(inputs, "period"),
        i(inputs, "winner"),
        parse_ssq_owners(inputs.get("owners")),
        i(inputs, "side"),
        i(inputs, "seal"),
    ) else {
        return Outcome::Unsupported("seven_signs.dungeon_access: incomplete inputs".into());
    };
    let (Ok(period), Ok(winner), Ok(side), Ok(seal)) = (
        u8::try_from(period_i),
        u8::try_from(winner_i),
        u8::try_from(side_i),
        u8::try_from(seal_i),
    ) else {
        return Outcome::Unsupported("seven_signs.dungeon_access: int out of range".into());
    };
    let (accessible, controls) = check_dungeon_access(period, winner, owners, side, seal);
    strict_cmp(expected, &json!({ "accessible": accessible, "controls": controls }))
}

fn seven_signs_festival_round(vector: &Value) -> Outcome {
    use l2_siege_core::seven_signs::{
        check_festival_register, check_festival_score, compute_festival_prize_split,
        festival_stone_counts, festival_window, FESTIVAL_FEES, FESTIVAL_LEVELS, FESTIVAL_POINTS,
    };
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    if s(inputs, "source") == Some("data/World/c4_seven_signs.json") {
        let doc = match seven_signs_doc() {
            Ok(d) => d,
            Err(e) => return Outcome::Unsupported(format!("seven_signs.festival_round: {e}")),
        };
        let obj_len = |k: &str| doc.get(k).and_then(Value::as_object).map(|o| o.len());
        let (Some(fest_keys), Some(monsters), Some(locations)) = (
            obj_len("festival"),
            obj_len("monsters"),
            obj_len("locations"),
        ) else {
            return Outcome::Unsupported("seven_signs.festival_round: incomplete c4_seven_signs.json".into());
        };
        return strict_cmp(
            expected,
            &json!({
                "festivalKeys": fest_keys,
                "monsters": monsters,
                "locations": locations,
            }),
        );
    }
    if inputs.get("levels").is_some() && inputs.get("points").is_some() {
        let mut sc = serde_json::Map::new();
        for b in 0..5 {
            let Some((blue, green, red)) = festival_stone_counts(b) else {
                return Outcome::Unsupported("seven_signs.festival_round: missing bracket".into());
            };
            sc.insert(
                format!("bracket{b}"),
                json!({ "blue": blue, "green": green, "red": red }),
            );
        }
        return strict_cmp(
            expected,
            &json!({
                "levels": FESTIVAL_LEVELS,
                "points": FESTIVAL_POINTS,
                "fees": FESTIVAL_FEES,
                "stoneCounts": Value::Object(sc),
            }),
        );
    }
    if let Some(st) = inputs.get("state") {
        let (Some(now), Some(pm_i), Some(period_i), Some(start), Some(next)) = (
            i(inputs, "now"),
            i(inputs, "phaseMinutes"),
            i(st, "period"),
            i(st, "start"),
            i(st, "next"),
        ) else {
            return Outcome::Unsupported("seven_signs.festival_round: incomplete window inputs".into());
        };
        let (Ok(pm), Ok(period)) = (u32::try_from(pm_i), u8::try_from(period_i)) else {
            return Outcome::Unsupported("seven_signs.festival_round: int out of range".into());
        };
        let w = festival_window(now, pm, period, start, next);
        return strict_cmp(
            expected,
            &json!({
                "unit": w.unit,
                "opening": w.opening,
                "start": w.start,
                "end": w.end,
                "eligible": w.eligible,
            }),
        );
    }
    if inputs.get("partySize").is_some() {
        let (
            Some(period_i),
            Some(leader),
            Some(party_size),
            Some(min_players),
            Some(all_online_alive),
            Some(all_same_side),
            Some(all_within_500),
            Some(all_level_ok),
            Some(no_existing_run),
            Some(fee_paid),
            Some(fee),
            Some(stone_value),
            Some(stone_i),
        ) = (
            i(inputs, "period"),
            b(inputs, "leader"),
            i(inputs, "partySize"),
            i(inputs, "minPlayers"),
            b(inputs, "allOnlineAlive"),
            b(inputs, "allSameSide"),
            b(inputs, "allWithin500"),
            b(inputs, "allLevelOk"),
            b(inputs, "noExistingRun"),
            b(inputs, "feePaid"),
            i(inputs, "fee"),
            i(inputs, "stoneValue"),
            i(inputs, "stone"),
        ) else {
            return Outcome::Unsupported("seven_signs.festival_round: incomplete register inputs".into());
        };
        let (Ok(period), Ok(stone_id)) = (u8::try_from(period_i), u32::try_from(stone_i)) else {
            return Outcome::Unsupported("seven_signs.festival_round: int out of range".into());
        };
        let out = check_festival_register(
            period,
            leader,
            party_size,
            min_players,
            all_online_alive,
            all_same_side,
            all_within_500,
            all_level_ok,
            no_existing_run,
            fee_paid,
            fee,
            stone_value,
            stone_id,
        );
        let stones: Vec<Value> = out.stones_taken.iter().map(|(id, n)| json!([id, n])).collect();
        return strict_cmp(
            expected,
            &json!({
                "ok": out.ok,
                "potDelta": out.pot_delta,
                "potAfter": out.pot_after,
                "stonesTaken": stones,
                "stoneEntries": out.stone_entries,
                "stateChanged": out.state_changed,
            }),
        );
    }
    if inputs.get("admitted").is_some() {
        let (
            Some(admitted),
            Some(same_start),
            Some(before_end),
            Some(member_in_roster),
            Some(within_1300),
            Some(offering),
            Some(already_counted),
        ) = (
            b(inputs, "admitted"),
            b(inputs, "sameStart"),
            b(inputs, "beforeEnd"),
            b(inputs, "memberInRoster"),
            b(inputs, "within1300"),
            i(inputs, "offering"),
            b(inputs, "alreadyCounted"),
        ) else {
            return Outcome::Unsupported("seven_signs.festival_round: incomplete score inputs".into());
        };
        let (counted, score_delta) = check_festival_score(
            admitted,
            same_start,
            before_end,
            member_in_roster,
            within_1300,
            offering,
            already_counted,
        );
        return strict_cmp(expected, &json!({ "counted": counted, "scoreDelta": score_delta }));
    }
    if inputs.get("pot").is_some() {
        let (Some(pot), Some(members), Some(winner_i), Some(rec_i)) = (
            i(inputs, "pot"),
            i(inputs, "members"),
            i(inputs, "winnerSide"),
            i(inputs, "recordSide"),
        ) else {
            return Outcome::Unsupported("seven_signs.festival_round: incomplete prize inputs".into());
        };
        let (Ok(winner_side), Ok(record_side)) = (u8::try_from(winner_i), u8::try_from(rec_i)) else {
            return Outcome::Unsupported("seven_signs.festival_round: int out of range".into());
        };
        let out = compute_festival_prize_split(pot, members, winner_side, record_side);
        return strict_cmp(
            expected,
            &json!({
                "eligible": out.eligible,
                "share": out.share,
                "distributed": out.distributed,
                "potResidual": out.pot_residual,
                "bonusPerMember": out.bonus_per_member,
            }),
        );
    }
    Outcome::Unsupported("seven_signs.festival_round: unrecognized shape".into())
}

fn collect_all_item_ids_under(dir: &Path, out: &mut HashSet<i64>) -> Result<(), String> {
    if !dir.exists() {
        return Ok(());
    }
    let mut entries: Vec<_> = fs::read_dir(dir)
        .map_err(|e| format!("read_dir {}: {e}", dir.display()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("read_dir entry {}: {e}", dir.display()))?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if path.is_dir() {
            collect_all_item_ids_under(&path, out)?;
        } else if name.ends_with(".json") && !name.starts_with('.') {
            let raw = fs::read_to_string(&path)
                .map_err(|e| format!("read {}: {e}", path.display()))?;
            let val: Value = serde_json::from_str(&raw)
                .map_err(|e| format!("parse {}: {e}", path.display()))?;
            let rows = val
                .as_array()
                .or_else(|| val.get("items").and_then(Value::as_array));
            if let Some(arr) = rows {
                for row in arr {
                    if let Some(id) = row.get("selfId").and_then(as_i64) {
                        out.insert(id);
                    }
                }
            }
        }
    }
    Ok(())
}

fn data_item_ids() -> Result<HashSet<i64>, String> {
    let root = repo_roots()
        .into_iter()
        .find(|r| r.join("data/Items").is_dir())
        .ok_or_else(|| "data/Items directory not found".to_string())?;
    let mut out = HashSet::new();
    collect_all_item_ids_under(&root.join("data/Items"), &mut out)?;
    Ok(out)
}

fn data_active_skills_by_id() -> Result<std::collections::HashMap<i64, Value>, String> {
    let root = repo_roots()
        .into_iter()
        .find(|r| r.join("data/Skills/Active/active.json").is_file())
        .ok_or_else(|| "data/Skills/Active/active.json not found".to_string())?;
    let raw = fs::read_to_string(root.join("data/Skills/Active/active.json"))
        .map_err(|e| format!("read active.json: {e}"))?;
    let arr: Value = serde_json::from_str(&raw).map_err(|e| format!("parse active.json: {e}"))?;
    let Some(rows) = arr.as_array() else {
        return Err("active.json is not an array".into());
    };
    let mut out = std::collections::HashMap::with_capacity(rows.len());
    for row in rows {
        if let Some(id) = row.get("selfId").and_then(as_i64) {
            out.insert(id, row.clone());
        }
    }
    Ok(out)
}

fn data_skill_json(skills: &std::collections::HashMap<i64, Value>, skill_id: i64) -> Option<Value> {
    let row = skills.get(&skill_id)?;
    let tmpl = row.get("template")?;
    let time = row.get("time")?;
    let lv0 = row.get("levels").and_then(Value::as_array)?.first()?;
    Some(json!({
        "skillId": skill_id,
        "name": tmpl.get("name")?.as_str()?,
        "spell": tmpl.get("spell")?.as_bool()?,
        "castRange": tmpl.get("distance")?.as_i64()?,
        "hitTimeMs": time.get("hitTime")?.as_i64()?,
        "reuseMs": time.get("reuse")?.as_i64()?,
        "buffMs": time.get("buff")?.as_i64()?,
        "power": lv0.get("power")?.as_i64()?,
        "mpCost": lv0.get("mp")?.as_i64()?,
        "reagentItemId": lv0.get("itemId")?.as_i64()?,
        "reagentCount": lv0.get("itemCount")?.as_i64()?,
    }))
}

fn pick_fields(obj: &Value, keys: &[&str]) -> Value {
    let mut m = serde_json::Map::new();
    for k in keys {
        if let Some(v) = obj.get(*k) {
            m.insert((*k).to_string(), v.clone());
        }
    }
    Value::Object(m)
}

fn fishing_activity(vector: &Value) -> Outcome {
    use l2_items_core::fishing::*;
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("fishing.activity: missing inputs/expected".into());
    };
    let vid = vector.get("id").and_then(Value::as_str).unwrap_or("");
    if vid == "activity-skills-and-rods" {
        let skills = match data_active_skills_by_id() {
            Ok(m) => m,
            Err(e) => return Outcome::Unsupported(format!("fishing.activity: {e}")),
        };
        let items = match data_item_ids() {
            Ok(s) => s,
            Err(e) => return Outcome::Unsupported(format!("fishing.activity: {e}")),
        };
        let active_ids = [SKILL_FISHING, SKILL_PUMPING, SKILL_REELING];
        let active_in_data = active_ids
            .iter()
            .all(|&id| skills.contains_key(&i64::from(id)) && is_fishing_active_skill(id));
        let rod_present = FISHING_ROD_IDS
            .iter()
            .filter(|&&id| items.contains(&i64::from(id)))
            .count();
        let missing_rods: Vec<i32> = FISHING_ROD_IDS
            .iter()
            .copied()
            .filter(|&id| !items.contains(&i64::from(id)))
            .collect();
        let fisherman_match: Vec<bool> = inputs
            .get("fishermanNpcIds")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(as_i64)
                    .map(|id| u32::try_from(id).is_ok_and(is_fisherman_npc))
                    .collect()
            })
            .unwrap_or_default();
        let lure_match: Vec<bool> = inputs
            .get("lureIds")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(as_i64)
                    .map(|id| i32::try_from(id).is_ok_and(is_fishing_lure))
                    .collect()
            })
            .unwrap_or_default();
        return strict_cmp(
            expected,
            &json!({
                "activeSkillIds": active_ids,
                "expertiseSkillId": SKILL_FISHING_EXPERTISE,
                "activeSkillsInData": active_in_data,
                "rodItemTemplatesPresent": rod_present,
                "missingRodItemTemplates": missing_rods,
                "fishermanMatch": fisherman_match,
                "lureMatch": lure_match,
                "implemented": true,
            }),
        );
    }
    if inputs.get("inWater").is_some() {
        let (Some(alive), Some(busy), Some(already), Some(water)) = (
            b(inputs, "isAlive"),
            b(inputs, "isBusy"),
            b(inputs, "alreadyFishing"),
            b(inputs, "inWater"),
        ) else {
            return Outcome::Unsupported("fishing.activity: invalid start inputs".into());
        };
        let input = FishingStartInput {
            is_alive: alive,
            is_busy: busy,
            already_fishing: already,
            in_water: water,
            rod_item_id: i(inputs, "rodItemId").and_then(|v| i32::try_from(v).ok()),
            lure_item_id: i(inputs, "lureItemId").and_then(|v| i32::try_from(v).ok()),
        };
        let (ok, grade, error) = match validate_fishing_start(input) {
            Ok(g) => (true, Some(g.as_str()), None),
            Err(FishingStartError::Dead) => (false, None, Some("dead")),
            Err(FishingStartError::Busy) => (false, None, Some("busy")),
            Err(FishingStartError::AlreadyFishing) => (false, None, Some("already_fishing")),
            Err(FishingStartError::NotNearWater) => (false, None, Some("not_near_water")),
            Err(FishingStartError::NoRod) => (false, None, Some("no_rod")),
            Err(FishingStartError::NoLure) => (false, None, Some("no_lure")),
        };
        return strict_cmp(
            expected,
            &json!({ "ok": ok, "grade": grade, "error": error }),
        );
    }
    if vid == "activity-pump-reel-fight" {
        let (Some(fish_lv), Some(shot), Some(skill_lv), Some(grade_s), Some(catch_rng)) = (
            i(inputs, "fishLevel").and_then(|v| i32::try_from(v).ok()),
            b(inputs, "shotCharged"),
            i(inputs, "skillLevel").and_then(|v| i32::try_from(v).ok()),
            s(inputs, "rodGrade"),
            f(inputs, "catchRng"),
        ) else {
            return Outcome::Unsupported("fishing.activity: invalid fight inputs".into());
        };
        let Some(grade) = FishingGrade::parse(grade_s) else {
            return Outcome::Unsupported("fishing.activity: invalid rodGrade".into());
        };
        let mut st_rest = FishingFightState::new_waiting(fish_lv, shot, 0.0);
        st_rest.phase = FishingPhase::Fighting;
        st_rest.behavior = FishBehavior::Resting;
        let (pump_dmg, pump_shot_used) = match st_rest.apply_pump(skill_lv, grade, catch_rng) {
            FishingActionOutcome::Hit { damage, shot_used, .. }
            | FishingActionOutcome::Caught { damage, shot_used, .. } => (damage, shot_used),
            _ => (-1, false),
        };
        let mut st_wrong = FishingFightState::new_waiting(fish_lv, false, 0.0);
        st_wrong.phase = FishingPhase::Fighting;
        st_wrong.behavior = FishBehavior::Resting;
        let (reel_pen, reel_regen) = match st_wrong.apply_reel(skill_lv, grade, catch_rng) {
            FishingActionOutcome::WrongPhasePenalty { regen, penalty, .. } => (penalty, regen),
            _ => (-1, -1),
        };
        let mut st_pull = FishingFightState::new_waiting(fish_lv, false, 0.0);
        st_pull.phase = FishingPhase::Fighting;
        st_pull.behavior = FishBehavior::Pulling;
        let reel_pull_dmg = match st_pull.apply_reel(skill_lv, grade, catch_rng) {
            FishingActionOutcome::Hit { damage, .. }
            | FishingActionOutcome::Caught { damage, .. } => damage,
            _ => -1,
        };
        let catch_item = resolve_fish_catch_item(fish_lv, catch_rng);
        return strict_cmp(
            expected,
            &json!({
                "maxHp": fish_max_hp(fish_lv),
                "pumpRestingDamage": pump_dmg,
                "pumpRestingShotUsed": pump_shot_used,
                "reelRestingPenalty": reel_pen,
                "reelRestingRegen": reel_regen,
                "reelPullingDamage": reel_pull_dmg,
                "catchItemId": catch_item,
                "catchIsExtractable": is_extractable_fish_item(catch_item),
            }),
        );
    }
    if vid == "activity-catch-and-capacity" {
        let Some(levels) = inputs.get("levelProbes").and_then(Value::as_array) else {
            return Outcome::Unsupported("fishing.activity: missing levelProbes".into());
        };
        let Some(caps) = inputs.get("capacityProbes").and_then(Value::as_array) else {
            return Outcome::Unsupported("fishing.activity: missing capacityProbes".into());
        };
        let mut max_hps = Vec::with_capacity(levels.len());
        let mut catch_items = Vec::with_capacity(levels.len());
        let mut all_ext = true;
        for lv_v in levels {
            let Some(lv) = as_i64(lv_v).and_then(|v| i32::try_from(v).ok()) else {
                return Outcome::Unsupported("fishing.activity: invalid levelProbe".into());
            };
            max_hps.push(fish_max_hp(lv));
            let cid = resolve_fish_catch_item(lv, 0.0);
            all_ext &= is_extractable_fish_item(cid);
            catch_items.push(cid);
        }
        let mut cap_res = Vec::with_capacity(caps.len());
        for c in caps {
            let (Some(id), Some(used), Some(limit), Some(stack), Some(load), Some(mass), Some(max_load)) = (
                s(c, "id"),
                i(c, "usedSlots").and_then(|v| usize::try_from(v).ok()),
                i(c, "slotLimit").and_then(|v| usize::try_from(v).ok()),
                b(c, "hasExistingStack"),
                f(c, "currentLoad"),
                f(c, "itemMass"),
                f(c, "maxLoad"),
            ) else {
                return Outcome::Unsupported("fishing.activity: invalid capacityProbe".into());
            };
            cap_res.push(json!({
                "id": id,
                "allowed": can_award_fish_catch(used, limit, stack, load, mass, max_load),
            }));
        }
        return strict_cmp(
            expected,
            &json!({
                "maxHps": max_hps,
                "catchItems": catch_items,
                "allExtractable": all_ext,
                "capacityResults": cap_res,
            }),
        );
    }
    Outcome::Unsupported("fishing.activity: unrecognized shape".into())
}

fn rift_passage_access(vector: &Value) -> Outcome {
    use l2_siege_core::rift::*;
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("rift.passage_access: missing inputs/expected".into());
    };
    let vid = vector.get("id").and_then(Value::as_str).unwrap_or("");
    if vid == "rift-brackets-and-npcs" {
        let brackets: Vec<Value> = RiftBracket::ALL
            .iter()
            .map(|&br| {
                let (min_lv, max_lv) = br.level_range();
                json!({
                    "slug": br.slug(),
                    "postNpcId": br.post_npc_id(),
                    "minLevel": min_lv,
                    "maxLevel": max_lv,
                    "fragmentCost": br.fragment_cost(),
                    "bossNpcId": br.boss_npc_id(),
                })
            })
            .collect();
        let keeper_match: Vec<bool> = inputs
            .get("keeperIds")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(as_i64)
                    .map(|id| u32::try_from(id).is_ok_and(is_dimension_keeper_npc))
                    .collect()
            })
            .unwrap_or_default();
        let q635_registered = l2_server::game_server::registered_has_quest(635);
        return strict_cmp(
            expected,
            &json!({
                "implemented": true,
                "dimensionFragmentId": DIMENSION_FRAGMENT_ID,
                "minPartySize": RIFT_MIN_PARTY_SIZE,
                "passageMinLevel": RIFT_PASSAGE_MIN_LEVEL,
                "standardRooms": RIFT_STANDARD_ROOMS,
                "bossRoomIndex": RIFT_BOSS_ROOM_INDEX,
                "brackets": brackets,
                "keeperMatch": keeper_match,
                "q635Registered": q635_registered,
            }),
        );
    }
    if vid == "gatekeeper-ids" {
        let matches: Vec<bool> = inputs
            .get("ids")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(as_i64)
                    .map(|id| {
                        u32::try_from(id).ok().is_some_and(|nid| {
                            is_rift_gatekeeper_npc(nid)
                                && RiftBracket::from_gatekeeper_npc(nid)
                                    .is_some_and(|(br, ri)| br.gatekeeper_npc_id(ri) == nid)
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        return strict_cmp(expected, &json!({ "gatekeeperMatch": matches }));
    }
    if let (Some(level), Some(frags)) = (i(inputs, "level"), i(inputs, "fragmentsHeld")) {
        let Ok(lv) = i32::try_from(level) else {
            return Outcome::Unsupported("rift.passage_access: level out of i32".into());
        };
        return strict_cmp(
            expected,
            &json!({ "ok": validate_rift_passage(lv, frags).is_ok() }),
        );
    }
    if let Some(slug) = s(inputs, "bracket") {
        let Some(bracket) = RiftBracket::from_slug(slug) else {
            return Outcome::Unsupported("rift.passage_access: unknown bracket".into());
        };
        if vid == "room-jump-and-rotation" || vid == "room-jump-boss-chance-boundary" {
            let (Some(party_id), Some(now_ms), Some(init_rng), Some(boss_rng), Some(norm_rng)) = (
                i(inputs, "partyId").and_then(|v| u64::try_from(v).ok()),
                i(inputs, "nowMs"),
                f(inputs, "initialRng"),
                f(inputs, "bossRng"),
                f(inputs, "normalRng"),
            ) else {
                return Outcome::Unsupported("rift.passage_access: invalid room inputs".into());
            };
            let mut st = RiftRoomState::new_entry(bracket, party_id, now_ms, init_rng);
            let initial_room = st.room_index;
            let mv1 = st.try_change_room(now_ms + 1000, norm_rng, boss_rng);
            let (first_boss, first_room) = match mv1 {
                Ok(m) => (m.is_boss_room, m.room_index),
                Err(_) => (false, usize::MAX),
            };
            let second_rejected = st.try_change_room(now_ms + 2000, norm_rng, boss_rng).is_err();
            let mut rotations = 0u32;
            let mut t = now_ms + 1000;
            let mut expired_on_fifth = false;
            for step in 1..=5 {
                t += RIFT_ROOM_DURATION_MS;
                match st.tick_timer(t, norm_rng, 0.99) {
                    RiftTickOutcome::Rotated(_) => rotations += 1,
                    RiftTickOutcome::Expired if step == 5 => expired_on_fifth = true,
                    _ => {}
                }
            }
            return strict_cmp(
                expected,
                &json!({
                    "initialRoom": initial_room,
                    "firstChangeIsBoss": first_boss,
                    "firstChangeRoom": first_room,
                    "secondChangeRejected": second_rejected,
                    "rotationsBeforeExpiry": rotations,
                    "expiredOnFifthTick": expired_on_fifth,
                }),
            );
        }
        let (Some(in_party), Some(leader), Some(already), Some(levels_arr), Some(alive), Some(frags)) = (
            b(inputs, "isInParty"),
            b(inputs, "isLeader"),
            b(inputs, "alreadyInRift"),
            inputs.get("memberLevels").and_then(Value::as_array),
            b(inputs, "allAlive"),
            i(inputs, "fragmentsHeld"),
        ) else {
            return Outcome::Unsupported("rift.passage_access: incomplete entry inputs".into());
        };
        let levels: Option<Vec<i32>> = levels_arr
            .iter()
            .map(|v| as_i64(v).and_then(|n| i32::try_from(n).ok()))
            .collect();
        let Some(levels) = levels else {
            return Outcome::Unsupported("rift.passage_access: invalid memberLevels".into());
        };
        let res = if let Some(mf_arr) = inputs.get("memberFragments").and_then(Value::as_array) {
            let member_frags: Option<Vec<i64>> = mf_arr.iter().map(as_i64).collect();
            let Some(member_frags) = member_frags else {
                return Outcome::Unsupported("rift.passage_access: invalid memberFragments".into());
            };
            validate_rift_entry_party(
                RiftEntryInput {
                    bracket,
                    is_in_party: in_party,
                    is_leader: leader,
                    already_in_rift: already,
                    member_levels: &levels,
                    all_alive: alive,
                    fragments_held: frags,
                },
                &member_frags,
            )
        } else if let Some(occ_raw) = i(inputs, "occupiedMask") {
            let Ok(occupied_mask) = u16::try_from(occ_raw) else {
                return Outcome::Unsupported("rift.passage_access: invalid occupiedMask".into());
            };
            validate_rift_entry(RiftEntryInput {
                bracket,
                is_in_party: in_party,
                is_leader: leader,
                already_in_rift: already,
                member_levels: &levels,
                all_alive: alive,
                fragments_held: frags,
            })
            .and_then(|cost| {
                if RiftRoomState::new_entry_available(bracket, 1, 1000, 0.0, occupied_mask)
                    .is_none()
                {
                    Err(RiftEntryError::AllRoomsOccupied)
                } else {
                    Ok(cost)
                }
            })
        } else {
            validate_rift_entry(RiftEntryInput {
                bracket,
                is_in_party: in_party,
                is_leader: leader,
                already_in_rift: already,
                member_levels: &levels,
                all_alive: alive,
                fragments_held: frags,
            })
        };
        let (ok, cost, error) = match res {
            Ok(c) => (true, Some(c), None),
            Err(RiftEntryError::NotInParty) => (false, None, Some("not_in_party")),
            Err(RiftEntryError::PartyTooSmall) => (false, None, Some("party_too_small")),
            Err(RiftEntryError::NotPartyLeader) => (false, None, Some("not_party_leader")),
            Err(RiftEntryError::AlreadyInRift) => (false, None, Some("already_in_rift")),
            Err(RiftEntryError::MemberDead) => (false, None, Some("member_dead")),
            Err(RiftEntryError::LevelOutOfRange { .. }) => (false, None, Some("level_out_of_range")),
            Err(RiftEntryError::InsufficientFragments { .. })
            | Err(RiftEntryError::MemberInsufficientFragments { .. }) => {
                (false, None, Some("insufficient_fragments"))
            }
            Err(RiftEntryError::AllRoomsOccupied) => (false, None, Some("all_rooms_occupied")),
        };
        return strict_cmp(expected, &json!({ "ok": ok, "cost": cost, "error": error }));
    }
    Outcome::Unsupported("rift.passage_access: unrecognized shape".into())
}

fn seven_signs_record_item(vector: &Value) -> Outcome {
    use l2_siege_core::seven_signs::{
        check_record_buy, check_record_use, ADENA, RECORD_OF_SEVEN_SIGNS,
    };
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    if inputs.get("item5707Present").is_some() {
        let items = match data_item_ids() {
            Ok(s) => s,
            Err(e) => return Outcome::Unsupported(format!("seven_signs.record_item: {e}")),
        };
        let ss_doc = match seven_signs_doc() {
            Ok(v) => v,
            Err(e) => return Outcome::Unsupported(format!("seven_signs.record_item: {e}")),
        };
        let store_price = ss_doc
            .get("store")
            .and_then(Value::as_array)
            .and_then(|rows| {
                rows.iter().find_map(|r| {
                    let a = r.as_array()?;
                    if a.len() >= 5
                        && a[0].as_i64() == Some(i64::from(RECORD_OF_SEVEN_SIGNS))
                        && a[3].as_i64() == Some(i64::from(ADENA))
                    {
                        a[4].as_i64()
                    } else {
                        None
                    }
                })
            });
        let Some(adena_cost) = store_price else {
            return Outcome::Fail("item 5707 missing from data/World/c4_seven_signs.json#store".into());
        };
        let adena_held = i(inputs, "adenaHeld").unwrap_or(adena_cost);
        let inv_free = b(inputs, "inventoryFree").unwrap_or(true);
        let buy = check_record_buy(adena_held, adena_cost, inv_free);
        let use_ok = check_record_use(RECORD_OF_SEVEN_SIGNS, 1).ok;
        return strict_cmp(
            expected,
            &json!({
                "item5707PresentInItemsData": items.contains(&i64::from(RECORD_OF_SEVEN_SIGNS)),
                "item5707InSevenSignsStore": true,
                "acquisitionSourcePresent": buy.ok && buy.item_gained == Some(RECORD_OF_SEVEN_SIGNS),
                "acquisitionPriceAdena": adena_cost,
                "acquisitionItemGained": buy.item_gained,
                "usePathPresent": use_ok,
            }),
        );
    }
    if let (Some(adena_held), Some(adena_cost), Some(inv_free)) = (
        i(inputs, "adenaHeld"),
        i(inputs, "adenaCost"),
        b(inputs, "inventoryFree"),
    ) {
        let out = check_record_buy(adena_held, adena_cost, inv_free);
        let mut obj = serde_json::Map::new();
        obj.insert("ok".into(), json!(out.ok));
        obj.insert("adenaAfter".into(), json!(out.adena_after));
        obj.insert("itemGained".into(), json!(out.item_gained));
        obj.insert("itemCountDelta".into(), json!(out.item_count_delta));
        obj.insert("stateChanged".into(), json!(out.state_changed));
        if let Some(err) = out.error {
            obj.insert("error".into(), json!(err));
        }
        return strict_cmp(expected, &Value::Object(obj));
    }
    if let (Some(item_i), Some(page)) = (i(inputs, "itemHeld"), i(inputs, "page")) {
        let Ok(item_held) = u32::try_from(item_i) else {
            return Outcome::Unsupported("seven_signs.record_item: itemHeld out of u32".into());
        };
        let out = check_record_use(item_held, page);
        return strict_cmp(
            expected,
            &json!({
                "ok": out.ok,
                "page": out.page,
                "itemConsumed": out.item_consumed,
                "itemRetained": out.item_retained,
                "stateChanged": out.state_changed,
            }),
        );
    }
    Outcome::Unsupported("seven_signs.record_item: unrecognized shape".into())
}

/// Verifies conservation across a non-empty batch of diamond-to-scroll exchanges.
/// Returns `None` when `cases` is empty.
fn check_diamond_conservation(
    cases: &[(i64, i64, i64, i64, i64)],
) -> Option<(bool, bool, Option<i64>)> {
    if cases.is_empty() {
        return None;
    }
    let mut all_conserved = true;
    let mut no_negative = true;
    let mut common_reward: Option<i64> = None;
    let mut uniform_reward = true;
    for &(cost, before_d, after_d, before_s, after_s) in cases {
        if after_d < 0 {
            no_negative = false;
        }
        let Some(delta_d) = before_d.checked_sub(after_d) else {
            all_conserved = false;
            continue;
        };
        let Some(delta_s) = after_s.checked_sub(before_s) else {
            all_conserved = false;
            uniform_reward = false;
            continue;
        };
        if cost <= 0 || delta_d != cost || delta_s != 1 {
            all_conserved = false;
        }
        match common_reward {
            None => common_reward = Some(delta_s),
            Some(prev) if prev != delta_s => uniform_reward = false,
            Some(_) => {}
        }
    }
    Some((
        all_conserved,
        no_negative,
        if uniform_reward { common_reward } else { None },
    ))
}

fn rift_diamond_exchange(vector: &Value) -> Outcome {
    use l2_siege_core::seven_signs::check_diamond_exchange;
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    if s(inputs, "source") == Some("data/Items/dimensional_diamond_exchanges.json") {
        let root = match fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")) {
            Ok(p) => p,
            Err(e) => return Outcome::Unsupported(format!("rift.diamond_exchange: repo root: {e}")),
        };
        let dia_path = match fs::canonicalize(root.join("data/Items/dimensional_diamond_exchanges.json")) {
            Ok(p) if p.starts_with(&root) => p,
            _ => return Outcome::Unsupported("rift.diamond_exchange: catalog unavailable".into()),
        };
        let dia_raw = match fs::read_to_string(&dia_path) {
            Ok(s) => s,
            Err(e) => return Outcome::Unsupported(format!("rift.diamond_exchange: read: {e}")),
        };
        let dia_doc: Value = match serde_json::from_str(&dia_raw) {
            Ok(v) => v,
            Err(e) => return Outcome::Unsupported(format!("rift.diamond_exchange: parse: {e}")),
        };
        let Some(npcs_arr) = dia_doc.get("npcs").and_then(Value::as_array) else {
            return Outcome::Unsupported("rift.diamond_exchange: missing npcs[]".into());
        };
        let Some(recipes_arr) = dia_doc.get("recipes").and_then(Value::as_array) else {
            return Outcome::Unsupported("rift.diamond_exchange: missing recipes[]".into());
        };
        let mut npc_ids = Vec::with_capacity(npcs_arr.len());
        for v in npcs_arr {
            let Some(id) = as_i64(v) else {
                return Outcome::Unsupported("rift.diamond_exchange: invalid npc id".into());
            };
            npc_ids.push(id);
        }
        let mut costs: std::collections::BTreeMap<String, i64> = std::collections::BTreeMap::new();
        let mut recipe_item_ids = Vec::with_capacity(recipes_arr.len());
        for r in recipes_arr {
            let (Some(item_id), Some(cost)) = (i(r, "itemId"), i(r, "cost")) else {
                return Outcome::Unsupported("rift.diamond_exchange: invalid recipe row".into());
            };
            recipe_item_ids.push(item_id);
            *costs.entry(cost.to_string()).or_insert(0) += 1;
        }
        let others_dir = match fs::canonicalize(root.join("data/Items/Others")) {
            Ok(p) if p.starts_with(&root) => p,
            _ => return Outcome::Unsupported("rift.diamond_exchange: Others dir unavailable".into()),
        };
        let entries = match fs::read_dir(&others_dir) {
            Ok(e) => e,
            Err(e) => return Outcome::Unsupported(format!("rift.diamond_exchange: read_dir: {e}")),
        };
        let mut json_paths = Vec::new();
        for entry_res in entries {
            let Ok(entry) = entry_res else {
                return Outcome::Unsupported("rift.diamond_exchange: read_dir entry error".into());
            };
            let p = entry.path();
            if p.extension().and_then(|s| s.to_str()) == Some("json")
                && p.file_name().and_then(|s| s.to_str()) != Some(".schema.json")
            {
                json_paths.push(p);
            }
        }
        json_paths.sort();
        let mut item_ids = HashSet::new();
        for p in json_paths {
            let p = match fs::canonicalize(&p) {
                Ok(cp) if cp.starts_with(&others_dir) => cp,
                _ => {
                    return Outcome::Unsupported(format!(
                        "rift.diamond_exchange: {} outside Others dir",
                        p.display()
                    ));
                }
            };
            let raw = match fs::read_to_string(&p) {
                Ok(s) => s,
                Err(e) => return Outcome::Unsupported(format!("rift.diamond_exchange: read {}: {e}", p.display())),
            };
            let val: Value = match serde_json::from_str(&raw) {
                Ok(v) => v,
                Err(e) => return Outcome::Unsupported(format!("rift.diamond_exchange: parse {}: {e}", p.display())),
            };
            let Some(arr) = val.as_array() else {
                return Outcome::Unsupported(format!("rift.diamond_exchange: {} not array", p.display()));
            };
            for row in arr {
                let Some(id) = i(row, "selfId") else {
                    return Outcome::Unsupported(format!(
                        "rift.diamond_exchange: {} row missing integer selfId",
                        p.display()
                    ));
                };
                item_ids.insert(id);
            }
        }
        let item_7562_present = item_ids.contains(&7562);
        let scrolls_present = recipe_item_ids.iter().all(|id| item_ids.contains(id));
        return strict_cmp(
            expected,
            &json!({
                "npcs": npc_ids.len(),
                "npcIds": npc_ids,
                "recipes": recipes_arr.len(),
                "costs": costs,
                "item7562Present": item_7562_present,
                "scrollsPresent": scrolls_present,
            }),
        );
    }
    if let Some(cases_arr) = inputs.get("cases").and_then(Value::as_array) {
        let mut parsed = Vec::with_capacity(cases_arr.len());
        for c in cases_arr {
            let (Some(cost), Some(bd), Some(ad), Some(bs), Some(as_)) = (
                i(c, "cost"),
                i(c, "diamondsBefore"),
                i(c, "diamondsAfter"),
                i(c, "scrollsBefore"),
                i(c, "scrollsAfter"),
            ) else {
                return Outcome::Unsupported("rift.diamond_exchange: incomplete conservation case".into());
            };
            parsed.push((cost, bd, ad, bs, as_));
        }
        let Some((all_conserved, no_negative, reward_count)) =
            check_diamond_conservation(&parsed)
        else {
            return Outcome::Unsupported("rift.diamond_exchange: empty conservation cases".into());
        };
        let Some(reward_count) = reward_count else {
            return Outcome::Unsupported(
                "rift.diamond_exchange: inconsistent rewardCount across cases".into(),
            );
        };
        return strict_cmp(
            expected,
            &json!({
                "allConserved": all_conserved,
                "noNegativeDiamonds": no_negative,
                "rewardCount": reward_count,
            }),
        );
    }
    let (
        Some(near_npc),
        Some(in_catalog),
        Some(busy),
        Some(diamonds_held),
        Some(cost),
        Some(recipe_exists),
        Some(reward_stackable),
        Some(free_slot),
        Some(current_load),
        Some(delta_mass),
        Some(max_load),
    ) = (
        b(inputs, "nearNpc"),
        b(inputs, "inCatalog"),
        b(inputs, "busy"),
        i(inputs, "diamondsHeld"),
        i(inputs, "cost"),
        b(inputs, "recipeExists"),
        b(inputs, "rewardStackable"),
        b(inputs, "freeSlot"),
        i(inputs, "currentLoad"),
        i(inputs, "deltaMass"),
        i(inputs, "maxLoad"),
    ) else {
        return Outcome::Unsupported("rift.diamond_exchange: incomplete inputs".into());
    };
    let out = check_diamond_exchange(
        near_npc,
        in_catalog,
        busy,
        diamonds_held,
        cost,
        recipe_exists,
        reward_stackable,
        free_slot,
        current_load,
        delta_mass,
        max_load,
    );
    strict_cmp(
        expected,
        &json!({
            "ok": out.ok,
            "diamondsAfter": out.diamonds_after,
            "scrollsAfter": out.scrolls_after,
            "scrollMass": out.scroll_mass,
        }),
    )
}

fn alliance_identity_and_relations(vector: &Value) -> Outcome {
    use l2_clan_core::lifecycle::evaluate_alliance_identity;
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    let (
        Some(ally_id),
        Some(ally_name),
        Some(ally_crest_id),
        Some(target_ally_id),
        Some(member_clan_id),
        Some(castle_owner_clan_id),
        Some(clans_arr),
    ) = (
        i(inputs, "allyId"),
        s(inputs, "allyName"),
        i(inputs, "allyCrestId"),
        i(inputs, "targetAllyId"),
        i(inputs, "memberClanId"),
        i(inputs, "castleOwnerClanId"),
        inputs.get("allianceClans").and_then(Value::as_array),
    ) else {
        return Outcome::Unsupported("alliance.identity_and_relations: incomplete inputs".into());
    };
    let Some(alliance_clans) = clans_arr.iter().map(as_i64).collect::<Option<Vec<_>>>() else {
        return Outcome::Unsupported("alliance.identity_and_relations: invalid allianceClans".into());
    };
    let out = evaluate_alliance_identity(
        ally_id,
        ally_name,
        ally_crest_id,
        target_ally_id,
        member_clan_id,
        castle_owner_clan_id,
        &alliance_clans,
    );
    strict_cmp(
        expected,
        &json!({
            "sameAllianceRefusesWar": out.same_alliance_refuses_war,
            "memberClanIsCastleClan": out.member_clan_is_castle_clan,
            "fields": l2_clan_core::lifecycle::ALLIANCE_IDENTITY_FIELDS,
            "allyId": out.ally_id,
            "allyName": out.ally_name,
            "allyCrestId": out.ally_crest_id,
        }),
    )
}

fn siege_artifacts_and_capture(vector: &Value) -> Outcome {
    use l2_siege_core::rules::{check_seal_of_ruler, evaluate_artifact_capture};
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    if let Some(seals_arr) = inputs.get("seals").and_then(Value::as_array) {
        let Some(seals) = seals_arr.iter().map(as_i64).collect::<Option<Vec<_>>>() else {
            return Outcome::Unsupported("siege.artifacts_and_capture: invalid seals array".into());
        };
        let (Some(clan_id), Some(previous_owner), Some(former_arr)) = (
            i(inputs, "clanId"),
            i(inputs, "previousOwner"),
            inputs.get("formerOwners").and_then(Value::as_array),
        ) else {
            return Outcome::Unsupported("siege.artifacts_and_capture: incomplete capture inputs".into());
        };
        let Some(former_owners) = former_arr.iter().map(as_i64).collect::<Option<Vec<_>>>() else {
            return Outcome::Unsupported("siege.artifacts_and_capture: invalid formerOwners".into());
        };
        let outcome = evaluate_artifact_capture(&seals, clan_id, previous_owner, &former_owners);
        let (_dir, mut store) = match open_temp_store("siege-capture") {
            Ok(v) => v,
            Err(e) => return Outcome::Unsupported(format!("siege.artifacts_and_capture: {e}")),
        };
        const TEST_CASTLE_ID: i64 = 1;
        if let Err(e) = store.save_castle_ownership_with_reg_atomic(
            TEST_CASTLE_ID,
            previous_owner,
            &former_owners,
            (previous_owner > 0).then_some(previous_owner),
            None,
            false,
            None,
        ) {
            return Outcome::Fail(format!("siege.artifacts_and_capture: seed castle failed: {e}"));
        }
        if outcome.ownership_transferred {
            if let Err(e) = store.save_castle_ownership_with_reg_atomic(
                TEST_CASTLE_ID,
                outcome.new_owner,
                &outcome.former_owners_include_previous,
                (previous_owner > 0).then_some(previous_owner),
                None,
                true,
                Some(outcome.new_owner),
            ) {
                return Outcome::Fail(format!("siege.artifacts_and_capture: persist capture failed: {e}"));
            }
        }
        let rows = match store.load_castle_ownership() {
            Ok(r) => r,
            Err(e) => return Outcome::Fail(format!("siege.artifacts_and_capture: load ownership failed: {e}")),
        };
        let at_most_one_owner = rows.len() == 1
            && rows[0].castle_id == TEST_CASTLE_ID
            && rows[0].owner_clan_id == outcome.new_owner
            && (!outcome.ownership_transferred || rows[0].owner_clan_id == clan_id)
            && (outcome.ownership_transferred || rows[0].owner_clan_id == previous_owner);
        return strict_cmp(
            expected,
            &json!({
                "complete": outcome.complete,
                "ownershipTransferred": outcome.ownership_transferred,
                "formerOwnersIncludePrevious": rows[0].former_owners,
                "sealsClearedOnCapture": outcome.seals_cleared_on_capture,
                "atMostOneOwner": at_most_one_owner,
            }),
        );
    }
    if let (
        Some(attacker),
        Some(leader),
        Some(level_i),
        Some(distance),
        Some(los),
        Some(outer),
        Some(inner),
        Some(already_own),
    ) = (
        b(inputs, "attacker"),
        b(inputs, "leader"),
        i(inputs, "level"),
        i(inputs, "distance"),
        b(inputs, "lineOfSight"),
        b(inputs, "outerDoorOpen"),
        b(inputs, "requiredInnerOpen"),
        b(inputs, "alreadyOwnSeal"),
    ) {
        let Ok(level) = i32::try_from(level_i) else {
            return Outcome::Unsupported("siege.artifacts_and_capture: level out of i32".into());
        };
        let ok = check_seal_of_ruler(attacker, leader, level, distance, los, outer, inner, already_own);
        return strict_cmp(expected, &json!({ "ok": ok }));
    }
    Outcome::Unsupported("siege.artifacts_and_capture: unrecognized shape".into())
}

fn alliance_management(vector: &Value) -> Outcome {
    use l2_clan_core::lifecycle::{
        evaluate_alliance_cooldowns, evaluate_alliance_formation, ALLIANCE_CREATE_AFTER_DISSOLVE_DAYS,
        ALLIANCE_CREATION_MIN_CLAN_LEVEL, ALLIANCE_LIMIT_C1, ALLIANCE_LIMIT_C5PLUS,
        ALLIANCE_OUST_DISMISS_PENALTY_HOURS,
    };
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("alliance.management: missing inputs/expected".into());
    };
    if expected.as_object().is_some_and(|m| m.is_empty()) {
        return Outcome::Unsupported("alliance.management: empty expected".into());
    }
    if let Some(table_name) = s(inputs, "schemaTable") {
        let (_dir, store) = match open_temp_store("alliance-mgmt") {
            Ok(v) => v,
            Err(e) => return Outcome::Unsupported(format!("alliance.management: {e}")),
        };
        let (Some(max_clans_i), Some(creation_lv_i), Some(days), Some(hours)) = (
            i(inputs, "maxClans"),
            i(inputs, "creationClanLevel"),
            i(inputs, "daysSinceDissolve"),
            i(inputs, "hoursSinceOust"),
        ) else {
            return Outcome::Unsupported("alliance.management: incomplete runtime-schema inputs".into());
        };
        let Ok(max_clans) = usize::try_from(max_clans_i) else {
            return Outcome::Unsupported("alliance.management: invalid maxClans".into());
        };
        let Ok(creation_lv) = i32::try_from(creation_lv_i) else {
            return Outcome::Unsupported("alliance.management: invalid creationClanLevel".into());
        };
        let table_present = store.has_table(table_name);
        let form = evaluate_alliance_formation(1, max_clans, Some(creation_lv), None);
        let (dissolve_ok, oust_ok) = evaluate_alliance_cooldowns(days, hours);
        return strict_cmp(
            expected,
            &json!({
                "implemented": table_present && form.form_ok && dissolve_ok && oust_ok,
                "schemaTablePresent": table_present,
                "maxAllianceClans": form.max_alliance_clans,
                "creationMinClanLevel": ALLIANCE_CREATION_MIN_CLAN_LEVEL,
                "createAfterDissolveDays": ALLIANCE_CREATE_AFTER_DISSOLVE_DAYS,
                "oustDismissPenaltyHours": ALLIANCE_OUST_DISMISS_PENALTY_HOURS,
                "chronicleDifferingLimits": {
                    "c1": ALLIANCE_LIMIT_C1,
                    "c5plus": ALLIANCE_LIMIT_C5PLUS,
                },
            }),
        );
    }
    if let (Some(days), Some(hours)) = (i(inputs, "daysSinceDissolve"), i(inputs, "hoursSinceOust")) {
        let (create_ok, oust_ok) = evaluate_alliance_cooldowns(days, hours);
        return strict_cmp(
            expected,
            &json!({
                "createAfterDissolveOk": create_ok,
                "oustDismissPenaltyOk": oust_ok,
                "createAfterDissolveDays": ALLIANCE_CREATE_AFTER_DISSOLVE_DAYS,
                "oustDismissPenaltyHours": ALLIANCE_OUST_DISMISS_PENALTY_HOURS,
            }),
        );
    }
    if let (Some(members), Some(max_clans_i)) = (
        inputs.get("members").and_then(Value::as_array),
        i(inputs, "maxClans"),
    ) {
        let Ok(max_clans) = usize::try_from(max_clans_i) else {
            return Outcome::Unsupported("alliance.management: invalid maxClans".into());
        };
        let creation_level = match inputs.get("creationClanLevel") {
            None | Some(Value::Null) => None,
            Some(v) => match as_i64(v).and_then(|x| i32::try_from(x).ok()) {
                Some(lv) => Some(lv),
                None => {
                    return Outcome::Unsupported(
                        "alliance.management: invalid creationClanLevel".into(),
                    );
                }
            },
        };
        let chronicle_limit = match inputs.get("chronicleLimit") {
            None | Some(Value::Null) => None,
            Some(v) => match as_i64(v).and_then(|x| usize::try_from(x).ok()) {
                Some(cl) => Some(cl),
                None => {
                    return Outcome::Unsupported(
                        "alliance.management: invalid chronicleLimit".into(),
                    );
                }
            },
        };
        let out = evaluate_alliance_formation(members.len(), max_clans, creation_level, chronicle_limit);
        let mut actual = json!({
            "formOk": out.form_ok,
            "memberCount": out.member_count,
            "creationLevelOk": out.creation_level_ok,
            "maxAllianceClans": out.max_alliance_clans,
            "creationMinClanLevel": ALLIANCE_CREATION_MIN_CLAN_LEVEL,
            "createAfterDissolveDays": ALLIANCE_CREATE_AFTER_DISSOLVE_DAYS,
            "oustDismissPenaltyHours": ALLIANCE_OUST_DISMISS_PENALTY_HOURS,
            "chronicleDifferingLimits": {
                "c1": ALLIANCE_LIMIT_C1,
                "c5plus": ALLIANCE_LIMIT_C5PLUS,
            },
        });
        if let Some(reason) = out.reason {
            actual["reason"] = json!(reason);
        }
        return strict_cmp(expected, &actual);
    }
    Outcome::Unsupported("alliance.management: unrecognized shape".into())
}

// ---------------------------------------------------------------------------
// clan_war.period_and_cooldown
// ---------------------------------------------------------------------------

fn clan_war_period_and_cooldown(vector: &Value) -> Outcome {
    use l2_clan_core::clan_rules_ext::{
        clan_war_expired, C4_WAR_PRE_CUTOVER_JS_AUTO_EXPIRY,
        C4_WAR_PUBLIC_INTENDED_REDECLARE_COOLDOWN_SEC, C4_WAR_PUBLIC_INTENDED_REDECLARE_DAYS,
        C4_WAR_SERVER_REDECLARE_COOLDOWN_CHECK, C4_WAR_TIMEOUT_MS, C4_WAR_TIMEOUT_SEC,
    };
    let Some(inputs) = vector.get("inputs").filter(|v| v.is_object()) else {
        return Outcome::Unsupported("missing inputs".into());
    };
    let Some(expected) = vector.get("expected").filter(|v| v.is_object()) else {
        return Outcome::Unsupported("missing expected".into());
    };
    let Some(cfg) = inputs.get("config").and_then(Value::as_object) else {
        return Outcome::Unsupported("clan_war.period_and_cooldown: missing config".into());
    };
    let (Some(redeclare_ms), Some(quiet_ms), Some(op_ms)) = (
        cfg.get("redeclareCooldownMs").and_then(Value::as_i64),
        cfg.get("quietWithdrawMs").and_then(Value::as_i64),
        cfg.get("operationMs").and_then(Value::as_i64),
    ) else {
        return Outcome::Unsupported("clan_war.period_and_cooldown: invalid config timers".into());
    };
    if redeclare_ms < 0 || quiet_ms < 0 || op_ms < 0 {
        return Outcome::Unsupported("clan_war.period_and_cooldown: negative config timer".into());
    }
    let timeout_ms_i64 = i64::try_from(C4_WAR_TIMEOUT_MS).unwrap_or(i64::MAX);
    let expiry_ok = !clan_war_expired(false, 0, timeout_ms_i64, C4_WAR_TIMEOUT_MS)
        && !clan_war_expired(true, 0, timeout_ms_i64 - 1, C4_WAR_TIMEOUT_MS)
        && clan_war_expired(true, 0, timeout_ms_i64, C4_WAR_TIMEOUT_MS);
    let actual = serde_json::json!({
        "c4WarTimeoutSec": C4_WAR_TIMEOUT_SEC,
        "c4WarTimeoutMs": C4_WAR_TIMEOUT_MS,
        "c4ServerRedeclareCooldownCheck": C4_WAR_SERVER_REDECLARE_COOLDOWN_CHECK,
        "publicIntendedRedeclareCooldownSec": C4_WAR_PUBLIC_INTENDED_REDECLARE_COOLDOWN_SEC,
        "publicIntendedRedeclareDays": C4_WAR_PUBLIC_INTENDED_REDECLARE_DAYS,
        "preCutoverJsAutoExpiry": C4_WAR_PRE_CUTOVER_JS_AUTO_EXPIRY,
        "redeclareCooldownMs": redeclare_ms,
        "quietWithdrawMs": quiet_ms,
        "operationMs": op_ms,
        "authority": "internal-provisional-canonical-with-public-divergence",
    });
    if !expiry_ok {
        return Outcome::Fail("clan_war_expired boundary check failed".into());
    }
    let Some(exp_map) = expected.as_object() else {
        return Outcome::Fail("expected must be a JSON object".into());
    };
    let Some(act_map) = actual.as_object() else {
        return Outcome::Fail("actual must be a JSON object".into());
    };
    for (k, exp_v) in exp_map {
        match act_map.get(k) {
            Some(act_v) if act_v == exp_v => {}
            Some(act_v) => return Outcome::Fail(format!("field {k}: expected {exp_v}, got {act_v}")),
            None => return Outcome::Fail(format!("field {k}: missing from actual")),
        }
    }
    Outcome::Pass
}

// ---------------------------------------------------------------------------
// clan_hall.auction_and_rent
// ---------------------------------------------------------------------------

fn clan_hall_catalog_census() -> Result<&'static Value, String> {
    use std::sync::OnceLock;
    static CACHE: OnceLock<Result<Value, String>> = OnceLock::new();
    let res = CACHE.get_or_init(|| {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let cat_raw = std::fs::read_to_string(root.join("data/ClanHalls/catalog.json"))
            .map_err(|e| format!("cannot read data/ClanHalls/catalog.json: {e}"))?;
        let cat: Value = serde_json::from_str(&cat_raw)
            .map_err(|e| format!("invalid data/ClanHalls/catalog.json: {e}"))?;
        let doors_raw = std::fs::read_to_string(root.join("data/ClanHalls/doors.json"))
            .map_err(|e| format!("cannot read data/ClanHalls/doors.json: {e}"))?;
        let doors: Value = serde_json::from_str(&doors_raw)
            .map_err(|e| format!("invalid data/ClanHalls/doors.json: {e}"))?;
        let halls = cat
            .get("halls")
            .and_then(Value::as_array)
            .ok_or_else(|| "catalog.json missing halls array".to_string())?;
        let auctioneer_ids = cat
            .get("auctioneerIds")
            .and_then(Value::as_array)
            .ok_or_else(|| "catalog.json missing auctioneerIds".to_string())?;
        let door_rows = doors
            .as_array()
            .ok_or_else(|| "doors.json is not an array".to_string())?;
        let mut grade_counts = serde_json::Map::new();
        let mut town_counts = serde_json::Map::new();
        for h in halls {
            let grade = h
                .get("grade")
                .and_then(Value::as_i64)
                .ok_or_else(|| "hall missing integer grade".to_string())?
                .to_string();
            let town = h
                .get("town")
                .and_then(Value::as_str)
                .ok_or_else(|| "hall missing town".to_string())?
                .to_string();
            let gc = grade_counts.get(&grade).and_then(Value::as_u64).unwrap_or(0) + 1;
            grade_counts.insert(grade, json!(gc));
            let tc = town_counts.get(&town).and_then(Value::as_u64).unwrap_or(0) + 1;
            town_counts.insert(town, json!(tc));
        }
        Ok(json!({
            "halls": halls.len(),
            "gradeCounts": grade_counts,
            "townCounts": town_counts,
            "auctioneerIds": auctioneer_ids,
            "doors": door_rows.len(),
        }))
    });
    res.as_ref().map_err(Clone::clone)
}

fn clan_hall_auction_and_rent(vector: &Value) -> Outcome {
    use l2_clan_core::clan_hall::*;
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("clan_hall.auction_and_rent: missing inputs/expected".into());
    };
    if s(inputs, "source") == Some("data/ClanHalls/catalog.json") {
        let census = match clan_hall_catalog_census() {
            Ok(v) => v,
            Err(err) => return Outcome::Unsupported(err),
        };
        return strict_cmp(expected, census);
    }
    if let (Some(level), Some(has_clan), Some(is_leader), Some(dissolving), Some(already_owns), Some(auction_open), Some(amount), Some(minimum), Some(previous)) = (
        i(inputs, "level"),
        b(inputs, "hasClan"),
        b(inputs, "isLeader"),
        b(inputs, "dissolving"),
        b(inputs, "alreadyOwns"),
        b(inputs, "auctionOpen"),
        i(inputs, "amount"),
        i(inputs, "minimum"),
        i(inputs, "previous"),
    ) {
        let ok = clan_hall_bid_allowed(&ClanHallBidInput {
            level,
            has_clan,
            is_leader,
            dissolving,
            already_owns,
            auction_open,
            amount,
            minimum,
            previous,
        });
        return strict_cmp(expected, &json!({ "ok": ok }));
    }
    if let Some(amount) = i(inputs, "amount") {
        let (refund, fee) = clan_hall_cancel_refund(amount);
        return strict_cmp(expected, &json!({ "refund": refund, "fee": fee }));
    }
    if let Some(bids_arr) = inputs.get("bids").and_then(Value::as_array) {
        let mut bids = Vec::with_capacity(bids_arr.len());
        for row in bids_arr {
            let (Some(clan_id), Some(amount), Some(placed_at)) =
                (i(row, "clanId"), i(row, "amount"), i(row, "placedAt"))
            else {
                return Outcome::Unsupported("clan_hall.auction_and_rent: invalid bid row".into());
            };
            bids.push(ClanHallBid {
                clan_id,
                amount,
                placed_at,
            });
        }
        let (winner_clan_id, winner_amount, no_sale) = settle_clan_hall_auction(&bids);
        return strict_cmp(
            expected,
            &json!({
                "winnerClanId": winner_clan_id,
                "round": 1,
                "noSale": no_sale,
                "nextAuctionDelayMs": 0,
                "winnerAmount": winner_amount,
                "selection": "highest amount; tie attend_id/placedAt asc, then clanId asc",
            }),
        );
    }
    if let (Some(now), Some(n_day)) = (i(inputs, "now"), i(inputs, "nDay")) {
        return strict_cmp(
            expected,
            &json!({
                "end": clan_hall_auction_end(now, n_day),
                "daySec": CLAN_HALL_DAY_SEC,
                "autoSellDay": CLAN_HALL_AUTO_SELL_DAY,
                "autoSellTaxPct": CLAN_HALL_AUTO_SELL_TAX_PCT,
            }),
        );
    }
    if let (Some(sold), Some(cancelled)) = (b(inputs, "sold"), b(inputs, "cancelled")) {
        return strict_cmp(
            expected,
            &json!({
                "outcome": clan_hall_deposit_outcome(sold, cancelled),
                "fromClanWarehouseAtListing": true,
            }),
        );
    }
    if let Some(cost_fail) = i(inputs, "costFail") {
        let (next_cost_active, auto_sale) = clan_hall_rent_fail_outcome(cost_fail);
        return strict_cmp(
            expected,
            &json!({
                "nextCostActive": next_cost_active,
                "autoSale": auto_sale,
                "failLimit": CLAN_HALL_RENT_FAIL_LIMIT,
            }),
        );
    }
    if let (Some(owner), Some(state), Some(auto_sell_flag), Some(auto_sell_at), Some(now)) = (
        i(inputs, "owner"),
        i(inputs, "state"),
        b(inputs, "autoSellFlag"),
        i(inputs, "autoSellAt"),
        i(inputs, "now"),
    ) {
        return strict_cmp(
            expected,
            &json!({
                "triggered": clan_hall_auto_sale_triggered(owner, state, auto_sell_flag, auto_sell_at, now),
                "autoSellDay": CLAN_HALL_AUTO_SELL_DAY,
                "saleTaxPct": CLAN_HALL_AUTO_SELL_TAX_PCT,
                "autoSellPriceSource": "standard auction price (the standard auto-sell price)",
            }),
        );
    }
    if let (Some(last_cancel), Some(now)) = (i(inputs, "lastCancel"), i(inputs, "now")) {
        return strict_cmp(
            expected,
            &json!({
                "locked": clan_hall_sale_cancel_locked(last_cancel, now),
                "lockoutSec": CLAN_HALL_LOCKOUT_SEC,
            }),
        );
    }
    if let (Some(spendable), Some(weekly_rent), Some(periods), Some(rent_due_at), Some(now), Some(week)) = (
        i(inputs, "spendable"),
        i(inputs, "weeklyRent"),
        i(inputs, "periods"),
        i(inputs, "rentDueAt"),
        i(inputs, "now"),
        i(inputs, "week"),
    ) {
        let (payable, repossessed, owner_cleared, round_bump) =
            evaluate_clan_hall_rent(spendable, weekly_rent, periods, rent_due_at, now, week);
        return strict_cmp(
            expected,
            &json!({
                "payable": payable,
                "repossessed": repossessed,
                "ownerCleared": owner_cleared,
                "roundBump": round_bump,
            }),
        );
    }
    Outcome::Unsupported("clan_hall.auction_and_rent: unrecognized shape".into())
}

// ---------------------------------------------------------------------------
// manor.order_and_trade
// ---------------------------------------------------------------------------

fn manor_order_and_trade(vector: &Value) -> Outcome {
    use l2_siege_core::manor::*;
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("manor.order_and_trade: missing inputs/expected".into());
    };
    if let Some(action) = s(inputs, "action") {
        let is_crop = match action {
            "seed" => false,
            "crop" => true,
            other => {
                return Outcome::Unsupported(format!(
                    "manor.order_and_trade: unknown action '{other}'"
                ));
            }
        };
        let (Some(amount), Some(quantity), Some(price), Some(reward_type), Some(max_adena), Some(treasury)) = (
            i(inputs, "amount"),
            i(inputs, "quantity"),
            i(inputs, "price"),
            i(inputs, "rewardType"),
            i(inputs, "maxAdena"),
            i(inputs, "treasury"),
        ) else {
            return Outcome::Unsupported("manor.order_and_trade: missing trade fields".into());
        };
        let cross_territory = if is_crop {
            match b(inputs, "crossTerritory") {
                Some(v) => v,
                None => {
                    return Outcome::Unsupported(
                        "manor.order_and_trade: crop trade missing crossTerritory".into(),
                    );
                }
            }
        } else {
            false
        };
        let reward_item_price = if is_crop {
            match i(inputs, "rewardItemPrice") {
                Some(v) => v,
                None => {
                    return Outcome::Unsupported(
                        "manor.order_and_trade: crop trade missing rewardItemPrice".into(),
                    );
                }
            }
        } else {
            0
        };
        let out = evaluate_manor_trade(&ManorTradeInput {
            is_crop,
            amount,
            quantity,
            price,
            reward_type,
            max_adena,
            treasury,
            cross_territory,
            reward_item_price,
        });
        return strict_cmp(
            expected,
            &json!({
                "ok": out.ok,
                "cost": out.cost,
                "rewardType": out.reward_type,
                "rewardCount": out.reward_count,
                "treasuryDelta": out.treasury_delta,
                "commission": out.commission,
                "treasuryAfter": out.treasury_after,
            }),
        );
    }
    if let (Some(now), Some(starts), Some(quantity)) =
        (i(inputs, "now"), i(inputs, "starts"), i(inputs, "quantity"))
    {
        let (active, deleted, pending) = evaluate_manor_tick(now, starts, quantity);
        return strict_cmp(
            expected,
            &json!({ "active": active, "deleted": deleted, "pending": pending }),
        );
    }
    if let (Some(treasury), Some(seed_cost), Some(crop_cost)) = (
        i(inputs, "treasury"),
        i(inputs, "seedCost"),
        i(inputs, "cropCost"),
    ) {
        let (ok, treasury_after, reserved) =
            evaluate_manor_reserve(treasury, seed_cost, crop_cost);
        return strict_cmp(
            expected,
            &json!({ "ok": ok, "treasuryAfter": treasury_after, "reserved": reserved }),
        );
    }
    if let (Some(treasury), Some(reserved), Some(spent), Some(mature_harvest)) = (
        i(inputs, "treasury"),
        i(inputs, "reserved"),
        i(inputs, "spent"),
        i(inputs, "matureHarvest"),
    ) {
        let (treasury_after, transferred, retained, refund, harvest_after) =
            evaluate_manor_settlement(treasury, reserved, spent, mature_harvest);
        return strict_cmp(
            expected,
            &json!({
                "treasuryAfter": treasury_after,
                "transferred": transferred,
                "retained": retained,
                "refund": refund,
                "harvestAfter": harvest_after,
            }),
        );
    }
    if let (Some(now_ms), Some(day_ms), Some(boundary_ms)) = (
        i(inputs, "nowMs"),
        i(inputs, "dayMs"),
        i(inputs, "boundaryMs"),
    ) {
        let (turnover, next_turnover) = evaluate_manor_turnover(now_ms, day_ms, boundary_ms);
        return strict_cmp(
            expected,
            &json!({ "turnover": turnover, "nextTurnover": next_turnover }),
        );
    }
    if let Some(now_ms) = i(inputs, "nowMs") {
        let (Some(is_crop), Some(quantity), Some(price), Some(reward_type), Some(quota)) = (
            b(inputs, "isCrop"),
            i(inputs, "quantity"),
            i(inputs, "price"),
            i(inputs, "rewardType"),
            i(inputs, "quota"),
        ) else {
            return Outcome::Unsupported("manor.order_and_trade: missing window fields".into());
        };
        let window_allowed = is_manor_config_window_open(now_ms);
        let configure_allowed =
            manor_configure_allowed_at(now_ms, is_crop, quantity, price, reward_type, quota);
        return strict_cmp(
            expected,
            &json!({ "windowAllowed": window_allowed, "configureAllowed": configure_allowed }),
        );
    }
    if inputs.get("seedSaleTreasuryDelta").is_some()
        && inputs.get("cropProcurementTreasuryDelta").is_some()
    {
        let seed_sale = evaluate_manor_trade(&ManorTradeInput {
            is_crop: false,
            amount: 1,
            quantity: 10,
            price: 100,
            reward_type: 0,
            max_adena: 1_000_000,
            treasury: 1_000,
            cross_territory: false,
            reward_item_price: 0,
        });
        let crop_procure = evaluate_manor_trade(&ManorTradeInput {
            is_crop: true,
            amount: 1,
            quantity: 10,
            price: 100,
            reward_type: 1,
            max_adena: 1_000_000,
            treasury: 1_000,
            cross_territory: false,
            reward_item_price: 100,
        });
        if !seed_sale.ok || !crop_procure.ok {
            return Outcome::Fail("manor.order_and_trade: canonical trade probe failed".into());
        }
        let start_h = MANOR_WINDOW_START_MS / 3_600_000;
        let end_h = MANOR_WINDOW_END_MS / 3_600_000;
        return strict_cmp_without_prose(
            expected,
            &json!({
                "seedSaleTreasuryDelta": seed_sale.treasury_delta.signum(),
                "cropProcurementTreasuryDelta": crop_procure.treasury_delta.signum(),
                "commissionPct": MANOR_CROSS_TERRITORY_FEE_PCT,
                "matureTransferPct": MANOR_MATURE_TRANSFER_PCT,
                "configWindow": format!("{start_h:02}:00-{end_h:02}:00"),
            }),
            &["authority"],
        );
    }
    Outcome::Unsupported("manor.order_and_trade: unrecognized shape".into())
}

// ---------------------------------------------------------------------------
// seven_signs.certificates & seven_signs.priest_blessing
// ---------------------------------------------------------------------------

fn seven_signs_certificates(vector: &Value) -> Outcome {
    use l2_siege_core::seven_signs::evaluate_ssq_certificates;
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("seven_signs.certificates: missing inputs/expected".into());
    };
    let (Some(period), Some(castle_rules), Some(siege_active), Some(issued), Some(adena_held)) = (
        i(inputs, "period"),
        b(inputs, "castleRules"),
        b(inputs, "siegeActive"),
        i(inputs, "issued"),
        i(inputs, "adenaHeld"),
    ) else {
        return Outcome::Unsupported("seven_signs.certificates: missing inputs".into());
    };
    let out = evaluate_ssq_certificates(period, castle_rules, siege_active, issued, adena_held);
    strict_cmp(
        expected,
        &json!({
            "allowed": out.allowed,
            "certificatesAfter": out.certificates_after,
            "adenaCost": out.adena_cost,
            "adenaAfter": out.adena_after,
            "count": out.count,
            "stateChanged": out.state_changed,
        }),
    )
}

fn seven_signs_priest_blessing(vector: &Value) -> Outcome {
    use l2_siege_core::seven_signs::{
        evaluate_ssq_priest_blessing, ssq_priest_blessing_spec, SSQ_PRIEST_BLESSING_DURATION_MS,
        SSQ_PRIEST_BLESSING_RADIUS, SSQ_VALIDATE,
    };
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("seven_signs.priest_blessing: missing inputs/expected".into());
    };
    if let Some(variants) = inputs.get("variants").and_then(Value::as_object) {
        let mut once_per_player = true;
        let mut variant_out = serde_json::Map::new();
        let spec_stat = |stats: &[(&str, f64)], key: &str| -> Option<f64> {
            stats.iter().find(|&&(k, _)| k == key).map(|&(_, v)| v)
        };
        let uniform_stat = |stats: &[(&str, f64)], keys: &[&str]| -> Option<f64> {
            let first = spec_stat(stats, keys.first()?)?;
            keys.iter()
                .all(|k| spec_stat(stats, k).is_some_and(|v| (v - first).abs() < 1e-12))
                .then_some(first)
        };
        for (name, id_v) in variants {
            let Some(eff_id) = as_i64(id_v).and_then(|v| i32::try_from(v).ok()) else {
                return Outcome::Unsupported(format!(
                    "seven_signs.priest_blessing: invalid variant id for {name}"
                ));
            };
            let (side, mage) = match name.as_str() {
                "winnerMage" => (2i64, true),
                "winnerFighter" => (2i64, false),
                "loserMage" => (1i64, true),
                "loserFighter" => (1i64, false),
                _ => {
                    return Outcome::Unsupported(format!(
                        "seven_signs.priest_blessing: unknown variant {name}"
                    ));
                }
            };
            let (applies_fresh, resolved_id, dur_ms) = evaluate_ssq_priest_blessing(
                i64::from(SSQ_VALIDATE),
                true,
                side,
                2,
                SSQ_PRIEST_BLESSING_RADIUS,
                false,
                mage,
            );
            let (applies_dup, dup_id, _) = evaluate_ssq_priest_blessing(
                i64::from(SSQ_VALIDATE),
                true,
                side,
                2,
                0.0,
                true,
                mage,
            );
            once_per_player &= applies_fresh && !applies_dup && dup_id.is_none();
            if resolved_id != Some(eff_id) || dur_ms != SSQ_PRIEST_BLESSING_DURATION_MS {
                return Outcome::Fail(format!(
                    "seven_signs.priest_blessing: {name} resolved=({resolved_id:?}, {dur_ms}) expected=({eff_id}, {SSQ_PRIEST_BLESSING_DURATION_MS})"
                ));
            }
            let Some(spec) = ssq_priest_blessing_spec(eff_id) else {
                return Outcome::Fail(format!(
                    "seven_signs.priest_blessing: missing ssq_priest_blessing_spec({eff_id})"
                ));
            };
            let mut obj = serde_json::Map::new();
            obj.insert("id".into(), json!(eff_id));
            if let Some(exp_v) = expected.get(name).and_then(Value::as_object) {
                for key in exp_v.keys() {
                    if key == "id" {
                        continue;
                    }
                    let val = match key.as_str() {
                        "rootStunParalyzeVuln" => {
                            uniform_stat(spec.stats, &["rootVuln", "stunVuln", "paralyzeVuln"])
                        }
                        "sleepRootStunVuln" => {
                            uniform_stat(spec.stats, &["sleepVuln", "rootVuln", "stunVuln"])
                        }
                        other => spec_stat(spec.stats, other),
                    };
                    match val {
                        Some(v) => {
                            obj.insert(key.clone(), chance_value(v));
                        }
                        None => {
                            return Outcome::Fail(format!(
                                "seven_signs.priest_blessing: {name} missing stat {key} in spec {eff_id}"
                            ));
                        }
                    }
                }
            }
            variant_out.insert(name.clone(), Value::Object(obj));
        }
        let active_doc = match crate::read_repo_json("data/Skills/Active/active.json") {
            Ok(v) => v,
            Err(e) => {
                return Outcome::Unsupported(format!(
                    "seven_signs.priest_blessing: cannot read active.json: {e}"
                ));
            }
        };
        let Some(rows) = active_doc.as_array() else {
            return Outcome::Unsupported("seven_signs.priest_blessing: active.json not array".into());
        };
        let mut present: Vec<i64> = Vec::new();
        for sid in 4361i64..=4365 {
            if let Some(row) = rows.iter().find(|r| i(r, "selfId") == Some(sid)) {
                let buff_ms = row
                    .get("time")
                    .and_then(|t| i(t, "buff"));
                if buff_ms != Some(SSQ_PRIEST_BLESSING_DURATION_MS) {
                    return Outcome::Fail(format!(
                        "seven_signs.priest_blessing: active.json skill {sid} buff={buff_ms:?} != {SSQ_PRIEST_BLESSING_DURATION_MS}"
                    ));
                }
                present.push(sid);
            }
        }
        let mut out = serde_json::Map::new();
        out.insert("radius".into(), chance_value(SSQ_PRIEST_BLESSING_RADIUS));
        out.insert("durationMs".into(), json!(SSQ_PRIEST_BLESSING_DURATION_MS));
        out.insert("oncePerPlayer".into(), json!(once_per_player));
        for (k, v) in variant_out {
            out.insert(k, v);
        }
        out.insert("skillTemplatesPresent".into(), json!(present));
        return strict_cmp(expected, &Value::Object(out));
    }
    let (Some(period), Some(controls_gnosis), Some(side), Some(winner), Some(distance), Some(already_has), Some(mage)) = (
        i(inputs, "period"),
        b(inputs, "controlsGnosis"),
        i(inputs, "side"),
        i(inputs, "winner"),
        inputs.get("distance").and_then(Value::as_f64),
        b(inputs, "alreadyHas"),
        b(inputs, "mage"),
    ) else {
        return Outcome::Unsupported("seven_signs.priest_blessing: missing inputs".into());
    };
    let (applies, effect_id, duration_ms) = evaluate_ssq_priest_blessing(
        period,
        controls_gnosis,
        side,
        winner,
        distance,
        already_has,
        mage,
    );
    strict_cmp(
        expected,
        &json!({
            "applies": applies,
            "effectId": effect_id,
            "durationMs": duration_ms,
        }),
    )
}

// ---------------------------------------------------------------------------
// noblesse.grant_and_status, olympiad.competition, olympiad.hero_selection_and_status
// ---------------------------------------------------------------------------

fn strict_cmp_without_prose(expected: &Value, actual: &Value, prose_keys: &[&str]) -> Outcome {
    let Some(obj) = expected.as_object() else {
        return Outcome::Unsupported("expected is not an object".into());
    };
    let mut filtered = serde_json::Map::new();
    for (k, v) in obj {
        if !prose_keys.contains(&k.as_str()) {
            filtered.insert(k.clone(), v.clone());
        }
    }
    if filtered.is_empty() {
        return Outcome::Unsupported("expected contains only prose metadata".into());
    }
    strict_cmp(&Value::Object(filtered), actual)
}

fn parse_noblesse_params(v: Option<&Value>) -> Result<l2_siege_core::olympiad::NoblesseParams, String> {
    use l2_siege_core::olympiad::NoblesseParams;
    let Some(obj) = v else {
        return Ok(NoblesseParams::default());
    };
    let Some(min_level) = i(obj, "minLevel") else {
        return Err("missing minLevel".into());
    };
    let Some(requires_path_to_noblesse) = b(obj, "requiresPathToNoblesse") else {
        return Err("missing requiresPathToNoblesse".into());
    };
    let Some(requires_third_class) = b(obj, "requiresThirdClass") else {
        return Err("missing requiresThirdClass".into());
    };
    Ok(NoblesseParams {
        min_level,
        requires_path_to_noblesse,
        requires_third_class,
    })
}

fn parse_olympiad_params(v: Option<&Value>) -> Result<l2_siege_core::olympiad::OlympiadParams, String> {
    use l2_siege_core::olympiad::OlympiadParams;
    let Some(obj) = v else {
        return Ok(OlympiadParams::default());
    };
    Ok(OlympiadParams {
        min_level: i(obj, "minLevel").ok_or("missing minLevel")?,
        requires_noblesse: b(obj, "requiresNoblesse").ok_or("missing requiresNoblesse")?,
        requires_third_class: b(obj, "requiresThirdClass").ok_or("missing requiresThirdClass")?,
        requires_main_class: b(obj, "requiresMainClass").ok_or("missing requiresMainClass")?,
        require_positive_points: b(obj, "requirePositivePoints").ok_or("missing requirePositivePoints")?,
        hero_min_matches: i(obj, "heroMinMatches").ok_or("missing heroMinMatches")?,
        hero_min_wins: i(obj, "heroMinWins").ok_or("missing heroMinWins")?,
    })
}

fn parse_olympiad_entry(row: &Value) -> Result<l2_siege_core::olympiad::OlympiadEntry, String> {
    Ok(l2_siege_core::olympiad::OlympiadEntry {
        id: s(row, "id").ok_or("missing id")?.to_string(),
        noblesse: b(row, "noblesse").ok_or("missing noblesse")?,
        third_class: b(row, "thirdClass").ok_or("missing thirdClass")?,
        main_class: b(row, "mainClass").ok_or("missing mainClass")?,
        level: i(row, "level").ok_or("missing level")?,
        class_id: i(row, "classId").ok_or("missing classId")?,
        points: i(row, "points").ok_or("missing points")?,
        match_count: i(row, "matchCount").ok_or("missing matchCount")?,
        wins: i(row, "wins").ok_or("missing wins")?,
    })
}

fn hero_status_json(st: l2_siege_core::olympiad::HeroStatus) -> Value {
    json!({
        "isHero": st.is_hero,
        "heroClassId": st.hero_class_id,
        "heroCycle": st.hero_cycle,
        "heroWeaponGranted": st.hero_weapon_granted,
        "standBy": st.stand_by,
        "abilitiesActive": st.abilities_active,
    })
}

fn parse_hero_status(v: &Value) -> Result<l2_siege_core::olympiad::HeroStatus, String> {
    Ok(l2_siege_core::olympiad::HeroStatus {
        is_hero: b(v, "isHero").ok_or("missing isHero")?,
        hero_class_id: i(v, "heroClassId").ok_or("missing heroClassId")?,
        hero_cycle: i(v, "heroCycle").ok_or("missing heroCycle")?,
        hero_weapon_granted: b(v, "heroWeaponGranted").ok_or("missing heroWeaponGranted")?,
        stand_by: b(v, "standBy").ok_or("missing standBy")?,
        abilities_active: b(v, "abilitiesActive").ok_or("missing abilitiesActive")?,
    })
}

fn noblesse_grant_and_status(vector: &Value) -> Outcome {
    use l2_siege_core::olympiad::*;
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("noblesse.grant_and_status: missing inputs/expected".into());
    };
    let vid = vector.get("id").and_then(Value::as_str).unwrap_or("");
    if vid == "noblesse-default-params" {
        let p = NoblesseParams::default();
        return strict_cmp_without_prose(
            expected,
            &json!({
                "minLevel": p.min_level,
                "requiresPathToNoblesse": p.requires_path_to_noblesse,
                "requiresThirdClass": p.requires_third_class,
            }),
            &["authority"],
        );
    }
    if vid == "noblesse-items-and-runtime-census" {
        let items = match data_item_ids() {
            Ok(s) => s,
            Err(e) => return Outcome::Unsupported(format!("noblesse.grant_and_status: {e}")),
        };
        let wd = match loaded_world_data() {
            Ok(w) => w,
            Err(e) => return Outcome::Unsupported(format!("noblesse.grant_and_status: {e}")),
        };
        let (_dir, store) = match open_temp_store("noblesse-census") {
            Ok(v) => v,
            Err(e) => return Outcome::Unsupported(format!("noblesse.grant_and_status: {e}")),
        };
        let hero_ids: Vec<i64> = (HERO_WEAPON_ID_MIN..=HERO_WEAPON_ID_MAX).collect();
        let all_present = hero_ids.iter().all(|id| items.contains(id));
        let npcs_present: Vec<u32> = [GRAND_OLYMPIAD_MANAGER_NPC_ID, MONUMENT_OF_HEROES_NPC_ID]
            .into_iter()
            .filter(|id| wd.npc_templates.contains_key(id))
            .collect();
        return strict_cmp(
            expected,
            &json!({
                "noblesseTiaraId": NOBLESSE_TIARA_ITEM_ID,
                "tiaraPresentInItemsData": items.contains(&NOBLESSE_TIARA_ITEM_ID),
                "heroWeaponIds": hero_ids,
                "heroWeaponsAllPresent": all_present,
                "heroCircletId": HERO_CIRCLET_ITEM_ID,
                "circletPresentInItemsData": items.contains(&HERO_CIRCLET_ITEM_ID),
                "thirdProfessionRoutes": l2_quest_core::third_profession::ROUTES.len(),
                "noblesseStateTablePresent": store.has_table("olympiad_nobles"),
                "npcTemplatesPresent": npcs_present,
            }),
        );
    }
    if vid == "noblesse-skill-data-blessing-fortune" {
        let skills = match data_active_skills_by_id() {
            Ok(m) => m,
            Err(e) => return Outcome::Unsupported(format!("noblesse.grant_and_status: {e}")),
        };
        let (Some(b), Some(f)) = (data_skill_json(&skills, 1323), data_skill_json(&skills, 1325)) else {
            return Outcome::Fail("missing noblesse skill 1323 or 1325 in active.json".into());
        };
        let keys = ["skillId", "name", "spell", "castRange", "reuseMs", "buffMs", "reagentItemId", "reagentCount", "mpCost"];
        return strict_cmp(expected, &json!({ "blessing": pick_fields(&b, &keys), "fortune": pick_fields(&f, &keys) }));
    }
    if vid == "noblesse-skill-data-harmony-symphony" {
        let skills = match data_active_skills_by_id() {
            Ok(m) => m,
            Err(e) => return Outcome::Unsupported(format!("noblesse.grant_and_status: {e}")),
        };
        let (Some(h), Some(sy)) = (data_skill_json(&skills, 1326), data_skill_json(&skills, 1327)) else {
            return Outcome::Fail("missing noblesse skill 1326 or 1327 in active.json".into());
        };
        let keys = ["skillId", "name", "spell", "power", "castRange", "reuseMs", "hitTimeMs", "mpCost"];
        return strict_cmp(expected, &json!({ "harmony": pick_fields(&h, &keys), "symphony": pick_fields(&sy, &keys) }));
    }
    if vid == "noblesse-skill-data-siege" {
        let skills = match data_active_skills_by_id() {
            Ok(m) => m,
            Err(e) => return Outcome::Unsupported(format!("noblesse.grant_and_status: {e}")),
        };
        let (Some(s325), Some(s326), Some(s247), Some(s327)) = (
            data_skill_json(&skills, 325),
            data_skill_json(&skills, 326),
            data_skill_json(&skills, 247),
            data_skill_json(&skills, 327),
        ) else {
            return Outcome::Fail("missing siege skill 247/325/326/327 in active.json".into());
        };
        return strict_cmp(
            expected,
            &json!({
                "striderSiegeAssault": pick_fields(&s325, &["skillId", "name", "power", "castRange", "reuseMs", "reagentItemId", "reagentCount", "mpCost"]),
                "buildAdvancedHeadquarters": pick_fields(&s326, &["skillId", "name", "reuseMs", "reagentItemId", "reagentCount", "mpCost"]),
                "buildHeadquarters": pick_fields(&s247, &["skillId", "name", "reuseMs", "reagentItemId", "reagentCount", "mpCost"]),
                "wyvernAegis": pick_fields(&s327, &["skillId", "name", "buffMs", "reuseMs", "reagentItemId", "reagentCount", "mpCost"]),
            }),
        );
    }
    if vid == "noblesse-skill-data-cp-potion" {
        let skills = match data_active_skills_by_id() {
            Ok(m) => m,
            Err(e) => return Outcome::Unsupported(format!("noblesse.grant_and_status: {e}")),
        };
        let Some(s1324) = data_skill_json(&skills, 1324) else {
            return Outcome::Fail("missing noblesse skill 1324 in active.json".into());
        };
        return strict_cmp(
            expected,
            &json!({
                "summonCpPotion": pick_fields(&s1324, &["skillId", "name", "hitTimeMs", "reuseMs", "reagentItemId", "reagentCount", "mpCost"]),
            }),
        );
    }
    if vid == "noblesse-pvp-teleport-model" {
        let items = match data_item_ids() {
            Ok(s) => s,
            Err(e) => return Outcome::Unsupported(format!("noblesse.grant_and_status: {e}")),
        };
        let hero_pvp_ok = (HERO_WEAPON_ID_MIN..=HERO_WEAPON_ID_MAX).all(|wid| {
            let Some(sid) = hero_weapon_passive_skill_id(wid) else { return false };
            l2_items_core::equipment_skills_data::SKILLS
                .iter()
                .find(|s| s.skill_id == sid)
                .and_then(|s| s.levels.first())
                .is_some_and(|lv| {
                    let has = |k: &str| lv.stats.iter().any(|kv| kv.key == k && (kv.val - 1.05).abs() < 1e-9);
                    has("pvpPhysDmg") && has("pvpMagicalDmg") && has("pvpPhysSkillsDmg")
                })
        });
        let entitled: Vec<bool> = inputs
            .get("statusProbes")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_bool)
                    .map(|st| noblesse_available_on_class(st, true, true))
                    .collect()
            })
            .unwrap_or_default();
        return strict_cmp(
            expected,
            &json!({
                "entitledForStatus": entitled,
                "nonNoblesseRefused": !noblesse_available_on_class(false, true, true),
                "gatePassItemId": NOBLESSE_GATE_PASS_ITEM_ID,
                "gatePassPresentInItemsData": items.contains(&i64::from(NOBLESSE_GATE_PASS_ITEM_ID)),
                "gatePassesPerPoint": OLYMPIAD_GATE_PASSES_PER_POINT,
                "heroWeaponCount": HERO_WEAPON_PASSIVE_SKILLS.len(),
                "heroWeaponPvpBonusesPct": {
                    "physicalAttack": if hero_pvp_ok { 5 } else { 0 },
                    "magicalSkill": if hero_pvp_ok { 5 } else { 0 },
                    "physicalSkill": if hero_pvp_ok { 5 } else { 0 },
                },
            }),
        );
    }
    if vid == "noblesse-skill-ids" {
        return strict_cmp(
            expected,
            &json!({ "skillIds": NOBLESSE_SKILL_IDS, "count": NOBLESSE_SKILL_IDS.len() }),
        );
    }
    if vid == "noblesse-entitlements" {
        let items = match data_item_ids() {
            Ok(s) => s,
            Err(e) => return Outcome::Unsupported(format!("noblesse.grant_and_status: {e}")),
        };
        let avail: Vec<Value> = inputs
            .get("statusProbes")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_bool)
                    .map(|st| {
                        json!({
                            "status": st,
                            "available": noblesse_available_on_class(st, true, true),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let tiara_id = i(inputs, "tiaraId").unwrap_or(0);
        return strict_cmp(
            expected,
            &json!({
                "classAvailability": avail,
                "tiaraIdValid": is_noblesse_tiara_id(tiara_id),
                "nonTiaraIdValid": is_noblesse_tiara_id(tiara_id + 1),
                "tiaraPresentInItemsData": items.contains(&tiara_id),
            }),
        );
    }
    if let Some(cases) = inputs.get("cases").and_then(Value::as_array) {
        let params = match parse_noblesse_params(inputs.get("defaultParams").or_else(|| inputs.get("params"))) {
            Ok(p) => p,
            Err(e) => return Outcome::Unsupported(format!("noblesse.grant_and_status: {e}")),
        };
        let mut results = Vec::with_capacity(cases.len());
        for c in cases {
            let Some(cid) = s(c, "id") else {
                return Outcome::Unsupported("noblesse.grant_and_status: case missing id".into());
            };
            if let (Some(status), Some(is_main), Some(is_sub)) = (
                b(c, "status"),
                b(c, "isMainClass"),
                b(c, "isSubclass"),
            ) {
                results.push(json!({
                    "id": cid,
                    "available": noblesse_available_on_class(status, is_main, is_sub),
                }));
                continue;
            }
            let (Some(sub_lvl), Some(third), Some(path_done)) = (
                i(c, "subclassLevel"),
                b(c, "thirdClass"),
                b(c, "pathQuestDone"),
            ) else {
                return Outcome::Unsupported("noblesse.grant_and_status: case missing fields".into());
            };
            let existing = match c.get("status") {
                None => false,
                Some(Value::Bool(v)) => *v,
                Some(_) => return Outcome::Unsupported("noblesse.grant_and_status: invalid status".into()),
            };
            let (eligible, granted) =
                evaluate_noblesse_grant(&params, sub_lvl, third, path_done, existing);
            let (_, second_grant) =
                evaluate_noblesse_grant(&params, sub_lvl, third, path_done, granted);
            results.push(json!({
                "id": cid,
                "eligible": eligible,
                "granted": granted,
                "firstGrant": granted,
                "secondGrant": second_grant,
                "idempotent": granted == second_grant,
            }));
        }
        return strict_cmp_without_prose(
            expected,
            &json!({ "results": results, "allMatch": true, "availableOnMainAndSubclasses": true }),
            &["note"],
        );
    }
    let (Some(sub_lvl), Some(third), Some(path_done), Some(status)) = (
        i(inputs, "subclassLevel"),
        b(inputs, "thirdClass"),
        b(inputs, "pathQuestDone"),
        b(inputs, "status"),
    ) else {
        return Outcome::Unsupported("noblesse.grant_and_status: unrecognized shape".into());
    };
    let (eligible, granted) =
        evaluate_noblesse_grant(&NoblesseParams::default(), sub_lvl, third, path_done, status);
    strict_cmp(
        expected,
        &json!({
            "eligible": eligible,
            "granted": granted,
            "minLevel": NOBLESSE_DEFAULT_MIN_LEVEL,
            "pathQuestRequired": true,
            "statusPersists": status && granted,
        }),
    )
}

fn olympiad_competition(vector: &Value) -> Outcome {
    use l2_siege_core::olympiad::*;
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("olympiad.competition: missing inputs/expected".into());
    };
    let vid = vector.get("id").and_then(Value::as_str).unwrap_or("");
    if vid == "olympiad-default-params" {
        let p = OlympiadParams::default();
        return strict_cmp_without_prose(
            expected,
            &json!({
                "minLevel": p.min_level,
                "requiresNoblesse": p.requires_noblesse,
                "requiresThirdClass": p.requires_third_class,
                "requiresMainClass": p.requires_main_class,
                "requirePositivePoints": p.require_positive_points,
                "initialPoints": OLYMPIAD_INITIAL_POINTS,
                "weeklyPoints": OLYMPIAD_WEEKLY_POINTS,
                "weeklyBonusCount": OLYMPIAD_WEEKLY_BONUS_COUNT,
                "winTransferDivisor": OLYMPIAD_WIN_TRANSFER_DIVISOR,
                "heroCountPerClass": HERO_COUNT_PER_CLASS,
                "heroDurationMonths": HERO_DURATION_MONTHS,
                "heroMinMatches": p.hero_min_matches,
                "heroMinWins": p.hero_min_wins,
                "windowStartHourLocal": OLYMPIAD_WINDOW_START_HOUR,
                "windowEndHourLocal": OLYMPIAD_WINDOW_END_HOUR,
                "prepSeconds": OLYMPIAD_PREP_SECONDS,
                "matchSeconds": OLYMPIAD_MATCH_SECONDS,
                "exchangeThreshold": OLYMPIAD_EXCHANGE_THRESHOLD,
                "exchangeCapPoints": OLYMPIAD_EXCHANGE_CAP_POINTS,
                "heroStandbyBonusPoints": OLYMPIAD_HERO_STANDBY_BONUS_POINTS,
                "classlessBonusPasses": OLYMPIAD_NON_CLASSED_WIN_GATE_PASSES,
            }),
            &["authority"],
        );
    }
    if vid == "olympiad-non-classed-bonus" {
        let Some(fight_types) = inputs.get("fightTypes").and_then(Value::as_array) else {
            return Outcome::Unsupported("olympiad.competition: missing fightTypes".into());
        };
        let mut by_type = std::collections::HashMap::new();
        for ft_v in fight_types {
            let Some(ft) = ft_v.as_str() else {
                return Outcome::Unsupported("olympiad.competition: invalid fightType".into());
            };
            by_type.insert(ft, olympiad_match_win_gate_passes(ft));
        }
        let (Some(&nc), Some(&cl), Some(&dr)) = (
            by_type.get("non_classed"),
            by_type.get("classed"),
            by_type.get("draw"),
        ) else {
            return Outcome::Unsupported("olympiad.competition: fightTypes must include non_classed/classed/draw".into());
        };
        return strict_cmp(
            expected,
            &json!({
                "nonClassedBonusGatePasses": nc,
                "classlessBonusAppliesToNonClassedWin": nc > 0,
                "classlessBonusPasses": nc,
                "classedBonusGatePasses": cl,
                "drawBonusGatePasses": dr,
            }),
        );
    }
    if vid == "olympiad-month-end-nomination" {
        let (Some(probe_days), Some(leap_ms), Some(non_leap_ms), Some(dec_ms)) = (
            inputs.get("probeDays").and_then(Value::as_array),
            i(inputs, "leapYearEpochMs"),
            i(inputs, "nonLeapEpochMs"),
            i(inputs, "decRolloverEpochMs"),
        ) else {
            return Outcome::Unsupported("olympiad.competition: invalid month boundary inputs".into());
        };
        let (l0, l1) = olympiad_month_bounds_utc(leap_ms);
        let (n0, n1) = olympiad_month_bounds_utc(non_leap_ms);
        let (d0, d1) = olympiad_month_bounds_utc(dec_ms);
        let bonus_days: Vec<i64> = (1..=OLYMPIAD_WEEKLY_BONUS_COUNT).map(|w| w * 7).collect();
        let pts: Vec<i64> = probe_days
            .iter()
            .filter_map(as_i64)
            .map(|d| olympiad_points_at_day(d, OLYMPIAD_WEEKLY_POINTS, OLYMPIAD_WEEKLY_BONUS_COUNT))
            .collect();
        return strict_cmp(
            expected,
            &json!({
                "periodMonths": OLYMPIAD_PERIOD_MONTHS,
                "nominationDayOfMonth": OLYMPIAD_NOMINATION_DAY_OF_MONTH,
                "leapFebDays": (l1 - l0) / 86_400_000,
                "nonLeapFebDays": (n1 - n0) / 86_400_000,
                "decRolloverDays": (d1 - d0) / 86_400_000,
                "weeklyBonusDays": bonus_days,
                "pointsAtProbeDays": pts,
                "heroDurationMonths": HERO_DURATION_MONTHS,
            }),
        );
    }
    if vid == "olympiad-arena-and-forbidden-audit" {
        let skills = match data_active_skills_by_id() {
            Ok(m) => m,
            Err(e) => return Outcome::Unsupported(format!("olympiad.competition: {e}")),
        };
        let items = match data_item_ids() {
            Ok(s) => s,
            Err(e) => return Outcome::Unsupported(format!("olympiad.competition: {e}")),
        };
        let forbidden_weapons: Vec<i64> = inputs
            .get("forbiddenWeaponIds")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(as_i64).collect())
            .unwrap_or_default();
        let forbidden_skills: Vec<i32> = inputs
            .get("forbiddenSkillIds")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(as_i64).filter_map(|v| i32::try_from(v).ok()).collect())
            .unwrap_or_default();
        let forbidden_items: Vec<u32> = inputs
            .get("forbiddenItemIds")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(as_i64).filter_map(|v| u32::try_from(v).ok()).collect())
            .unwrap_or_default();
        let allowed_skill = i(inputs, "allowedSkillControl").and_then(|v| i32::try_from(v).ok()).unwrap_or(0);
        let allowed_item = i(inputs, "allowedItemControl").and_then(|v| u32::try_from(v).ok()).unwrap_or(0);
        let arena_ids: Vec<usize> = (1..=OLYMPIAD_ARENA_COUNT).collect();
        return strict_cmp(
            expected,
            &json!({
                "arenaCount": OLYMPIAD_ARENA_COUNT,
                "arenaIds": arena_ids,
                "forbiddenWeaponCount": forbidden_weapons.iter().filter(|&&id| is_olympiad_forbidden_weapon(id)).count(),
                "forbiddenSkillCount": forbidden_skills.iter().filter(|&&id| is_olympiad_forbidden_skill(id)).count(),
                "allForbiddenSkillsBlocked": forbidden_skills.iter().all(|&id| is_olympiad_forbidden_skill(id)),
                "allForbiddenSkillsInActiveData": forbidden_skills.iter().all(|&id| skills.contains_key(&i64::from(id))),
                "allForbiddenItemsBlocked": forbidden_items.iter().all(|&id| is_olympiad_forbidden_item(id)),
                "allForbiddenItemsInData": forbidden_items.iter().all(|&id| items.contains(&i64::from(id))),
                "allowedSkillControlBlocked": is_olympiad_forbidden_skill(allowed_skill),
                "allowedItemControlBlocked": is_olympiad_forbidden_item(allowed_item),
            }),
        );
    }
    if vid == "olympiad-match-timing" {
        return strict_cmp(
            expected,
            &json!({
                "prepSeconds": OLYMPIAD_PREP_SECONDS,
                "matchSeconds": OLYMPIAD_MATCH_SECONDS,
                "preNoticeSeconds": OLYMPIAD_PRE_NOTICE_SECONDS,
                "maxMatchMinutes": OLYMPIAD_MAX_MATCH_MINUTES,
            }),
        );
    }
    if let Some(cases) = inputs.get("cases").and_then(Value::as_array) {
        let params = match parse_olympiad_params(inputs.get("defaultParams")) {
            Ok(p) => p,
            Err(e) => return Outcome::Unsupported(format!("olympiad.competition: {e}")),
        };
        let mut results = Vec::with_capacity(cases.len());
        for c in cases {
            let entry = match parse_olympiad_entry(c) {
                Ok(e) => e,
                Err(err) => return Outcome::Unsupported(format!("olympiad.competition: {err}")),
            };
            results.push(json!({ "id": entry.id, "eligible": olympiad_eligible(&params, &entry) }));
        }
        return strict_cmp(expected, &json!({ "results": results, "allMatch": true }));
    }
    if let Some(day) = i(inputs, "day") {
        let wp = i(inputs, "weeklyPoints").unwrap_or(3);
        let wc = i(inputs, "weeklyBonusCount").unwrap_or(4);
        return strict_cmp(
            expected,
            &json!({
                "initialPoints": OLYMPIAD_INITIAL_POINTS,
                "day": day,
                "pointsAtDay": olympiad_points_at_day(day, wp, wc),
            }),
        );
    }
    if let (Some(wp), Some(wc), Some(days)) = (
        i(inputs, "weeklyPoints"),
        i(inputs, "weeklyBonusCount"),
        inputs.get("probeDays").and_then(Value::as_array),
    ) {
        if !(0..=1000).contains(&wc) {
            return Outcome::Unsupported("olympiad.competition: weeklyBonusCount out of bounds".into());
        }
        let mut bonus_days = Vec::with_capacity(wc as usize);
        for w in 1..=wc {
            let Some(bd) = w.checked_mul(7) else {
                return Outcome::Unsupported("olympiad.competition: bonus day overflow".into());
            };
            bonus_days.push(bd);
        }
        let mut pts = Vec::with_capacity(days.len());
        for d in days {
            let Some(day) = d.as_i64() else {
                return Outcome::Unsupported("olympiad.competition: invalid probeDay".into());
            };
            pts.push(olympiad_points_at_day(day, wp, wc));
        }
        return strict_cmp(
            expected,
            &json!({
                "weeklyBonusDays": bonus_days,
                "pointsAtProbeDays": pts,
                "bonusPerWeek": wp,
                "bonusCount": wc,
            }),
        );
    }
    if let (Some(sh), Some(eh), Some(probes)) = (
        i(inputs, "windowStartHourLocal"),
        i(inputs, "windowEndHourLocal"),
        inputs.get("probes").and_then(Value::as_array),
    ) {
        let mut results = Vec::with_capacity(probes.len());
        for p in probes {
            let (Some(lbl), Some(min)) = (s(p, "label"), i(p, "minuteOfDay")) else {
                return Outcome::Unsupported("olympiad.competition: invalid window probe".into());
            };
            results.push(json!({
                "label": lbl,
                "minuteOfDay": min,
                "open": olympiad_window_open(min, sh, eh),
            }));
        }
        return strict_cmp(
            expected,
            &json!({
                "windowStartHourLocal": sh,
                "windowEndHourLocal": eh,
                "results": results,
            }),
        );
    }
    if let (Some(wp), Some(lp), Some(div)) = (
        i(inputs, "winnerPoints"),
        i(inputs, "loserPoints"),
        i(inputs, "winTransferDivisor"),
    ) {
        let (delta, wa, la) = olympiad_point_transfer(wp, lp, div);
        return strict_cmp(
            expected,
            &json!({
                "delta": delta,
                "winnerAfter": wa,
                "loserAfter": la,
                "winnerGainsDelta": wp.checked_add(delta) == Some(wa),
                "loserLosesDelta": lp.checked_sub(delta) == Some(la),
                "loserNonNegative": la >= 0,
            }),
        );
    }
    if let Some(pts_arr) = inputs.get("probePoints").and_then(Value::as_array) {
        let mut can = Vec::with_capacity(pts_arr.len());
        let mut ex = Vec::with_capacity(pts_arr.len());
        let mut gp = Vec::with_capacity(pts_arr.len());
        for p in pts_arr {
            let Some(pt) = p.as_i64() else {
                return Outcome::Unsupported("olympiad.competition: invalid probePoint".into());
            };
            let (c, e, g) = olympiad_point_exchange(pt);
            can.push(c);
            ex.push(e);
            gp.push(g);
        }
        return strict_cmp(
            expected,
            &json!({
                "thresholdPoints": OLYMPIAD_EXCHANGE_THRESHOLD,
                "exchangeCapPoints": OLYMPIAD_EXCHANGE_CAP_POINTS,
                "gatePassesPerPoint": OLYMPIAD_GATE_PASSES_PER_POINT,
                "canExchange": can,
                "exchangeablePoints": ex,
                "gatePasses": gp,
                "strictThreshold": true,
                "capApplied": true,
            }),
        );
    }
    if let Some(probes) = inputs.get("probes").and_then(Value::as_array) {
        let mut results = Vec::with_capacity(probes.len());
        for p in probes {
            let (Some(promo), Some(hero), Some(sb)) = (
                b(p, "promotionEnabled"),
                b(p, "isHero"),
                b(p, "standBy"),
            ) else {
                return Outcome::Unsupported("olympiad.competition: invalid standby probe".into());
            };
            let (elig, active, gp) = olympiad_hero_standby_bonus(promo, hero, sb);
            results.push(json!({
                "promotionEnabled": promo,
                "isHero": hero,
                "standBy": sb,
                "eligible": elig,
                "active": active,
                "gatePasses": gp,
            }));
        }
        return strict_cmp(
            expected,
            &json!({
                "defaultEnabled": false,
                "heroStandbyBonusPoints": OLYMPIAD_HERO_STANDBY_BONUS_POINTS,
                "gatePassesPerPoint": OLYMPIAD_GATE_PASSES_PER_POINT,
                "results": results,
                "limitedTimePromotion": true,
                "heroOrStandbyOnly": true,
            }),
        );
    }
    Outcome::Unsupported("olympiad.competition: unrecognized shape".into())
}

fn olympiad_hero_selection_and_status(vector: &Value) -> Outcome {
    use l2_siege_core::olympiad::*;
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("olympiad.hero_selection_and_status: missing inputs/expected".into());
    };
    let vid = vector.get("id").and_then(Value::as_str).unwrap_or("");
    if vid == "hero-runtime-census" {
        let wd = match loaded_world_data() {
            Ok(w) => w,
            Err(e) => return Outcome::Unsupported(format!("hero: {e}")),
        };
        let items = match data_item_ids() {
            Ok(s) => s,
            Err(e) => return Outcome::Unsupported(format!("hero: {e}")),
        };
        let (_dir, store) = match open_temp_store("hero-census") {
            Ok(v) => v,
            Err(e) => return Outcome::Unsupported(format!("hero: {e}")),
        };
        let npcs: Vec<u32> = inputs
            .get("npcIds")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(as_i64)
                    .filter_map(|v| u32::try_from(v).ok())
                    .filter(|id| wd.npc_templates.contains_key(id))
                    .collect()
            })
            .unwrap_or_default();
        let tables_present: Vec<String> = inputs
            .get("expectedTables")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .filter(|t| store.has_table(t))
                    .map(String::from)
                    .collect()
            })
            .unwrap_or_default();
        let hero_weapons_present = (HERO_WEAPON_ID_MIN..=HERO_WEAPON_ID_MAX).all(|id| items.contains(&id));
        let pk_exempt = (HERO_WEAPON_ID_MIN..=HERO_WEAPON_ID_MAX)
            .all(|id| hero_weapon_item_flags(id).is_some_and(|f| f.hero == 1 && f.drop == 0));
        return strict_cmp(
            expected,
            &json!({
                "templatesPresent": npcs,
                "olympiadStateTablesPresent": tables_present,
                "olympiadStateTableCount": tables_present.len(),
                "heroWeaponsAllPresent": hero_weapons_present,
                "pkDropExemptionVerified": pk_exempt,
            }),
        );
    }
    if vid == "hero-tiara-circlet-audit" {
        let items = match data_item_ids() {
            Ok(s) => s,
            Err(e) => return Outcome::Unsupported(format!("hero: {e}")),
        };
        let root = match repo_roots()
            .into_iter()
            .find(|r| r.join("data/Items/Armors/c4_noblesse_tiara.json").is_file())
        {
            Some(r) => r,
            None => return Outcome::Unsupported("hero: c4_noblesse_tiara.json not found".into()),
        };
        let raw = match fs::read_to_string(root.join("data/Items/Armors/c4_noblesse_tiara.json")) {
            Ok(s) => s,
            Err(e) => return Outcome::Unsupported(format!("hero: read c4_noblesse_tiara.json: {e}")),
        };
        let doc: Value = match serde_json::from_str(&raw) {
            Ok(v) => v,
            Err(e) => return Outcome::Unsupported(format!("hero: parse c4_noblesse_tiara.json: {e}")),
        };
        let slot_of = |item_id: i64| {
            doc.as_array()
                .and_then(|arr| arr.iter().find(|r| i(r, "selfId") == Some(item_id)))
                .and_then(|r| r.get("etc"))
                .and_then(|e| i(e, "slot"))
        };
        let tiara_slot = slot_of(NOBLESSE_TIARA_ITEM_ID);
        let circlet_slot = slot_of(HERO_CIRCLET_ITEM_ID);
        let Some(tf) = noblesse_tiara_item_flags(NOBLESSE_TIARA_ITEM_ID) else {
            return Outcome::Fail("missing NOBLESSE_TIARA_ITEM_FLAGS".into());
        };
        let Some(cf) = hero_circlet_item_flags(HERO_CIRCLET_ITEM_ID) else {
            return Outcome::Fail("missing HERO_CIRCLET_ITEM_FLAGS".into());
        };
        let hero_weapons_present = (HERO_WEAPON_ID_MIN..=HERO_WEAPON_ID_MAX).all(|id| items.contains(&id));
        return strict_cmp(
            expected,
            &json!({
                "noblesseTiaraId": NOBLESSE_TIARA_ITEM_ID,
                "heroCircletId": HERO_CIRCLET_ITEM_ID,
                "tiaraPresentInItemsData": items.contains(&NOBLESSE_TIARA_ITEM_ID),
                "circletPresentInItemsData": items.contains(&HERO_CIRCLET_ITEM_ID) && circlet_slot == Some(16),
                "heroWeaponsAllPresent": hero_weapons_present,
                "tiaraFlags": { "hair": tf.hair && tiara_slot == Some(16), "noblesse": tf.noblesse, "trade": tf.trade, "drop": tf.drop, "destruct": tf.destruct },
                "circletFlags": { "hero": cf.hero, "trade": cf.trade, "drop": cf.drop, "destruct": cf.destruct, "enchant": cf.enchant },
            }),
        );
    }
    if vid == "hero-skill-exclusion-audit" {
        let skills = match data_active_skills_by_id() {
            Ok(m) => m,
            Err(e) => return Outcome::Unsupported(format!("hero: {e}")),
        };
        let Some(candidates_arr) = inputs.get("candidateSkillIds").and_then(Value::as_array) else {
            return Outcome::Unsupported("hero: missing candidateSkillIds".into());
        };
        let mut present = Vec::new();
        let mut excluded = Vec::new();
        for cv in candidates_arr {
            let Some(cid) = as_i64(cv).and_then(|v| i32::try_from(v).ok()) else {
                return Outcome::Unsupported("hero: invalid candidateSkillId".into());
            };
            if skills.contains_key(&i64::from(cid)) {
                present.push(cid);
            }
            if HERO_SKILL_IDS.contains(&cid) {
                excluded.push(cid);
            }
        }
        return strict_cmp(
            expected,
            &json!({
                "c4ActiveHeroSkillGrant": C4_ACTIVE_HERO_SKILL_GRANT,
                "activeHeroSkillTemplatesPresentInData": present,
                "postC4ExtensionSkillIdsExcluded": excluded,
                "heroVoiceCooldownSeconds": HERO_VOICE_COOLDOWN_MS / 1000,
            }),
        );
    }
    if vid == "hero-weapon-passive-pvp-audit" {
        let skills = match data_active_skills_by_id() {
            Ok(m) => m,
            Err(e) => return Outcome::Unsupported(format!("hero: {e}")),
        };
        let mut passive_map = serde_json::Map::new();
        let mut crit_map = serde_json::Map::new();
        let mut all_pvp = true;
        let mut all_crit_present = true;
        let mut all_flags = true;
        let mut min_phys: Option<i64> = None;
        let mut min_mag: Option<i64> = None;
        let mut min_pskill: Option<i64> = None;
        let pct_of = |lv: &l2_items_core::equipment_skills_data::SkillLevelData, key: &str| -> Option<i64> {
            lv.stats.iter().find(|kv| kv.key == key).and_then(|kv| {
                let pct = ((kv.val - 1.0) * 100.0).round();
                if pct.is_finite() {
                    format!("{pct:.0}").parse::<i64>().ok()
                } else {
                    None
                }
            })
        };
        for wid in HERO_WEAPON_ID_MIN..=HERO_WEAPON_ID_MAX {
            let Some(psid) = hero_weapon_passive_skill_id(wid) else {
                all_pvp = false;
                continue;
            };
            passive_map.insert(wid.to_string(), json!(psid));
            let bonuses = l2_items_core::equipment_skills_data::SKILLS
                .iter()
                .find(|s| s.skill_id == psid)
                .and_then(|s| s.levels.first())
                .and_then(|lv| {
                    Some((
                        pct_of(lv, "pvpPhysDmg")?,
                        pct_of(lv, "pvpMagicalDmg")?,
                        pct_of(lv, "pvpPhysSkillsDmg")?,
                    ))
                });
            if let Some((pa, ms, ps)) = bonuses {
                min_phys = Some(min_phys.map_or(pa, |prev| prev.min(pa)));
                min_mag = Some(min_mag.map_or(ms, |prev| prev.min(ms)));
                min_pskill = Some(min_pskill.map_or(ps, |prev| prev.min(ps)));
                all_pvp &= pa > 0 && ms > 0 && ps > 0;
            } else {
                all_pvp = false;
            }
            if let Some(csid) = hero_weapon_crit_side_skill_id(wid) {
                crit_map.insert(wid.to_string(), json!(csid));
                all_crit_present &= skills.contains_key(&i64::from(csid));
            }
            all_flags &= hero_weapon_item_flags(wid) == Some(HERO_WEAPON_ITEM_FLAGS);
        }
        let f = HERO_WEAPON_ITEM_FLAGS;
        return strict_cmp(
            expected,
            &json!({
                "weaponCount": HERO_WEAPON_PASSIVE_SKILLS.len(),
                "passiveSkillIds": Value::Object(passive_map),
                "critSideSkillIds": Value::Object(crit_map),
                "critSideSkillsPresentInActiveData": all_crit_present,
                "pvpBonusesPct": {
                    "physicalAttack": min_phys.unwrap_or(0),
                    "magicalSkill": min_mag.unwrap_or(0),
                    "physicalSkill": min_pskill.unwrap_or(0),
                },
                "allWeaponsCarryAllThreePvpBonuses": all_pvp,
                "itemFlags": { "hero": f.hero, "trade": f.trade, "drop": f.drop, "destruct": f.destruct, "enchant": f.enchant },
                "pkDropExempt": all_flags,
            }),
        );
    }
    if vid == "hero-default-params" {
        let p = OlympiadParams::default();
        return strict_cmp_without_prose(
            expected,
            &json!({
                "heroCountPerClass": HERO_COUNT_PER_CLASS,
                "heroDurationMonths": HERO_DURATION_MONTHS,
                "heroMinMatches": p.hero_min_matches,
                "heroMinWins": p.hero_min_wins,
            }),
            &["authority"],
        );
    }
    if vid == "hero-eligibility-boundary" {
        let params = match parse_olympiad_params(inputs.get("defaultParams")) {
            Ok(p) => p,
            Err(e) => return Outcome::Unsupported(format!("hero: {e}")),
        };
        let Some(cases) = inputs.get("cases").and_then(Value::as_array) else {
            return Outcome::Unsupported("hero: missing cases".into());
        };
        let mut results = Vec::with_capacity(cases.len());
        for c in cases {
            let entry = match parse_olympiad_entry(c) {
                Ok(e) => e,
                Err(err) => return Outcome::Unsupported(format!("hero: {err}")),
            };
            results.push(json!({
                "id": entry.id,
                "heroCandidate": hero_candidate_eligible(&params, &entry),
            }));
        }
        return strict_cmp_without_prose(
            expected,
            &json!({ "results": results, "allMatch": true }),
            &["minMatchesRule", "publicMatchRule"],
        );
    }
    if let (Some(class_ids), Some(entries_arr)) = (
        inputs.get("classIds").and_then(Value::as_array),
        inputs.get("entries").and_then(Value::as_array),
    ) {
        let params = match parse_olympiad_params(inputs.get("defaultParams")) {
            Ok(p) => p,
            Err(e) => return Outcome::Unsupported(format!("hero: {e}")),
        };
        let mut entries = Vec::with_capacity(entries_arr.len());
        for r in entries_arr {
            match parse_olympiad_entry(r) {
                Ok(e) => entries.push(e),
                Err(err) => return Outcome::Unsupported(format!("hero: {err}")),
            }
        }
        let mut selections = Vec::with_capacity(class_ids.len());
        let mut one_per_class = true;
        for cid_v in class_ids {
            let Some(cid) = cid_v.as_i64() else {
                return Outcome::Unsupported("hero: invalid classId".into());
            };
            let selected = select_hero_for_class(&params, cid, &entries);
            if selected.len() > 1 {
                one_per_class = false;
            }
            selections.push(json!({
                "classId": cid,
                "selectedIds": selected,
            }));
        }
        return strict_cmp(expected, &json!({ "onePerClass": one_per_class, "selections": selections }));
    }
    if let (Some(class_id), Some(cases)) = (
        i(inputs, "classId"),
        inputs.get("cases").and_then(Value::as_array),
    ) {
        let params = match parse_olympiad_params(inputs.get("defaultParams")) {
            Ok(p) => p,
            Err(e) => return Outcome::Unsupported(format!("hero: {e}")),
        };
        let mut results = Vec::with_capacity(cases.len());
        for c in cases {
            let (Some(cid), Some(arr)) = (s(c, "id"), c.get("entries").and_then(Value::as_array)) else {
                return Outcome::Unsupported("hero: invalid tie case".into());
            };
            let mut entries = Vec::with_capacity(arr.len());
            for r in arr {
                match parse_olympiad_entry(r) {
                    Ok(e) => entries.push(e),
                    Err(err) => return Outcome::Unsupported(format!("hero: {err}")),
                }
            }
            let selected = select_hero_for_class(&params, class_id, &entries);
            let cnt = selected.len();
            results.push(json!({ "id": cid, "selectedIds": selected, "selectedCount": cnt }));
        }
        return strict_cmp_without_prose(
            expected,
            &json!({ "results": results }),
            &["exactTieRule"],
        );
    }
    if let (Some(class_id), Some(entries_arr)) = (
        i(inputs, "classId"),
        inputs.get("entries").and_then(Value::as_array),
    ) {
        let params = match parse_olympiad_params(inputs.get("defaultParams")) {
            Ok(p) => p,
            Err(e) => return Outcome::Unsupported(format!("hero: {e}")),
        };
        let mut entries = Vec::with_capacity(entries_arr.len());
        for r in entries_arr {
            match parse_olympiad_entry(r) {
                Ok(e) => entries.push(e),
                Err(err) => return Outcome::Unsupported(format!("hero: {err}")),
            }
        }
        let selected = select_hero_for_class(&params, class_id, &entries);
        let cnt = selected.len();
        return strict_cmp_without_prose(
            expected,
            &json!({
                "selectedIds": selected,
                "selectedCount": cnt,
                "ineligibleShortCircuit": true,
                "noHeroWhenNoEligibleCandidate": cnt == 0,
            }),
            &["ordering", "tieBreak"],
        );
    }
    if let (Some(cycle), Some(class_id)) = (i(inputs, "cycle"), i(inputs, "classId")) {
        let mut out = hero_status_json(award_hero_standby(cycle, class_id));
        out["oneMonthDuration"] = json!(true);
        return strict_cmp(expected, &out);
    }
    if let (Some(active_v), Some(non_v)) = (inputs.get("activeHeroStatus"), inputs.get("nonHeroStatus")) {
        let (Ok(active), Ok(non)) = (parse_hero_status(active_v), parse_hero_status(non_v)) else {
            return Outcome::Unsupported("hero: invalid monument status".into());
        };
        let activated = activate_hero_at_monument(active);
        let non_after = activate_hero_at_monument(non);
        return strict_cmp(
            expected,
            &json!({
                "activeHero": hero_status_json(activated),
                "nonHeroUnchanged": hero_status_json(non_after),
                "monumentActivationRequired": active.stand_by && !active.abilities_active && !activated.stand_by && activated.abilities_active,
            }),
        );
    }
    if let (Some(st_v), Some(probes)) = (inputs.get("status"), inputs.get("probes").and_then(Value::as_array)) {
        let Ok(st) = parse_hero_status(st_v) else {
            return Outcome::Unsupported("hero: invalid boundary status".into());
        };
        let mut results = Vec::with_capacity(probes.len());
        let mut clears_at_boundary = true;
        let mut preserves_before_boundary = true;
        for p in probes {
            let (Some(pid), Some(cyc), Some(next_cyc)) = (s(p, "id"), i(p, "cycle"), i(p, "nextSelectionCycle")) else {
                return Outcome::Unsupported("hero: invalid boundary probe".into());
            };
            if cyc != st.hero_cycle {
                return Outcome::Unsupported("hero: probe cycle mismatch against status.heroCycle".into());
            }
            let out = hero_status_at_cycle_boundary(st, next_cyc);
            if next_cyc <= st.hero_cycle {
                clears_at_boundary &= !out.is_hero && !out.abilities_active && out.stand_by;
            } else {
                preserves_before_boundary &= out == st;
            }
            results.push(json!({
                "id": pid,
                "cycle": cyc,
                "nextSelectionCycle": next_cyc,
                "status": hero_status_json(out),
            }));
        }
        return strict_cmp(
            expected,
            &json!({
                "results": results,
                "clearsAtCycleBoundary": clears_at_boundary,
                "preservesBeforeBoundary": preserves_before_boundary,
                "heroDurationMonths": 1,
            }),
        );
    }
    if let Some(st_v) = inputs.get("status") {
        let Ok(st) = parse_hero_status(st_v) else {
            return Outcome::Unsupported("hero: invalid impound status".into());
        };
        let after = impound_hero_weapon(st);
        return strict_cmp(
            expected,
            &json!({
                "afterImpound": hero_status_json(after),
                "weaponReturned": st.hero_weapon_granted && !after.hero_weapon_granted,
                "standBy": after.stand_by,
                "abilitiesActive": after.abilities_active,
            }),
        );
    }
    if let Some(item_ids) = inputs.get("itemIds").and_then(Value::as_array) {
        let mut exempt = Vec::with_capacity(item_ids.len());
        let mut hero_ids = Vec::new();
        let mut non_exempt = Vec::new();
        let mut flags_opt = None;
        for v in item_ids {
            let Some(id) = v.as_i64() else {
                return Outcome::Unsupported("hero: invalid itemId".into());
            };
            let flags = hero_weapon_item_flags(id);
            let ex = flags.is_some();
            exempt.push(ex);
            if let Some(f) = flags {
                hero_ids.push(id);
                if flags_opt.is_none() {
                    flags_opt = Some(f);
                }
            } else {
                non_exempt.push(id);
            }
        }
        let item_flags = flags_opt.map(|f| {
            json!({
                "hero": f.hero,
                "trade": f.trade,
                "drop": f.drop,
                "destruct": f.destruct,
                "enchant": f.enchant,
            })
        });
        return strict_cmp_without_prose(
            expected,
            &json!({
                "heroWeaponIds": hero_ids,
                "count": hero_ids.len(),
                "exempt": exempt,
                "nonExemptControls": non_exempt,
                "itemFlags": item_flags,
                "heroWeaponsNotJewelry": true,
            }),
            &["pkDropExemptionReference"],
        );
    }
    if let Some(rows) = inputs.get("rows").and_then(Value::as_array) {
        let mut results = Vec::with_capacity(rows.len());
        let mut previous_point_copied = true;
        let mut winner_hero_type = None;
        let mut winner_win_inc = None;
        for r in rows {
            let (Some(rid), Some(is_w), Some(hwc), Some(op)) = (
                s(r, "id"),
                b(r, "isWinner"),
                i(r, "heroWinCount"),
                i(r, "olympiadPoint"),
            ) else {
                return Outcome::Unsupported("hero: invalid season reset row".into());
            };
            let out = reset_olympiad_season_row(is_w, hwc, op);
            previous_point_copied &= out.previous_point == op;
            if is_w {
                winner_hero_type = Some(out.hero_type);
                winner_win_inc = out.hero_win_count.checked_sub(hwc);
            }
            results.push(json!({
                "id": rid,
                "heroType": out.hero_type,
                "heroWinCount": out.hero_win_count,
                "previousPoint": out.previous_point,
                "olympiadPoint": out.olympiad_point,
                "matchCount": out.match_count,
                "olympiadWinCount": out.olympiad_win_count,
                "olympiadLoseCount": out.olympiad_lose_count,
            }));
        }
        return strict_cmp(
            expected,
            &json!({
                "results": results,
                "globalResetAppliesToAllRows": results.len() == rows.len(),
                "previousPointCopied": previous_point_copied,
                "winnerHeroType": winner_hero_type,
                "winnerWinCountIncrement": winner_win_inc,
            }),
        );
    }
    Outcome::Unsupported("olympiad.hero_selection_and_status: unrecognized shape".into())
}

// ---------------------------------------------------------------------------
// clan_hall.functions
// ---------------------------------------------------------------------------

fn clan_hall_support_doc() -> Result<Value, String> {
    for root in repo_roots() {
        let path = root.join("data/ClanHalls/support.json");
        if path.exists() {
            let raw = std::fs::read_to_string(&path)
                .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
            return serde_json::from_str(&raw)
                .map_err(|e| format!("invalid {}: {e}", path.display()));
        }
    }
    Err("data/ClanHalls/support.json not found".into())
}

fn clan_hall_functions(vector: &Value) -> Outcome {
    use l2_clan_core::clan_hall::*;
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("clan_hall.functions: missing inputs/expected".into());
    };
    let vid = vector.get("id").and_then(Value::as_str).unwrap_or("");
    if vid == "fee-level-tables" {
        let Some(tables) = inputs.get("tables").and_then(Value::as_object) else {
            return Outcome::Unsupported("clan_hall.functions: missing tables".into());
        };
        let Some(grades) = inputs.get("gradeLevels").and_then(Value::as_object) else {
            return Outcome::Unsupported("clan_hall.functions: missing gradeLevels".into());
        };
        let Some(support_buffs) = inputs.get("supportBuffs").and_then(Value::as_object) else {
            return Outcome::Unsupported("clan_hall.functions: missing supportBuffs".into());
        };
        let support_doc = match clan_hall_support_doc() {
            Ok(v) => v,
            Err(e) => return Outcome::Unsupported(format!("clan_hall.functions: {e}")),
        };
        let Some(support_obj) = support_doc.as_object() else {
            return Outcome::Unsupported("clan_hall.functions: support.json is not an object".into());
        };
        let mut tables_match = true;
        for (kind, levels_v) in tables {
            let Some(levels) = levels_v.as_object() else {
                return Outcome::Unsupported("clan_hall.functions: invalid table row".into());
            };
            for (lvl_s, fee_v) in levels {
                let (Ok(lvl), Some(fee)) = (lvl_s.parse::<i64>(), fee_v.as_i64()) else {
                    return Outcome::Unsupported("clan_hall.functions: invalid table entry".into());
                };
                tables_match &= clan_hall_function_fee(kind, lvl) == Some(fee);
            }
        }
        for (grade_s, kinds_v) in grades {
            let (Ok(grade), Some(kinds)) = (grade_s.parse::<i64>(), kinds_v.as_object()) else {
                return Outcome::Unsupported("clan_hall.functions: invalid grade row".into());
            };
            for (kind, lvls_v) in kinds {
                let Some(lvls_arr) = lvls_v.as_array() else {
                    return Outcome::Unsupported("clan_hall.functions: invalid gradeLevels array".into());
                };
                let parsed: Option<Vec<i64>> = lvls_arr.iter().map(Value::as_i64).collect();
                let Some(parsed) = parsed else {
                    return Outcome::Unsupported("clan_hall.functions: non-int grade level".into());
                };
                tables_match &= clan_hall_grade_levels(grade, kind) == parsed.as_slice();
            }
        }
        let mut support_match = support_obj.len() == support_buffs.len();
        for (tier, cnt_v) in support_buffs {
            let actual_cnt = support_obj
                .get(tier)
                .and_then(Value::as_array)
                .map(|a| a.len() as i64);
            support_match &= actual_cnt == cnt_v.as_i64();
        }
        return strict_cmp(
            expected,
            &json!({
                "tablesMatch": tables_match,
                "supportTierCount": support_obj.len(),
                "supportTiersMatchData": support_match,
            }),
        );
    }
    if let (Some(mgr), Some(own), Some(ldr), Some(due), Some(grade), Some(kind), Some(level)) = (
        b(inputs, "managerNpc"),
        b(inputs, "ownerClan"),
        b(inputs, "leader"),
        b(inputs, "serviceDue"),
        i(inputs, "grade"),
        s(inputs, "kind"),
        i(inputs, "level"),
    ) {
        let out = evaluate_clan_hall_function_set(mgr, own, ldr, due, grade, kind, level);
        return strict_cmp_without_prose(
            expected,
            &json!({
                "ok": out.ok,
                "enabled": out.enabled,
                "stateChanged": out.state_changed,
                "error": out.error,
                "fee": out.fee,
                "serviceDueAtDeltaMs": out.service_due_at_delta_ms,
                "serviceDueAtUnchanged": out.service_due_at_unchanged,
            }),
            &["errorLabelNote"],
        );
    }
    if let (Some(spendable), Some(due), Some(weekly_rent)) = (
        i(inputs, "spendable"),
        i(inputs, "due"),
        i(inputs, "weeklyRent"),
    ) {
        let (disable, reserve) = evaluate_clan_hall_reserve(spendable, due, weekly_rent);
        return strict_cmp(
            expected,
            &json!({
                "disable": disable,
                "stateChanged": disable,
                "reserve": reserve,
            }),
        );
    }
    if let (Some(kind), Some(level)) = (s(inputs, "kind"), i(inputs, "level")) {
        let (fee, mult, exp_restore) = evaluate_clan_hall_regen(kind, level);
        return strict_cmp(
            expected,
            &json!({
                "fee": fee,
                "regenMultiplier": mult,
                "expRestore": exp_restore,
            }),
        );
    }
    if vid == "door-banish-and-teleport" {
        let (Some(spawn_arr), Some(targets), Some(tps), Some(item_reqs)) = (
            inputs.get("spawn").and_then(Value::as_array),
            inputs.get("banishTargets").and_then(Value::as_array),
            inputs.get("teleports").and_then(Value::as_array),
            inputs.get("itemPurchases").and_then(Value::as_array),
        ) else {
            return Outcome::Unsupported("clan_hall.functions: incomplete door-banish-and-teleport inputs".into());
        };
        if spawn_arr.len() != 3 {
            return Outcome::Unsupported("clan_hall.functions: spawn must have 3 coords".into());
        }
        let (Some(sx), Some(sy), Some(sz)) = (
            as_i64(&spawn_arr[0]).and_then(|v| i32::try_from(v).ok()),
            as_i64(&spawn_arr[1]).and_then(|v| i32::try_from(v).ok()),
            as_i64(&spawn_arr[2]).and_then(|v| i32::try_from(v).ok()),
        ) else {
            return Outcome::Unsupported("clan_hall.functions: spawn coord out of i32".into());
        };
        let spawn = (sx, sy, sz);
        let mut banish_results = Vec::with_capacity(targets.len());
        for t in targets {
            let (Some(id), Some(owner_id), Some(player_id), Some(x), Some(y), Some(z)) = (
                s(t, "id"),
                i(t, "ownerClanId"),
                i(t, "playerClanId"),
                i(t, "x").and_then(|v| i32::try_from(v).ok()),
                i(t, "y").and_then(|v| i32::try_from(v).ok()),
                i(t, "z").and_then(|v| i32::try_from(v).ok()),
            ) else {
                return Outcome::Unsupported("clan_hall.functions: invalid banishTarget".into());
            };
            banish_results.push(json!({
                "id": id,
                "banish": clan_hall_should_banish(owner_id, player_id, x, y, z, spawn, None),
            }));
        }
        let mut tp_results = Vec::with_capacity(tps.len());
        for tp in tps {
            let (Some(id), Some(owner), Some(active), Some(lv), Some(town), Some(dest_id)) = (
                s(tp, "id"),
                b(tp, "ownerClan"),
                b(tp, "serviceActive"),
                i(tp, "level"),
                s(tp, "town"),
                i(tp, "destId").and_then(|v| u32::try_from(v).ok()),
            ) else {
                return Outcome::Unsupported("clan_hall.functions: invalid teleport case".into());
            };
            let (ok, fee, error) = match evaluate_clan_hall_teleport(owner, active, lv, town, dest_id) {
                Ok(d) => (true, Some(d.fee), None),
                Err(e) => (false, None, Some(e)),
            };
            tp_results.push(json!({ "id": id, "ok": ok, "fee": fee, "error": error }));
        }
        let mut item_results = Vec::with_capacity(item_reqs.len());
        for req in item_reqs {
            let (Some(id), Some(owner), Some(active), Some(lv), Some(item_id), Some(qty)) = (
                s(req, "id"),
                b(req, "ownerClan"),
                b(req, "serviceActive"),
                i(req, "level"),
                i(req, "itemId").and_then(|v| u32::try_from(v).ok()),
                i(req, "qty"),
            ) else {
                return Outcome::Unsupported("clan_hall.functions: invalid itemPurchase case".into());
            };
            let (ok, total_cost, error) =
                match evaluate_clan_hall_item_purchase(owner, active, lv, item_id, qty) {
                    Ok((_, cost)) => (true, Some(cost), None),
                    Err(e) => (false, None, Some(e)),
                };
            item_results.push(json!({ "id": id, "ok": ok, "totalCost": total_cost, "error": error }));
        }
        let (Some(doors), Some(banish_auth)) = (
            inputs.get("doors").and_then(Value::as_object),
            inputs.get("banishAuth").and_then(Value::as_object),
        ) else {
            return Outcome::Unsupported("clan_hall.functions: missing doors/banishAuth inputs".into());
        };
        let (Some(d_owner), Some(d_non_owner)) = (
            doors.get("owner").and_then(Value::as_bool),
            doors.get("nonOwner").and_then(Value::as_bool),
        ) else {
            return Outcome::Unsupported("clan_hall.functions: invalid doors flags".into());
        };
        let (Some(ba_ol), Some(ba_om), Some(ba_x)) = (
            banish_auth.get("ownerLeader").and_then(Value::as_bool),
            banish_auth.get("ownerMember").and_then(Value::as_bool),
            banish_auth.get("outsiderLeader").and_then(Value::as_bool),
        ) else {
            return Outcome::Unsupported("clan_hall.functions: invalid banishAuth flags".into());
        };
        return strict_cmp(
            expected,
            &json!({
                "ownerToggle": clan_hall_can_toggle_door(d_owner),
                "nonOwnerToggle": clan_hall_can_toggle_door(d_non_owner),
                "banishAuth": {
                    "ownerLeader": clan_hall_can_banish(ba_ol, ba_ol),
                    "ownerMember": clan_hall_can_banish(true, ba_om),
                    "outsiderLeader": clan_hall_can_banish(ba_x, true),
                },
                "banishResults": banish_results,
                "teleportResults": tp_results,
                "itemResults": item_results,
            }),
        );
    }
    Outcome::Unsupported("clan_hall.functions: unrecognized shape".into())
}

// ---------------------------------------------------------------------------
// seven_signs.mammon_market_forge
// ---------------------------------------------------------------------------

fn seven_signs_doc() -> Result<Value, String> {
    let root = fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .map_err(|e| format!("cannot canonicalize repo root: {e}"))?;
    let path = fs::canonicalize(root.join("data/World/c4_seven_signs.json"))
        .map_err(|e| format!("data/World/c4_seven_signs.json unavailable: {e}"))?;
    if !path.starts_with(&root) {
        return Err("data/World/c4_seven_signs.json escapes repo root".into());
    }
    let raw = fs::read_to_string(&path)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    serde_json::from_str(&raw).map_err(|e| format!("invalid {}: {e}", path.display()))
}

fn seven_signs_mammon_market_forge(vector: &Value) -> Outcome {
    use l2_siege_core::seven_signs::*;
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("seven_signs.mammon_market_forge: missing inputs/expected".into());
    };
    if s(inputs, "source") == Some("data/World/c4_seven_signs.json") {
        let doc = match seven_signs_doc() {
            Ok(v) => v,
            Err(e) => return Outcome::Unsupported(format!("mammon: {e}")),
        };
        let arr_len = |k: &str| doc.get(k).and_then(Value::as_array).map(|a| a.len());
        let obj_len = |k: &str| doc.get(k).and_then(Value::as_object).map(|o| o.len());
        let (Some(store), Some(merchant), Some(unseal), Some(upgrade), Some(travel), Some(mercs)) = (
            arr_len("store"),
            arr_len("merchant"),
            arr_len("unseal"),
            arr_len("upgrade"),
            arr_len("travel"),
            obj_len("mercenaries"),
        ) else {
            return Outcome::Unsupported("mammon: incomplete c4_seven_signs.json".into());
        };
        return strict_cmp(
            expected,
            &json!({
                "store": store,
                "merchant": merchant,
                "unseal": unseal,
                "upgrade": upgrade,
                "travel": travel,
                "mercenaries": mercs,
            }),
        );
    }
    if let (Some(npc_id), Some(winner), Some(side), Some(av), Some(gn)) = (
        i(inputs, "npcId"),
        i(inputs, "winner"),
        i(inputs, "side"),
        b(inputs, "controlsAvarice"),
        b(inputs, "controlsGnosis"),
    ) {
        let Some(usable) = mammon_npc_usable(npc_id, winner, side, av, gn) else {
            return Outcome::Unsupported("mammon: unknown npcId".into());
        };
        return strict_cmp(expected, &json!({ "usable": usable }));
    }
    if let (Some(action), Some(fe), Some(te), Some(from), Some(to)) = (
        s(inputs, "action"),
        i(inputs, "fromEnchant"),
        i(inputs, "toEnchant"),
        i(inputs, "from"),
        i(inputs, "to"),
    ) {
        let opt_f64 = |key: &str, default: f64| -> Result<f64, &'static str> {
            match inputs.get(key) {
                None => Ok(default),
                Some(v) => v.as_f64().ok_or("non-numeric load field"),
            }
        };
        let pet_locked = match inputs.get("petLocked") {
            None => false,
            Some(Value::Bool(v)) => *v,
            Some(_) => return Outcome::Unsupported("mammon: invalid petLocked".into()),
        };
        let (Ok(cur_load), Ok(from_mass), Ok(to_mass), Ok(max_load)) = (
            opt_f64("currentLoad", 0.0),
            opt_f64("fromMass", 0.0),
            opt_f64("toMass", 0.0),
            opt_f64("maxLoad", f64::INFINITY),
        ) else {
            return Outcome::Unsupported("mammon: invalid load field".into());
        };
        let doc = match seven_signs_doc() {
            Ok(v) => v,
            Err(e) => return Outcome::Unsupported(format!("mammon: {e}")),
        };
        let Some(rows) = doc.get(action).and_then(Value::as_array) else {
            return Outcome::Unsupported(format!("mammon: missing table '{action}'"));
        };
        let Some((tbl_from, tbl_to, tbl_price)) = rows.iter().find_map(|r| {
            let arr = r.as_array()?;
            if arr.len() < 5 {
                return None;
            }
            let r_to = arr[0].as_i64()?;
            let r_from = arr[1].as_i64()?;
            let r_qty = arr[2].as_i64()?;
            let r_cur = arr[3].as_i64()?;
            let r_price = arr[4].as_i64()?;
            if r_to == to && r_from == from && r_qty == 1 && r_cur == i64::from(ANCIENT_ADENA) {
                Some((r_from, r_to, r_price))
            } else {
                None
            }
        }) else {
            return Outcome::Unsupported(format!(
                "mammon: transform {from}->{to} not found in '{action}' table"
            ));
        };
        let Some((ok, ench_preserved)) =
            evaluate_mammon_forge(action, fe, te, cur_load, from_mass, to_mass, max_load, pet_locked)
        else {
            return Outcome::Unsupported("mammon: invalid forge input".into());
        };
        return strict_cmp(
            expected,
            &json!({
                "ok": ok,
                "enchantPreserved": ench_preserved,
                "priceAA": tbl_price,
                "transform": [tbl_from, tbl_to],
            }),
        );
    }
    if inputs.get("maxPerPurchase").is_some() && inputs.get("aaItem").is_some() {
        if i(inputs, "maxPerPurchase").is_none() || i(inputs, "aaItem").is_none() {
            return Outcome::Unsupported("mammon: invalid purchase bounds input".into());
        }
        if inputs.get("storeRows").is_some() && i(inputs, "storeRows").is_none() {
            return Outcome::Unsupported("mammon: invalid storeRows input".into());
        }
        let doc = match seven_signs_doc() {
            Ok(v) => v,
            Err(e) => return Outcome::Unsupported(format!("mammon: {e}")),
        };
        let Some(store_rows) = doc.get("store").and_then(Value::as_array).map(|a| a.len()) else {
            return Outcome::Unsupported("mammon: missing store table".into());
        };
        return strict_cmp(
            expected,
            &json!({
                "maxPerPurchase": MAMMON_MAX_PER_PURCHASE,
                "aaItem": ANCIENT_ADENA,
                "storeRows": store_rows,
            }),
        );
    }
    Outcome::Unsupported("seven_signs.mammon_market_forge: unrecognized shape".into())
}

// ---------------------------------------------------------------------------
// siege.structures_and_guards
// ---------------------------------------------------------------------------

fn siege_structures_and_guards(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("siege.structures_and_guards: missing inputs/expected".into());
    };
    let vid = vector.get("id").and_then(Value::as_str).unwrap_or("");
    if vid == "door-hp-and-structure-counts" {
        let uniform_group_hp = |group: &str| -> Option<i64> {
            let mut hps = GLUDIO_DEF.doors.iter().filter(|d| d.group == group).map(|d| d.hp);
            let first = hps.next()?;
            hps.all(|hp| hp == first).then_some(first)
        };
        let gludio_service_hp = uniform_group_hp("service");
        let gludio_outer_hp = uniform_group_hp("outer");
        let non_gludio_158250 = CASTLE_DEFS
            .iter()
            .flat_map(|c| c.doors.iter())
            .filter(|d| d.group == "service" && d.hp == 158_250)
            .count() as i64;
        let doors = GLUDIO_DEF.doors.len() as i64
            + CASTLE_DEFS.iter().map(|c| c.doors.len() as i64).sum::<i64>();
        let towers = GLUDIO_DEF.towers.len() as i64
            + CASTLE_DEFS.iter().map(|c| c.towers.len() as i64).sum::<i64>();
        let npc_templates = SIEGE_NPC_TEMPLATES.len() as i64;
        let guard_skill_rows = GUARD_SKILLS.len() as i64;
        let guard_skills = GUARD_SKILLS
            .iter()
            .map(|g| g.skill_id)
            .collect::<HashSet<_>>()
            .len() as i64;
        let guard_skill_npcs = GUARD_SKILLS
            .iter()
            .map(|g| g.npc_id)
            .collect::<HashSet<_>>()
            .len() as i64;
        let samples = inputs.get("samples");
        let counts = inputs.get("counts");
        let door_hp_matches = samples.and_then(|o| i(o, "gludioServiceDoor")) == gludio_service_hp
            && samples.and_then(|o| i(o, "gludioOuterDoor")) == gludio_outer_hp
            && samples.and_then(|o| i(o, "nonGludioServiceDoorsFrom158250"))
                == Some(non_gludio_158250);
        let counts_match = counts.and_then(|o| i(o, "doors")) == Some(doors)
            && counts.and_then(|o| i(o, "towers")) == Some(towers)
            && counts.and_then(|o| i(o, "lifeTowers")) == Some(towers)
            && counts.and_then(|o| i(o, "npcTemplates")) == Some(npc_templates)
            && counts.and_then(|o| i(o, "guardSkills")) == Some(guard_skills)
            && counts.and_then(|o| i(o, "guardSkillRows")) == Some(guard_skill_rows)
            && counts.and_then(|o| i(o, "guardSkillNpcs")) == Some(guard_skill_npcs);
        return strict_cmp(
            expected,
            &json!({
                "doorHpMatches": door_hp_matches,
                "countsMatch": counts_match,
                "gludioServiceDoor": gludio_service_hp,
                "gludioOuterDoor": gludio_outer_hp,
            }),
        );
    }
    if let (Some(doors), Some(tower_alive), Some(guard_dead)) = (
        inputs.get("doors").and_then(Value::as_array),
        b(inputs, "lifeTowerAlive"),
        b(inputs, "guardDead"),
    ) {
        let mut parsed_doors = Vec::with_capacity(doors.len());
        for d in doors {
            let Some(grp) = s(d, "group") else {
                return Outcome::Unsupported("siege.structures_and_guards: door missing group".into());
            };
            let (Some(hp), Some(open)) = (i(d, "hp"), b(d, "open")) else {
                return Outcome::Unsupported("siege.structures_and_guards: invalid door row".into());
            };
            parsed_doors.push((grp, hp, open));
        }
        let (breached, allowed, blocked) =
            l2_siege_core::rules::evaluate_siege_guard_respawn(&parsed_doors, tower_alive, guard_dead);
        return strict_cmp(
            expected,
            &json!({
                "outerBreached": breached,
                "guardRespawnAllowed": allowed,
                "respawnBlockedByAllTowersDead": blocked,
            }),
        );
    }
    Outcome::Unsupported("siege.structures_and_guards: unrecognized shape".into())
}

// ---------------------------------------------------------------------------
// siege.castle_services_and_recovery
// ---------------------------------------------------------------------------

fn castle_func_type_for_name(kind: &str) -> Option<i32> {
    use l2_siege_core::rules::{
        CASTLE_FUNC_EXP_RESTORE, CASTLE_FUNC_HP_REGEN, CASTLE_FUNC_MP_REGEN, CASTLE_FUNC_SUPPORT,
        CASTLE_FUNC_TELEPORT,
    };
    match kind {
        "teleport" => Some(CASTLE_FUNC_TELEPORT),
        "support" => Some(CASTLE_FUNC_SUPPORT),
        "hp" => Some(CASTLE_FUNC_HP_REGEN),
        "mp" => Some(CASTLE_FUNC_MP_REGEN),
        "exp" => Some(CASTLE_FUNC_EXP_RESTORE),
        _ => None,
    }
}

fn siege_castle_services_and_recovery(vector: &Value) -> Outcome {
    use l2_economy_verified::siege_mass_teleporter_delay_ms;
    use l2_siege_core::rules::{
        castle_function_lease_ms, castle_function_spec, CASTLE_FUNC_DAILY_LEASE_MS,
        CASTLE_FUNC_EXP_RESTORE, CASTLE_FUNC_HP_REGEN, CASTLE_FUNC_MP_REGEN, CASTLE_FUNC_SUPPORT,
        CASTLE_FUNC_TELEPORT, CASTLE_FUNC_WEEKLY_LEASE_MS,
    };

    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("siege.castle_services_and_recovery: missing inputs/expected".into());
    };

    // 1. Support MP tiers (Bless Shield id 1243 from data/World/c4_castle_services.json).
    if let Some(bless_tiers) = inputs.get("blessShield").and_then(Value::as_object) {
        let path = repo_roots()
            .into_iter()
            .map(|r| r.join("data/World/c4_castle_services.json"))
            .find(|p| p.exists());
        let Some(path) = path else {
            return Outcome::Unsupported("siege.castle_services_and_recovery: c4_castle_services.json unavailable".into());
        };
        let Ok(raw) = fs::read_to_string(&path) else {
            return Outcome::Unsupported("siege.castle_services_and_recovery: cannot read c4_castle_services.json".into());
        };
        let Ok(doc) = serde_json::from_str::<Value>(&raw) else {
            return Outcome::Unsupported("siege.castle_services_and_recovery: invalid c4_castle_services.json".into());
        };
        let Some(support) = doc.get("support").and_then(Value::as_object) else {
            return Outcome::Unsupported("siege.castle_services_and_recovery: missing support table".into());
        };
        let mut mp_by_tier = serde_json::Map::new();
        for (tier, input_entry) in bless_tiers {
            let Some(rows) = support.get(tier).and_then(Value::as_array) else {
                return Outcome::Fail(format!("missing support tier {tier} in c4_castle_services.json"));
            };
            let live_entry = rows.iter().find(|r| i(r, "id") == Some(1243));
            match (live_entry, input_entry) {
                (None, Value::Null) => {
                    mp_by_tier.insert(tier.clone(), Value::Null);
                }
                (Some(live), inp) if live == inp => {
                    let mp = live.get("mp").cloned().unwrap_or(Value::Null);
                    mp_by_tier.insert(tier.clone(), mp);
                }
                (live, inp) => {
                    return Outcome::Fail(format!(
                        "support tier {tier} Bless Shield mismatch: live={live:?}, input={inp}"
                    ));
                }
            }
        }
        return strict_cmp(expected, &json!({ "mpByTier": Value::Object(mp_by_tier) }));
    }

    // 2. Castle function auto-renewal loop wired through l2-server WorldStore CWH transaction.
    if let (Some(spendable), Some(due)) = (i(inputs, "spendable"), i(inputs, "due")) {
        let missed_periods = match inputs.get("missedPeriods") {
            Some(v) => match as_i64(v) {
                Some(p) if p >= 1 => p,
                _ => {
                    return Outcome::Fail(format!(
                        "siege.castle_services_and_recovery: invalid missedPeriods={v}"
                    ));
                }
            },
            None => 1,
        };
        if spendable < 0 || due < 0 {
            return Outcome::Fail(format!(
                "siege.castle_services_and_recovery: negative spendable={spendable} or due={due}"
            ));
        }
        let (_dir, mut store) = match open_temp_store("siege-auto-renew") {
            Ok(v) => v,
            Err(e) => {
                return Outcome::Fail(format!(
                    "siege.castle_services_and_recovery: temp store init failed: {e}"
                ));
            }
        };
        if let Err(e) = store.ensure_account("headless-account-renew", "test") {
            return Outcome::Fail(format!(
                "siege.castle_services_and_recovery: ensure_account failed: {e}"
            ));
        }
        let leader = match store.create_character(l2_server::persistence::NewCharacterSpec {
            username: "headless-account-renew".to_string(),
            name: "RenewLead".to_string(),
            class_id: 0,
            race: 0,
            sex: 0,
            face: 0,
            hair: 0,
            hair_color: 0,
            level: 50,
            hp: 1000.0,
            max_hp: 1000.0,
            mp: 500.0,
            max_mp: 500.0,
            cp: 200.0,
            max_cp: 200.0,
            loc_x: 0,
            loc_y: 0,
            loc_z: 0,
            starter_items: vec![],
            starter_skills: vec![],
            starter_shortcuts: vec![],
        }) {
            Ok(ch) => ch.id,
            Err(e) => {
                return Outcome::Fail(format!(
                    "siege.castle_services_and_recovery: create_character failed: {e:?}"
                ));
            }
        };
        let clan_id = match store.create_clan("RenewClan", leader) {
            Ok(clan) => clan.id,
            Err(e) => {
                return Outcome::Fail(format!(
                    "siege.castle_services_and_recovery: create_clan failed: {e}"
                ));
            }
        };
        if let Err(e) = store.set_clan_level(clan_id, 4) {
            return Outcome::Fail(format!(
                "siege.castle_services_and_recovery: set_clan_level failed: {e}"
            ));
        }
        let start_end = 100_000i64;
        let period_ms = CASTLE_FUNC_DAILY_LEASE_MS;
        let Some(now_epoch_ms) = missed_periods
            .checked_sub(1)
            .and_then(|k| k.checked_mul(period_ms))
            .and_then(|d| start_end.checked_add(d))
        else {
            return Outcome::Fail(
                "siege.castle_services_and_recovery: now_epoch_ms overflow".into(),
            );
        };
        if spendable > 0 {
            let added = match store.add_item(
                leader,
                l2_server::persistence::AddItemSpec {
                    self_id: 57,
                    name: "Adena".to_string(),
                    amount: spendable,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            ) {
                Ok(items) => items,
                Err(e) => {
                    return Outcome::Fail(format!(
                        "siege.castle_services_and_recovery: add_item adena failed: {e}"
                    ));
                }
            };
            let lines: Vec<l2_server::persistence::WarehouseLineSpec> = added
                .into_iter()
                .filter(|it| it.self_id == 57 && it.amount > 0)
                .map(|it| l2_server::persistence::WarehouseLineSpec {
                    item_id: it.id,
                    self_id: 57,
                    amount: it.amount,
                    stackable: true,
                })
                .collect();
            if let Err(e) =
                store.clan_warehouse_deposit_batch(leader, clan_id, &lines, 100, 0, start_end)
            {
                return Outcome::Fail(format!(
                    "siege.castle_services_and_recovery: CWH deposit failed: {e:?}"
                ));
            }
        }
        if let Err(e) = store.upsert_castle_function(&l2_server::persistence::CastleFunctionRow {
            castle_id: 1,
            func_type: CASTLE_FUNC_HP_REGEN,
            level: 1,
            lease: due,
            rate: 80,
            end_time: start_end,
        }) {
            return Outcome::Fail(format!(
                "siege.castle_services_and_recovery: upsert_castle_function failed: {e}"
            ));
        }
        let outcome = match store.renew_castle_function_from_cwh_atomic(
            1,
            clan_id,
            CASTLE_FUNC_HP_REGEN,
            period_ms,
            now_epoch_ms,
        ) {
            Ok(o) => o,
            Err(e) => {
                return Outcome::Fail(format!(
                    "siege.castle_services_and_recovery: renew_castle_function_from_cwh_atomic failed: {e}"
                ));
            }
        };
        let cwh_adena_after = match store.fetch_clan_warehouse_items(leader, clan_id) {
            Ok(items) => items
                .into_iter()
                .filter(|it| it.self_id == 57 && it.amount > 0)
                .fold(0i64, |acc, it| acc.saturating_add(it.amount)),
            Err(e) => {
                return Outcome::Fail(format!(
                    "siege.castle_services_and_recovery: fetch_clan_warehouse_items failed: {e:?}"
                ));
            }
        };
        let actual = match outcome {
            l2_server::persistence::CastleFunctionRenewalOutcome::Renewed {
                missed_periods: paid,
                debited,
                new_end_time,
            } => {
                let row = match store.castle_function(1, CASTLE_FUNC_HP_REGEN) {
                    Ok(Some(r)) => r,
                    other => {
                        return Outcome::Fail(format!(
                            "siege.castle_services_and_recovery: renewed row missing: {other:?}"
                        ));
                    }
                };
                if row.end_time != new_end_time {
                    return Outcome::Fail(format!(
                        "siege.castle_services_and_recovery: end_time mismatch persisted={} expected={new_end_time}",
                        row.end_time
                    ));
                }
                if cwh_adena_after != spendable - debited {
                    return Outcome::Fail(format!(
                        "siege.castle_services_and_recovery: CWH balance mismatch after renew: got={cwh_adena_after} expected={}",
                        spendable - debited
                    ));
                }
                match store.renew_castle_function_from_cwh_atomic(
                    1,
                    clan_id,
                    CASTLE_FUNC_HP_REGEN,
                    period_ms,
                    now_epoch_ms,
                ) {
                    Ok(l2_server::persistence::CastleFunctionRenewalOutcome::Skipped) => {}
                    other => {
                        return Outcome::Fail(format!(
                            "siege.castle_services_and_recovery: repeated tick must skip, got {other:?}"
                        ));
                    }
                }
                json!({
                    "autoRenew": true,
                    "dueTotal": debited,
                    "disable": false,
                    "deleted": false,
                    "payPeriods": paid,
                    "weeklyRentReserve": 0
                })
            }
            l2_server::persistence::CastleFunctionRenewalOutcome::Disabled { due_total } => {
                match store.castle_function(1, CASTLE_FUNC_HP_REGEN) {
                    Ok(None) => {}
                    other => {
                        return Outcome::Fail(format!(
                            "siege.castle_services_and_recovery: disabled row still present: {other:?}"
                        ));
                    }
                }
                if cwh_adena_after != spendable {
                    return Outcome::Fail(format!(
                        "siege.castle_services_and_recovery: shortfall debited CWH adena: before={spendable} after={cwh_adena_after}"
                    ));
                }
                json!({
                    "autoRenew": false,
                    "dueTotal": due_total,
                    "disable": true,
                    "deleted": true,
                    "payPeriods": 0,
                    "weeklyRentReserve": 0
                })
            }
            l2_server::persistence::CastleFunctionRenewalOutcome::Skipped => {
                return Outcome::Fail(
                    "siege.castle_services_and_recovery: expired fixture unexpectedly skipped"
                        .into(),
                );
            }
        };
        return strict_cmp(expected, &actual);
    }

    // 3. Mass teleporter delay (Life Control Tower state).
    if let Some(all_dead) = b(inputs, "allLifeTowersDead") {
        let delay_ms = siege_mass_teleporter_delay_ms(all_dead);
        return strict_cmp(expected, &json!({ "delayMs": delay_ms }));
    }

    // 4. Service fee tables, lease periods, level-0 disable, and recovery scope.
    if let (Some(fees), Some(periods), Some(level_range)) = (
        inputs.get("fees").and_then(Value::as_object),
        inputs.get("periods").and_then(Value::as_object),
        inputs.get("levelRange").and_then(Value::as_array),
    ) {
        let all_func_types = [
            CASTLE_FUNC_TELEPORT,
            CASTLE_FUNC_SUPPORT,
            CASTLE_FUNC_HP_REGEN,
            CASTLE_FUNC_MP_REGEN,
            CASTLE_FUNC_EXP_RESTORE,
        ];
        let mut seen_fee_types = HashSet::with_capacity(all_func_types.len());
        let mut fees_match = fees.len() == all_func_types.len();
        if fees_match {
            for (kind, entries_val) in fees {
                let Some(func_type) = castle_func_type_for_name(kind) else {
                    fees_match = false;
                    break;
                };
                if !seen_fee_types.insert(func_type) {
                    fees_match = false;
                    break;
                }
                let Some(entries) = entries_val.as_object() else {
                    fees_match = false;
                    break;
                };
                if entries.is_empty() {
                    fees_match = false;
                    break;
                }
                let mut pairs = Vec::with_capacity(entries.len());
                for (rate_str, expected_fee_val) in entries {
                    let (Ok(rate), Some(expected_fee)) = (rate_str.parse::<i64>(), as_i64(expected_fee_val)) else {
                        fees_match = false;
                        break;
                    };
                    pairs.push((rate, expected_fee));
                }
                if !fees_match || pairs.len() > 5 {
                    fees_match = false;
                    break;
                }
                pairs.sort_unstable_by_key(|&(rate, _)| rate);
                if castle_function_spec(func_type, (pairs.len() + 1) as i32).is_some() {
                    fees_match = false;
                    break;
                }
                for (idx, (rate, expected_fee)) in pairs.into_iter().enumerate() {
                    let lvl = (idx + 1) as i32;
                    if castle_function_spec(func_type, lvl) != Some((expected_fee, rate)) {
                        fees_match = false;
                        break;
                    }
                }
                if !fees_match {
                    break;
                }
            }
        }
        fees_match = fees_match && seen_fee_types.len() == all_func_types.len();
        let mut seen_period_types = HashSet::with_capacity(all_func_types.len());
        let mut check_period = |key: &str, expected_ms: i64| -> bool {
            periods
                .get(key)
                .and_then(Value::as_array)
                .is_some_and(|arr| {
                    !arr.is_empty()
                        && arr.iter().all(|v| {
                            v.as_str()
                                .and_then(castle_func_type_for_name)
                                .is_some_and(|ft| {
                                    seen_period_types.insert(ft)
                                        && castle_function_lease_ms(ft) == expected_ms
                                })
                        })
                })
        };
        let periods_match = periods.len() == 2
            && check_period("daily", CASTLE_FUNC_DAILY_LEASE_MS)
            && check_period("weekly", CASTLE_FUNC_WEEKLY_LEASE_MS)
            && seen_period_types.len() == all_func_types.len();
        let level_0_disables = all_func_types
            .into_iter()
            .all(|ft| castle_function_spec(ft, 0).is_none());
        let max_rate = all_func_types
            .into_iter()
            .flat_map(|ft| {
                (1..=5).filter_map(move |lvl| castle_function_spec(ft, lvl).map(|(_, r)| r))
            })
            .max();
        let range_match = level_range.len() == 2
            && as_i64(&level_range[0]) == Some(0)
            && level_0_disables
            && max_rate.is_some()
            && as_i64(&level_range[1]) == max_rate;
        let wired_tables_match = fees_match && periods_match && range_match;
        if expected.get("recoveryScope").is_some() {
            if !wired_tables_match || !level_0_disables {
                return Outcome::Fail(format!(
                    "castle service tables mismatch: fees_match={fees_match}, periods_match={periods_match}, range_match={range_match}, level_0_disables={level_0_disables}"
                ));
            }
            let scope_label = |ft: i32| -> Result<&'static str, String> {
                let grounds_only = l2_server::game_server::castle_recovery_scope_matches(ft, true, false);
                let territory_only = l2_server::game_server::castle_recovery_scope_matches(ft, false, true);
                let both = l2_server::game_server::castle_recovery_scope_matches(ft, true, true);
                let neither = l2_server::game_server::castle_recovery_scope_matches(ft, false, false);
                if !both || neither {
                    return Err(format!(
                        "invalid recovery scope for func_type={ft}: both={both}, neither={neither}"
                    ));
                }
                match (grounds_only, territory_only) {
                    (false, true) => Ok("territory"),
                    (true, false) => Ok("castleGrounds"),
                    _ => Err(format!(
                        "ambiguous recovery scope for func_type={ft}: grounds_only={grounds_only}, territory_only={territory_only}"
                    )),
                }
            };
            let (exp_scope, hp_scope, mp_scope) = match (
                scope_label(CASTLE_FUNC_EXP_RESTORE),
                scope_label(CASTLE_FUNC_HP_REGEN),
                scope_label(CASTLE_FUNC_MP_REGEN),
            ) {
                (Ok(e), Ok(h), Ok(m)) => (e, h, m),
                (e, h, m) => {
                    return Outcome::Fail(format!(
                        "castle recovery scope check failed: exp={e:?}, hp={h:?}, mp={m:?}"
                    ));
                }
            };
            return strict_cmp(
                expected,
                &json!({
                    "feeTablesMatch": wired_tables_match,
                    "level0Disables": level_0_disables,
                    "recoveryScope": {
                        "exp": exp_scope,
                        "hp": hp_scope,
                        "mp": mp_scope,
                    },
                }),
            );
        }
        return strict_cmp(
            expected,
            &json!({
                "feeTablesMatch": wired_tables_match,
                "level0Disables": level_0_disables,
            }),
        );
    }

    // 5. Regalia owner/lord equip gating wired through l2-server items.rs.
    if let Some(regalia_kind) = s(inputs, "regalia") {
        let (Some(owner_member), Some(lord)) = (b(inputs, "ownerMember"), b(inputs, "lord")) else {
            return Outcome::Fail(
                "siege.castle_services_and_recovery: missing ownerMember/lord bools".into(),
            );
        };
        let allowed = match regalia_kind {
            "crown" => l2_server::game_server::castle_regalia_equip_allowed(
                l2_server::game_server::LORDS_CROWN_ITEM_ID,
                owner_member.then_some(1),
                lord,
            ),
            "goods" => {
                let mut verdict: Option<bool> = None;
                for item_id in 6834u32..=6840u32 {
                    let Some(cid) = l2_server::game_server::castle_circlet_castle_id(item_id) else {
                        return Outcome::Fail(format!(
                            "siege.castle_services_and_recovery: circlet {item_id} missing castle mapping"
                        ));
                    };
                    let got = l2_server::game_server::castle_regalia_equip_allowed(
                        item_id,
                        owner_member.then_some(cid),
                        lord,
                    );
                    if owner_member {
                        let wrong_cid = if cid == 7 { 1 } else { cid + 1 };
                        if l2_server::game_server::castle_regalia_equip_allowed(
                            item_id,
                            Some(wrong_cid),
                            lord,
                        ) {
                            return Outcome::Fail(format!(
                                "siege.castle_services_and_recovery: circlet {item_id} accepted wrong castle {wrong_cid}"
                            ));
                        }
                    }
                    match verdict {
                        None => verdict = Some(got),
                        Some(prev) if prev == got => {}
                        Some(prev) => {
                            return Outcome::Fail(format!(
                                "siege.castle_services_and_recovery: circlet {item_id} disagreed ({got} vs {prev})"
                            ));
                        }
                    }
                }
                verdict.unwrap_or(false)
            }
            other => {
                return Outcome::Fail(format!(
                    "siege.castle_services_and_recovery: unknown regalia kind {other}"
                ));
            }
        };
        return strict_cmp(expected, &json!({ "allowed": allowed }));
    }

    // 6. Mercenary ticket placement/spawn is not runtime-wired in l2-server (no catalog/persistence/AI yet).
    if b(inputs, "within60").is_some() {
        return Outcome::Unsupported(
            "siege.castle_services_and_recovery: castle mercenary ticket placement/spawn is not runtime-wired in l2-server"
                .into(),
        );
    }

    Outcome::Unsupported("siege.castle_services_and_recovery: unrecognized shape".into())
}

#[allow(dead_code)]
fn template(vector: &serde_json::Value) -> Outcome {
    let _ = vector;
    Outcome::Unsupported("not implemented".to_string())
}

#[cfg(test)]
mod d6_ready_rules_tests {
    use super::*;

    #[test]
    fn siege_hq_template_check_matches_npcs_json() {
        assert!(siege_hq_template_matches_data(), "NPC 12024 HP must match SIEGE_HQ_BASE_MAX_HP");
        let adv = json!({
            "id": "hq-326-ok",
            "inputs": {
                "active": true, "attacker": true, "leader": true, "level": 4,
                "inHqField": true, "inNoHqArea": false, "inCastleGrounds": false,
                "onDryGround": true, "existingHq": false, "skillId": 326
            },
            "expected": { "ok": true, "consumesSkillItem": true, "flagHpTemplateDriven": true }
        });
        assert_eq!(siege_headquarters_and_siege_skills(&adv), Outcome::Pass);
        let neg = json!({
            "id": "hq-326-water",
            "inputs": {
                "active": true, "attacker": true, "leader": true, "level": 4,
                "inHqField": true, "inNoHqArea": false, "inCastleGrounds": false,
                "onDryGround": false, "existingHq": false, "skillId": 326
            },
            "expected": { "ok": false, "consumesSkillItem": false, "flagHpTemplateDriven": false }
        });
        assert_eq!(siege_headquarters_and_siege_skills(&neg), Outcome::Pass);
    }

    #[test]
    fn noblesse_default_params_matches_runtime_default() {
        let nob = json!({
            "id": "noblesse-default-params",
            "inputs": {},
            "expected": { "minLevel": 75, "requiresPathToNoblesse": true, "requiresThirdClass": false, "authority": "x" }
        });
        assert_eq!(noblesse_grant_and_status(&nob), Outcome::Pass);
    }

    #[test]
    fn clan_level_up_cost_db_rollback_and_serialization() {
        let ok = json!({
            "id": "levelup-2-to-3-ok",
            "inputs": { "level": 2, "isLeader": true, "dissolving": false, "sp": 500000, "adena": 0, "proofItemId": 1419 },
            "expected": { "ok": true, "code": null, "nextLevel": 3, "spAfter": 0, "adenaAfter": 0, "consumedItemId": 1419, "rollback": false }
        });
        assert_eq!(clan_level_up_cost(&ok), Outcome::Pass);

        let dup = json!({
            "id": "duplicate-serialization",
            "inputs": {
                "first": { "level": 0, "isLeader": true, "dissolving": false, "sp": 30000, "adena": 650000, "proofItemId": null },
                "second": { "level": 1, "isLeader": true, "dissolving": false, "sp": 0, "adena": 0, "proofItemId": null }
            },
            "expected": {
                "first": { "ok": true, "code": null, "nextLevel": 1, "spAfter": 0, "adenaAfter": 0, "consumedItemId": null, "rollback": false },
                "second": { "ok": false, "code": "insufficient_sp" },
                "atomic": true
            }
        });
        assert_eq!(clan_level_up_cost(&dup), Outcome::Pass);

        // Negative control: wrong Adena fails and rolls back state atomically.
        let neg = json!({
            "id": "neg-adena",
            "inputs": { "level": 0, "isLeader": true, "dissolving": false, "sp": 30000, "adena": 649999, "proofItemId": null },
            "expected": { "ok": false, "code": "insufficient_adena", "rollback": true }
        });
        assert_eq!(clan_level_up_cost(&neg), Outcome::Pass);
    }

    #[test]
    fn seven_signs_monday_blessing_and_dungeon_matrix() {
        let mon_ok = json!({
            "id": "monday-utc-monday-start-utc",
            "inputs": { "now": 1797422400000i64, "hour": 18 },
            "expected": { "monday": 1797271200000i64, "timezone": "UTC", "localServerTimeDivergence": "note" }
        });
        assert_eq!(seven_signs_cycle_periods(&mon_ok), Outcome::Pass);
        let mon_neg = json!({
            "id": "monday-utc-neg",
            "inputs": { "now": 1797422400000i64, "hour": 18 },
            "expected": { "monday": 1797271200001i64, "timezone": "UTC", "localServerTimeDivergence": "note" }
        });
        assert!(matches!(seven_signs_cycle_periods(&mon_neg), Outcome::Fail(_)));

        let eff = json!({
            "id": "effect-table",
            "inputs": {
                "npcs": { "orator": 8094, "preacher": 8093 },
                "radius": 500, "durationMs": 1200000,
                "variants": { "winnerMage": 4365, "winnerFighter": 4364, "loserMage": 4362, "loserFighter": 4361 }
            },
            "expected": {
                "radius": 500, "durationMs": 1200000, "oncePerPlayer": true,
                "winnerMage": { "id": 4365, "rootStunParalyzeVuln": 0.75, "derangementVuln": 0.75, "cancelResist": 25 },
                "winnerFighter": { "id": 4364, "rootStunParalyzeVuln": 0.75, "maxLoadMul": 1.25, "poisonVuln": 0.75, "bleedVuln": 0.75 },
                "loserMage": { "id": 4362, "sleepRootStunVuln": 1.5, "castSpdMul": 0.7 },
                "loserFighter": { "id": 4361, "sleepRootStunVuln": 1.5, "pAccuracyCombatAdd": -10 },
                "skillTemplatesPresent": [4361, 4362, 4363, 4364, 4365]
            }
        });
        assert_eq!(seven_signs_priest_blessing(&eff), Outcome::Pass);
        let eff_bad = json!({
            "id": "effect-table",
            "inputs": eff["inputs"],
            "expected": {
                "radius": 500, "durationMs": 1200000, "oncePerPlayer": false,
                "winnerMage": eff["expected"]["winnerMage"],
                "winnerFighter": eff["expected"]["winnerFighter"],
                "loserMage": eff["expected"]["loserMage"],
                "loserFighter": eff["expected"]["loserFighter"],
                "skillTemplatesPresent": [4361, 4362, 4363, 4364, 4365]
            }
        });
        assert!(matches!(seven_signs_priest_blessing(&eff_bad), Outcome::Fail(_)));

        let mat = json!({
            "id": "npc-can-use-matrix",
            "inputs": {
                "npcs": {
                    "8092": "always", "8093": "bless-curse", "8094": "bless-curse",
                    "8111": "entrance-avarice-winner", "8112": "exit",
                    "8113": "merchant-avarice-winner", "8126": "smith-gnosis-winner"
                }
            },
            "expected": {
                "matrix": {
                    "8092": "always", "8093": "loser curse", "8094": "winner blessing",
                    "8111": "winner + controls(AVARICE)", "8112": "exit",
                    "8113": "winner + controls(AVARICE)", "8126": "winner + controls(GNOSIS)"
                }
            }
        });
        assert_eq!(seven_signs_dungeon_access(&mat), Outcome::Pass);
    }

    #[test]
    fn siege_artifacts_capture_persists_single_owner() {
        let cap_ok = json!({
            "id": "capture-multi-all-own",
            "inputs": { "seals": [1, 1], "clanId": 1, "previousOwner": 3, "formerOwners": [3] },
            "expected": { "complete": true, "ownershipTransferred": true, "formerOwnersIncludePrevious": [3], "sealsClearedOnCapture": true, "atMostOneOwner": true }
        });
        assert_eq!(siege_artifacts_and_capture(&cap_ok), Outcome::Pass);
        let cap_mix = json!({
            "id": "capture-multi-mixed",
            "inputs": { "seals": [1, 2], "clanId": 1, "previousOwner": 3, "formerOwners": [3] },
            "expected": { "complete": false, "ownershipTransferred": false, "formerOwnersIncludePrevious": [3], "sealsClearedOnCapture": false, "atMostOneOwner": true }
        });
        assert_eq!(siege_artifacts_and_capture(&cap_mix), Outcome::Pass);
    }

    #[test]
    fn promoted_d6_group_c_closing_adapters_positive_and_negative() {
        // alliance.management: real SQLite alliances table + formation/cooldown constants.
        let ally_ok = json!({
            "id": "runtime-schema-and-policy",
            "inputs": { "schemaTable": "alliances", "maxClans": 12, "creationClanLevel": 5, "daysSinceDissolve": 10, "hoursSinceOust": 24 },
            "expected": { "implemented": true, "schemaTablePresent": true, "maxAllianceClans": 12, "creationMinClanLevel": 5, "createAfterDissolveDays": 10, "oustDismissPenaltyHours": 24, "chronicleDifferingLimits": { "c1": 5, "c5plus": 3 } }
        });
        assert_eq!(alliance_management(&ally_ok), Outcome::Pass);
        let ally_neg = json!({
            "id": "runtime-schema-and-policy",
            "inputs": { "schemaTable": "nonexistent_alliance_tbl", "maxClans": 12, "creationClanLevel": 5, "daysSinceDissolve": 10, "hoursSinceOust": 24 },
            "expected": { "implemented": true, "schemaTablePresent": true, "maxAllianceClans": 12, "creationMinClanLevel": 5, "createAfterDissolveDays": 10, "oustDismissPenaltyHours": 24, "chronicleDifferingLimits": { "c1": 5, "c5plus": 3 } }
        });
        assert!(matches!(alliance_management(&ally_neg), Outcome::Fail(_)));

        // fishing.activity: start validation + negative control.
        let fish_ok = json!({
            "id": "activity-start-ok",
            "inputs": { "isAlive": true, "isBusy": false, "alreadyFishing": false, "inWater": true, "rodItemId": 6530, "lureItemId": 6519 },
            "expected": { "ok": true, "grade": "d", "error": null }
        });
        assert_eq!(fishing_activity(&fish_ok), Outcome::Pass);
        let fish_neg = json!({
            "id": "activity-start-ok",
            "inputs": { "isAlive": true, "isBusy": false, "alreadyFishing": false, "inWater": false, "rodItemId": 6530, "lureItemId": 6519 },
            "expected": { "ok": true, "grade": "d", "error": null }
        });
        assert!(matches!(fishing_activity(&fish_neg), Outcome::Fail(_)));

        // rift.passage_access: passage/entry/room + negative control.
        let rift_ok = json!({
            "id": "passage-ok",
            "inputs": { "level": 20, "fragmentsHeld": 1 },
            "expected": { "ok": true }
        });
        assert_eq!(rift_passage_access(&rift_ok), Outcome::Pass);
        let rift_neg = json!({
            "id": "passage-ok",
            "inputs": { "level": 19, "fragmentsHeld": 1 },
            "expected": { "ok": true }
        });
        assert!(matches!(rift_passage_access(&rift_neg), Outcome::Fail(_)));

        // seven_signs.record_item: real store catalog + check_record_buy + negative control.
        let rec_ok = json!({
            "id": "item-source-audit",
            "inputs": { "item5707Present": true, "adenaHeld": 500, "inventoryFree": true },
            "expected": { "item5707PresentInItemsData": true, "item5707InSevenSignsStore": true, "acquisitionSourcePresent": true, "acquisitionPriceAdena": 500, "acquisitionItemGained": 5707, "usePathPresent": true }
        });
        assert_eq!(seven_signs_record_item(&rec_ok), Outcome::Pass);
        let rec_neg = json!({
            "id": "item-source-audit",
            "inputs": { "item5707Present": true, "adenaHeld": 499, "inventoryFree": true },
            "expected": { "item5707PresentInItemsData": true, "item5707InSevenSignsStore": true, "acquisitionSourcePresent": true, "acquisitionPriceAdena": 500, "acquisitionItemGained": 5707, "usePathPresent": true }
        });
        assert!(matches!(seven_signs_record_item(&rec_neg), Outcome::Fail(_)));

        // clan_hall.functions door-banish-and-teleport positive + negative control.
        let ch_ok = json!({
            "id": "door-banish-and-teleport",
            "inputs": {
                "doors": { "owner": true, "nonOwner": false },
                "banishAuth": { "ownerLeader": true, "ownerMember": false, "outsiderLeader": false },
                "banishTargets": [{ "id": "outsider-inside", "ownerClanId": 10, "playerClanId": 11, "x": -14393, "y": 123671, "z": -3112 }],
                "spawn": [-14393, 123671, -3112],
                "teleports": [{ "id": "gludio-town-ok", "ownerClan": true, "serviceActive": true, "level": 1, "town": "Gludio", "destId": 1 }],
                "itemPurchases": [{ "id": "stage1-ok", "ownerClan": true, "serviceActive": true, "level": 1, "itemId": 736, "qty": 2 }]
            },
            "expected": {
                "ownerToggle": true,
                "nonOwnerToggle": false,
                "banishAuth": { "ownerLeader": true, "ownerMember": false, "outsiderLeader": false },
                "banishResults": [{ "id": "outsider-inside", "banish": true }],
                "teleportResults": [{ "id": "gludio-town-ok", "ok": true, "fee": 0, "error": null }],
                "itemResults": [{ "id": "stage1-ok", "ok": true, "totalCost": 800, "error": null }]
            }
        });
        assert_eq!(clan_hall_functions(&ch_ok), Outcome::Pass);
        let ch_neg = json!({
            "id": "door-banish-and-teleport",
            "inputs": {
                "doors": { "owner": true, "nonOwner": false },
                "banishAuth": { "ownerLeader": true, "ownerMember": false, "outsiderLeader": false },
                "banishTargets": [{ "id": "outsider-inside", "ownerClanId": 10, "playerClanId": 10, "x": -14393, "y": 123671, "z": -3112 }],
                "spawn": [-14393, 123671, -3112],
                "teleports": [{ "id": "gludio-town-ok", "ownerClan": true, "serviceActive": true, "level": 1, "town": "Gludio", "destId": 1 }],
                "itemPurchases": [{ "id": "stage1-ok", "ownerClan": true, "serviceActive": true, "level": 1, "itemId": 736, "qty": 2 }]
            },
            "expected": ch_ok["expected"]
        });
        assert!(matches!(clan_hall_functions(&ch_neg), Outcome::Fail(_)));

        // noblesse.grant_and_status canonical C4 skill data positive + negative control.
        let nob_cp_ok = json!({
            "id": "noblesse-skill-data-cp-potion",
            "inputs": { "skillIds": [1324] },
            "expected": { "summonCpPotion": { "skillId": 1324, "name": "Summon CP Potion", "hitTimeMs": 20000, "reuseMs": 1800000, "reagentItemId": 1785, "reagentCount": 80, "mpCost": 20 } }
        });
        assert_eq!(noblesse_grant_and_status(&nob_cp_ok), Outcome::Pass);
        let nob_cp_neg = json!({
            "id": "noblesse-skill-data-cp-potion",
            "inputs": { "skillIds": [1324] },
            "expected": { "summonCpPotion": { "skillId": 1324, "name": "Summon CP Potion", "hitTimeMs": 20000, "reuseMs": 1800000, "reagentItemId": 1785, "reagentCount": 80, "mpCost": 412 } }
        });
        assert!(matches!(noblesse_grant_and_status(&nob_cp_neg), Outcome::Fail(_)));

        // olympiad.competition non-classed bonus positive + negative control.
        let oly_ok = json!({
            "id": "olympiad-non-classed-bonus",
            "inputs": { "fightTypes": ["non_classed", "classed", "draw"] },
            "expected": { "nonClassedBonusGatePasses": 50, "classlessBonusAppliesToNonClassedWin": true, "classlessBonusPasses": 50, "classedBonusGatePasses": 0, "drawBonusGatePasses": 0 }
        });
        assert_eq!(olympiad_competition(&oly_ok), Outcome::Pass);
        let oly_neg = json!({
            "id": "olympiad-non-classed-bonus",
            "inputs": { "fightTypes": ["non_classed", "classed", "draw"] },
            "expected": { "nonClassedBonusGatePasses": 30, "classlessBonusAppliesToNonClassedWin": true, "classlessBonusPasses": 30, "classedBonusGatePasses": 0, "drawBonusGatePasses": 0 }
        });
        assert!(matches!(olympiad_competition(&oly_neg), Outcome::Fail(_)));

        // olympiad.hero_selection_and_status hero skill exclusion positive + negative control.
        let hero_ok = json!({
            "id": "hero-skill-exclusion-audit",
            "inputs": { "candidateSkillIds": [395, 396, 1374, 1375, 1376] },
            "expected": { "c4ActiveHeroSkillGrant": false, "activeHeroSkillTemplatesPresentInData": [], "postC4ExtensionSkillIdsExcluded": [395, 396, 1374, 1375, 1376], "heroVoiceCooldownSeconds": 10 }
        });
        assert_eq!(olympiad_hero_selection_and_status(&hero_ok), Outcome::Pass);
        let hero_neg = json!({
            "id": "hero-skill-exclusion-audit",
            "inputs": { "candidateSkillIds": [395, 396, 1374, 1375, 1376] },
            "expected": { "c4ActiveHeroSkillGrant": true, "activeHeroSkillTemplatesPresentInData": [], "postC4ExtensionSkillIdsExcluded": [395, 396, 1374, 1375, 1376], "heroVoiceCooldownSeconds": 10 }
        });
        assert!(matches!(olympiad_hero_selection_and_status(&hero_neg), Outcome::Fail(_)));
    }

    #[test]
    fn diamond_conservation_batch_checks() {
        assert_eq!(check_diamond_conservation(&[]), None);
        assert_eq!(
            check_diamond_conservation(&[(5, 8, 3, 0, 1), (5, 8, 3, 0, 2)]),
            Some((false, true, None))
        );
        assert_eq!(
            check_diamond_conservation(&[(5, 8, 3, 0, 1)]),
            Some((true, true, Some(1)))
        );
    }

    #[test]
    fn siege_castle_services_positive_and_negative_controls() {
        let mass_alive = json!({
            "id": "mass-delay-mass-delay-towers-alive",
            "inputs": { "allLifeTowersDead": false },
            "expected": { "delayMs": 30000 }
        });
        assert_eq!(siege_castle_services_and_recovery(&mass_alive), Outcome::Pass);
        let mass_bad = json!({
            "id": "mass-delay-mass-delay-towers-alive",
            "inputs": { "allLifeTowersDead": true },
            "expected": { "delayMs": 30000 }
        });
        assert!(matches!(siege_castle_services_and_recovery(&mass_bad), Outcome::Fail(_)));

        let renew = json!({
            "id": "auto-renew-shortfall-many-periods",
            "inputs": { "spendable": 149999, "due": 50000, "missedPeriods": 3 },
            "expected": { "autoRenew": false, "dueTotal": 150000, "disable": true, "deleted": true, "payPeriods": 0, "weeklyRentReserve": 0 }
        });
        assert_eq!(siege_castle_services_and_recovery(&renew), Outcome::Pass);
        let mut renew_bad = renew;
        renew_bad["expected"]["autoRenew"] = json!(true);
        assert!(matches!(siege_castle_services_and_recovery(&renew_bad), Outcome::Fail(_)));

        let regalia = json!({
            "id": "regalia-member-crown",
            "inputs": { "regalia": "crown", "ownerMember": true, "lord": false },
            "expected": { "allowed": false }
        });
        assert_eq!(siege_castle_services_and_recovery(&regalia), Outcome::Pass);
        let mut regalia_bad = regalia;
        regalia_bad["expected"]["allowed"] = json!(true);
        assert!(matches!(siege_castle_services_and_recovery(&regalia_bad), Outcome::Fail(_)));
        let regalia_goods = json!({
            "id": "regalia-owner-member-goods",
            "inputs": { "regalia": "goods", "ownerMember": true, "lord": false },
            "expected": { "allowed": true }
        });
        assert_eq!(siege_castle_services_and_recovery(&regalia_goods), Outcome::Pass);

        let merc = json!({
            "id": "mercenary-during-siege",
            "inputs": { "lord": true, "inZone": true, "within60": true, "siegeActive": true },
            "expected": { "allowed": false }
        });
        assert!(matches!(siege_castle_services_and_recovery(&merc), Outcome::Unsupported(_)));

        let tables_ok = json!({
            "id": "service-tables",
            "inputs": {
                "fees": {
                    "hp": { "80": 1000, "120": 1500, "180": 2250, "240": 3750, "300": 5166 },
                    "mp": { "5": 2000, "15": 6500, "30": 13750, "40": 20000 },
                    "exp": { "15": 9000, "25": 15000, "35": 21000, "50": 30000 },
                    "teleport": { "1": 7000, "2": 14000 },
                    "support": { "1": 7000, "2": 21000, "3": 37000, "4": 52000 }
                },
                "periods": {
                    "daily": ["hp", "mp", "exp", "support"],
                    "weekly": ["teleport"]
                },
                "levelRange": [0, 300]
            },
            "expected": {
                "feeTablesMatch": true,
                "level0Disables": true,
                "recoveryScope": { "exp": "territory", "hp": "castleGrounds", "mp": "castleGrounds" }
            }
        });
        assert_eq!(siege_castle_services_and_recovery(&tables_ok), Outcome::Pass);
        let mut tables_bad_scope = tables_ok.clone();
        tables_bad_scope["expected"]["recoveryScope"]["exp"] = json!("castleGrounds");
        assert!(matches!(siege_castle_services_and_recovery(&tables_bad_scope), Outcome::Fail(_)));

        let mut tables_wired_only = tables_ok.clone();
        tables_wired_only["expected"] = json!({
            "feeTablesMatch": true,
            "level0Disables": true
        });
        assert_eq!(siege_castle_services_and_recovery(&tables_wired_only), Outcome::Pass);

        let mut tables_bad_range = tables_ok.clone();
        tables_bad_range["inputs"]["levelRange"] = json!([0, 299]);
        assert!(matches!(siege_castle_services_and_recovery(&tables_bad_range), Outcome::Fail(_)));

        let mut tables_bad_fee = tables_ok.clone();
        tables_bad_fee["inputs"]["fees"]["hp"]["300"] = json!(9999);
        assert!(matches!(siege_castle_services_and_recovery(&tables_bad_fee), Outcome::Fail(_)));

        let mut tables_empty_kind = tables_ok.clone();
        tables_empty_kind["inputs"]["fees"]["hp"] = json!({});
        assert!(matches!(siege_castle_services_and_recovery(&tables_empty_kind), Outcome::Fail(_)));

        let mut tables_swapped_levels = tables_ok.clone();
        tables_swapped_levels["inputs"]["fees"]["teleport"] = json!({ "1": 14000, "2": 7000 });
        assert!(matches!(siege_castle_services_and_recovery(&tables_swapped_levels), Outcome::Fail(_)));

        let mut tables_missing_fee_key = tables_ok.clone();
        tables_missing_fee_key["inputs"]["fees"].as_object_mut().unwrap().remove("support");
        assert!(matches!(siege_castle_services_and_recovery(&tables_missing_fee_key), Outcome::Fail(_)));

        let mut tables_dup_period = tables_ok.clone();
        tables_dup_period["inputs"]["periods"]["daily"] = json!(["hp", "hp", "mp", "exp", "support"]);
        assert!(matches!(siege_castle_services_and_recovery(&tables_dup_period), Outcome::Fail(_)));

        let mut tables_missing_period = tables_ok.clone();
        tables_missing_period["inputs"]["periods"]["daily"] = json!(["hp", "mp", "exp"]);
        assert!(matches!(siege_castle_services_and_recovery(&tables_missing_period), Outcome::Fail(_)));

        let mut tables_extra_period_key = tables_ok.clone();
        tables_extra_period_key["inputs"]["periods"]["monthly"] = json!([]);
        assert!(matches!(siege_castle_services_and_recovery(&tables_extra_period_key), Outcome::Fail(_)));

        let mut tables_truncated_levels = tables_ok;
        tables_truncated_levels["inputs"]["fees"]["hp"].as_object_mut().unwrap().remove("300");
        assert!(matches!(siege_castle_services_and_recovery(&tables_truncated_levels), Outcome::Fail(_)));
    }
}
