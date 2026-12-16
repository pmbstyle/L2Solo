#![forbid(unsafe_code)]

//! Consumers for the C4 D4 world-slice oracle vectors in
//! `verification/c4/oracle-vectors/restart-destination.json` and
//! `movement-validate-fall.json` (generated from pre-cutover JS and public C4
//! references, never from Rust). These tests compare the production pure
//! helpers in `l2-world-data` with the committed vectors; expected values are
//! never recomputed with Rust.

use std::fs;
use std::path::PathBuf;

use l2_world_data::movement::{
    can_check_underground, evaluate_fall, immobile_stop_needed, underground_snap,
    validate_position_decision, FallInput, FallOutcome, UndergroundSnapOutcome,
    ValidatePositionDecision, ValidatePositionGates, FALLING_VALIDATION_DELAY_MS, FALL_HEIGHT,
    FALL_THROUGH_TOLERANCE, IMMOBILE_XY_TOLERANCE, IMMOBILE_Z_TOLERANCE,
};
use l2_world_data::restart::{
    cell_group, chaotic_respawn_coords, chaotic_respawn_points, closest_town, dungeon_overrides,
    region_group, region_groups, respawn_coords, respawn_hp, respawn_zones, restart_coords,
    restart_lookup_coord, restart_needs_roll, town, towns, GATEKEEPER_RESPAWN_OFFSET_X,
    GATEKEEPER_RESPAWN_OFFSET_Y, REVIVE_SOCIAL_ACTION_ID,
};
use serde_json::Value;

fn vectors(name: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../verification/c4/oracle-vectors")
        .join(name);
    let text =
        fs::read_to_string(&path).unwrap_or_else(|err| panic!("read {}: {err}", path.display()));
    serde_json::from_str(&text).expect("parse oracle vectors")
}

fn arr<'a>(value: &'a Value, key: &str) -> &'a Vec<Value> {
    value
        .get(key)
        .and_then(Value::as_array)
        .unwrap_or_else(|| panic!("missing array {key}"))
}

fn i(value: &Value, key: &str) -> i64 {
    value
        .get(key)
        .and_then(Value::as_i64)
        .unwrap_or_else(|| panic!("missing integer {key} in {value}"))
}

fn f(value: &Value, key: &str) -> f64 {
    value
        .get(key)
        .and_then(Value::as_f64)
        .unwrap_or_else(|| panic!("missing number {key} in {value}"))
}

fn b(value: &Value, key: &str) -> bool {
    value
        .get(key)
        .and_then(Value::as_bool)
        .unwrap_or_else(|| panic!("missing bool {key} in {value}"))
}

fn s<'a>(value: &'a Value, key: &str) -> &'a str {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("missing string {key} in {value}"))
}

fn opt_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn assert_close(actual: f64, expected: f64, label: &str) {
    assert!(
        (actual - expected).abs() <= 1e-9 * expected.abs().max(1.0),
        "{label}: Rust={actual} expected={expected}"
    );
}

fn assert_restart_destination(
    actual: l2_world_data::restart::RestartDestination,
    expected: &Value,
    label: &str,
) {
    assert_eq!(actual.loc_x, i(expected, "locX") as i32, "{label} locX");
    assert_eq!(actual.loc_y, i(expected, "locY") as i32, "{label} locY");
    assert_eq!(actual.loc_z, i(expected, "locZ") as i32, "{label} locZ");
}

#[test]
fn restart_town_destination_vectors_match_pure_rules() {
    let root = vectors("restart-destination.json");
    let mut seen = 0usize;
    for vector in arr(&root, "vectors") {
        let inputs = vector.get("inputs").expect("inputs");
        let expected = vector.get("expected").expect("expected");
        if s(vector, "ruleId") != "restart.town_destination" {
            continue;
        }
        seen += 1;
        let id = s(vector, "id");
        if inputs.get("source").is_some() {
            // The whole-table audit vector is consumed by
            // `restart_table_audit_vector_matches_pure_tables`.
            continue;
        }
        if inputs.get("locX").is_some() {
            let x = i(inputs, "locX") as i32;
            let y = i(inputs, "locY") as i32;
            let z = inputs.get("locZ").and_then(Value::as_i64).map(|v| v as i32);
            let karma = i(inputs, "karma") as i32;
            let roll = f(inputs, "roll");
            let actual = restart_coords(x, y, z, karma, roll);
            assert_restart_destination(actual, expected, id);
            assert_eq!(
                region_group(x, y, z),
                opt_str(expected, "regionalGroup"),
                "{id} regionalGroup"
            );
            assert_eq!(
                closest_town(x, y, z).key,
                s(expected, "townKey"),
                "{id} townKey"
            );
            assert_eq!(
                restart_needs_roll(x, y, z, karma),
                b(expected, "needsRoll"),
                "{id} needsRoll"
            );
            assert_eq!(
                respawn_coords(x, y, z),
                actual,
                "{id} karma 0 uses the town destination"
            );
        }
    }
    assert_eq!(seen, 167, "restart.town_destination vectors");
}

#[test]
fn restart_table_audit_vector_matches_pure_tables() {
    let root = vectors("restart-destination.json");
    let audit = arr(&root, "vectors")
        .iter()
        .find(|v| s(v, "id") == "restart-table-audit")
        .expect("restart-table-audit vector");
    let expected = audit.get("expected").expect("expected");
    // Towns: all 16 entries and the Floran respawn override.
    let expected_towns = expected
        .get("towns")
        .and_then(Value::as_object)
        .expect("towns");
    assert_eq!(towns().len(), 16);
    assert_eq!(expected_towns.len(), 16);
    for (key, row) in expected_towns {
        let actual = town(key).unwrap_or_else(|| panic!("missing town {key}"));
        assert_eq!(actual.name, s(row, "name"), "{key} name");
        assert_eq!(actual.loc_x, i(row, "locX") as i32, "{key} locX");
        assert_eq!(actual.loc_y, i(row, "locY") as i32, "{key} locY");
        assert_eq!(actual.loc_z, i(row, "locZ") as i32, "{key} locZ");
        assert_eq!(
            actual.respawn_town,
            opt_str(row, "respawnTown"),
            "{key} respawnTown"
        );
    }
    // Resolved CELL_TO_GROUP map: 121 cells, 16 groups, duplicate 19_16 -> rune.
    let expected_cells = expected
        .get("cells")
        .and_then(Value::as_object)
        .expect("cells");
    assert_eq!(expected_cells.len(), 121);
    for (cell, group) in expected_cells {
        assert_eq!(cell_group(cell), group.as_str(), "{cell}");
    }
    assert_eq!(cell_group("19_16"), Some("rune_town"));
    // The audit's `regionGroups` is the resolved 121-cell map, not the raw JS
    // REGION_GROUPS source lists (which place 19_16 under both orc and rune).
    let groups_note = s(expected, "regionGroupsNote");
    assert!(
        groups_note.contains("resolved")
            && groups_note.contains("19_16")
            && groups_note.contains("not the raw REGION_GROUPS"),
        "resolved regionGroups note: {groups_note}"
    );
    let expected_groups = expected
        .get("regionGroups")
        .and_then(Value::as_object)
        .expect("regionGroups");
    assert_eq!(region_groups().len(), 16);
    assert_eq!(expected_groups.len(), 16);
    for entry in region_groups() {
        let expected_cells_for_group = expected_groups
            .get(entry.group)
            .and_then(Value::as_array)
            .unwrap_or_else(|| panic!("missing region group {}", entry.group));
        let actual_cells: Vec<&str> = entry.cells.to_vec();
        let expected_cells_vec: Vec<&str> = expected_cells_for_group
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert_eq!(
            actual_cells, expected_cells_vec,
            "region group {}",
            entry.group
        );
    }
    let total_cells: usize = region_groups().iter().map(|g| g.cells.len()).sum();
    assert_eq!(total_cells, 121);
    // Respawn-zone polygons and dungeon overrides.
    let expected_zones = arr(expected, "respawnZones");
    assert_eq!(respawn_zones().len(), 3);
    assert_eq!(expected_zones.len(), 3);
    for (actual, row) in respawn_zones().iter().zip(expected_zones) {
        assert_eq!(actual.group, s(row, "group"));
        let points: Vec<(i32, i32)> = arr(row, "points")
            .iter()
            .map(|p| (p[0].as_i64().unwrap() as i32, p[1].as_i64().unwrap() as i32))
            .collect();
        assert_eq!(actual.points, points.as_slice(), "zone {}", actual.group);
    }
    let expected_dungeons = arr(expected, "dungeonOverrides");
    assert_eq!(dungeon_overrides().len(), 1);
    assert_eq!(expected_dungeons.len(), 1);
    for (actual, row) in dungeon_overrides().iter().zip(expected_dungeons) {
        assert_eq!(actual.cell, s(row, "cell"));
        assert_eq!(actual.below_z, i(row, "belowZ") as i32);
        assert_eq!(actual.group, s(row, "group"));
    }
    // Gatekeeper offset and counts.
    let offset = expected.get("gatekeeperOffset").expect("gatekeeperOffset");
    assert_eq!(i(offset, "locX") as i32, GATEKEEPER_RESPAWN_OFFSET_X);
    assert_eq!(i(offset, "locY") as i32, GATEKEEPER_RESPAWN_OFFSET_Y);
    let counts = expected.get("counts").expect("counts");
    assert_eq!(i(counts, "towns"), 16);
    assert_eq!(i(counts, "cells"), 121);
    assert_eq!(i(counts, "groups"), 16);
    assert_eq!(i(counts, "respawnZones"), 3);
    assert_eq!(i(counts, "dungeonOverrides"), 1);
    let chaotic_total: usize = region_groups()
        .iter()
        .map(|g| chaotic_respawn_points(g.group).map_or(0, |p| p.len()))
        .sum();
    assert_eq!(chaotic_total, 235);
    // Fractional snapshot boundary caveat: lookup rounding can cross a cell
    // boundary between 32767.4 and 32767.5 (native f64 round semantics).
    assert_eq!(restart_lookup_coord(32_767.4), 32_767);
    assert_eq!(restart_lookup_coord(32_767.5), 32_768);
    assert_eq!(region_group(32_767, 0, Some(0)), Some("de_village"));
    assert_eq!(region_group(32_768, 0, Some(0)), Some("oren_town"));
}

#[test]
fn restart_chaotic_and_revive_vectors_match_pure_rules() {
    let root = vectors("restart-destination.json");
    let mut town_seen = 0usize;
    let mut chaotic_seen = 0usize;
    let mut revive_seen = 0usize;
    for vector in arr(&root, "vectors") {
        let rule = s(vector, "ruleId");
        let inputs = vector.get("inputs").expect("inputs");
        let expected = vector.get("expected").expect("expected");
        let id = s(vector, "id");
        if rule == "restart.town_destination" && inputs.get("source").is_some() {
            town_seen += 1;
            continue;
        }
        if rule == "restart.town_destination" {
            town_seen += 1;
            continue;
        }
        if rule == "restart.chaotic_point" && inputs.get("locX").is_some() {
            chaotic_seen += 1;
            let x = i(inputs, "locX") as i32;
            let y = i(inputs, "locY") as i32;
            let z = inputs.get("locZ").and_then(Value::as_i64).map(|v| v as i32);
            let karma = i(inputs, "karma") as i32;
            let roll = f(inputs, "roll");
            let actual = restart_coords(x, y, z, karma, roll);
            assert_restart_destination(actual, expected, id);
            assert_eq!(
                region_group(x, y, z),
                opt_str(expected, "regionalGroup"),
                "{id} regionalGroup"
            );
            assert_eq!(
                closest_town(x, y, z).key,
                s(expected, "townKey"),
                "{id} townKey"
            );
            assert_eq!(
                restart_needs_roll(x, y, z, karma),
                b(expected, "needsRoll"),
                "{id} needsRoll"
            );
            if karma > 0 {
                let chaotic = chaotic_respawn_coords(x, y, z, roll);
                assert_restart_destination(chaotic, expected, &format!("{id} chaotic"));
            } else {
                assert_restart_destination(
                    respawn_coords(x, y, z),
                    expected,
                    &format!("{id} town"),
                );
            }
            continue;
        }
        if rule == "restart.chaotic_point" {
            chaotic_seen += 1;
            let group = s(inputs, "group");
            let actual = chaotic_respawn_points(group)
                .unwrap_or_else(|| panic!("missing chaotic group {group}"));
            let points: Vec<(i32, i32, i32)> = arr(expected, "points")
                .iter()
                .map(|p| {
                    (
                        p[0].as_i64().unwrap() as i32,
                        p[1].as_i64().unwrap() as i32,
                        p[2].as_i64().unwrap() as i32,
                    )
                })
                .collect();
            assert_eq!(actual, points.as_slice(), "{group} chaotic points");
            assert_eq!(actual.len() as i64, i(expected, "count"), "{group} count");
            continue;
        }
        if rule == "restart.revive_state" {
            revive_seen += 1;
            let max_hp = i(inputs, "maxHp") as f64;
            assert_eq!(
                respawn_hp(max_hp),
                i(expected, "hp") as i32,
                "{id} respawnHp"
            );
            // Runtime uses the stacked M2-3 cold-core helper; the D4 pure rule
            // helper must agree for every vector maxHp.
            let cold_runtime_hp = l2_cold_world_core::resurrect::respawn_hp(max_hp) as i32;
            assert_eq!(
                cold_runtime_hp,
                i(expected, "hp") as i32,
                "{id} stacked cold respawnHp"
            );
            assert_eq!(
                cold_runtime_hp,
                respawn_hp(max_hp),
                "{id} restart/cold respawnHp parity"
            );
            assert_eq!(
                REVIVE_SOCIAL_ACTION_ID,
                i(expected, "socialActionId") as i32
            );
            assert_eq!(s(expected, "recoveryReason"), "restart_to_town");
            continue;
        }
        panic!("unhandled restart vector {id} ({rule})");
    }
    assert_eq!(town_seen, 167, "town destination vectors");
    assert_eq!(chaotic_seen, 69, "chaotic vectors");
    assert_eq!(revive_seen, 7, "revive vectors");
}

fn gate_from_vector(g: &Value) -> ValidatePositionGates {
    ValidatePositionGates {
        teleport_pending: b(g, "teleportPending"),
        dead: b(g, "dead"),
        fake_dead: b(g, "fakeDead"),
        effects_can_move: b(g, "effectsCanMove"),
        seated: b(g, "seated"),
        private_store: b(g, "privateStore"),
        weight_penalty_immobile: b(g, "weightPenaltyImmobile"),
        falling_until_ms: i(g, "fallingUntilMs") as u64,
        flying: b(g, "flying"),
    }
}

#[test]
fn movement_validate_position_vectors_match_pure_gates() {
    let root = vectors("movement-validate-fall.json");
    let mut seen = 0usize;
    for vector in arr(&root, "vectors") {
        if s(vector, "ruleId") != "movement.validate_position" {
            continue;
        }
        seen += 1;
        let id = s(vector, "id");
        let inputs = vector.get("inputs").expect("inputs");
        let expected = vector.get("expected").expect("expected");
        let from_v = inputs.get("from").expect("from");
        let to_v = inputs.get("to").expect("to");
        let from = (
            i(from_v, "x") as i32,
            i(from_v, "y") as i32,
            i(from_v, "z") as i32,
        );
        let to = (
            i(to_v, "x") as i32,
            i(to_v, "y") as i32,
            i(to_v, "z") as i32,
        );
        let gates = gate_from_vector(inputs.get("gates").expect("gates"));
        let now_ms = i(inputs, "nowMs") as u64;
        let decision = validate_position_decision(&gates, from, to, now_ms);
        let (decision_name, send_stop) = match decision {
            ValidatePositionDecision::Accept => ("accept", false),
            ValidatePositionDecision::IgnoreTeleportPending => ("ignore_teleport_pending", false),
            ValidatePositionDecision::FallingCooldown => ("falling_cooldown", false),
            ValidatePositionDecision::Immobile { send_stop } => ("immobile", send_stop),
        };
        assert_eq!(decision_name, s(expected, "decision"), "{id} decision");
        assert_eq!(send_stop, b(expected, "sendStop"), "{id} sendStop");
        if decision_name == "immobile" {
            assert_eq!(
                immobile_stop_needed(from, to),
                send_stop,
                "{id} immobile tolerance"
            );
        }
        if decision_name != "ignore_teleport_pending" {
            assert_eq!(
                l2_world_data::movement::is_immobile(&gates),
                decision_name == "immobile",
                "{id} is_immobile"
            );
        }
    }
    assert_eq!(seen, 16, "validate_position vectors");
}

#[test]
fn movement_fall_and_snap_vectors_match_pure_rules() {
    let root = vectors("movement-validate-fall.json");
    let mut fall_seen = 0usize;
    let mut snap_seen = 0usize;
    for vector in arr(&root, "vectors") {
        let rule = s(vector, "ruleId");
        let id = s(vector, "id");
        let inputs = vector.get("inputs").expect("inputs");
        let expected = vector.get("expected").expect("expected");
        if rule == "movement.validate_position" {
            continue;
        }
        if rule == "movement.fall_damage" {
            fall_seen += 1;
            let outcome = evaluate_fall(&FallInput {
                previous_z: i(inputs, "previousZ") as i32,
                next_z: i(inputs, "nextZ") as i32,
                max_hp: f(inputs, "maxHp"),
                current_hp: f(inputs, "currentHp"),
                fall_add: f(inputs, "fallAdd"),
                fall_mul: f(inputs, "fallMul"),
                has_geodata: b(inputs, "hasGeodata"),
                dead: b(inputs, "dead"),
                flying: b(inputs, "flying"),
                falling_until_ms: i(inputs, "fallingUntilMs") as u64,
                now_ms: i(inputs, "nowMs") as u64,
            });
            match outcome {
                FallOutcome::Inactive => {
                    assert_eq!(s(expected, "outcome"), "inactive", "{id} outcome");
                    assert_eq!(i(expected, "damage"), 0, "{id} damage");
                    assert_close(
                        f(inputs, "currentHp"),
                        f(expected, "hpAfter"),
                        &format!("{id} hpAfter"),
                    );
                    assert!(!b(expected, "systemMessage296"), "{id} message");
                    assert!(
                        expected.get("cooldownUntilMs").is_some_and(Value::is_null),
                        "{id} cooldown"
                    );
                }
                FallOutcome::Cooldown => {
                    assert_eq!(s(expected, "outcome"), "cooldown", "{id} outcome");
                    assert_eq!(i(expected, "damage"), 0, "{id} damage");
                    assert_close(
                        f(inputs, "currentHp"),
                        f(expected, "hpAfter"),
                        &format!("{id} hpAfter"),
                    );
                    assert!(!b(expected, "systemMessage296"), "{id} message");
                    assert!(
                        expected.get("cooldownUntilMs").is_some_and(Value::is_null),
                        "{id} cooldown"
                    );
                }
                FallOutcome::Fall {
                    damage,
                    hp_after,
                    system_message_296,
                    cooldown_until_ms,
                } => {
                    assert_eq!(s(expected, "outcome"), "fall", "{id} outcome");
                    assert_eq!(damage, i(expected, "damage"), "{id} damage");
                    assert_close(hp_after, f(expected, "hpAfter"), &format!("{id} hpAfter"));
                    assert_eq!(
                        system_message_296,
                        b(expected, "systemMessage296"),
                        "{id} message"
                    );
                    assert_eq!(
                        cooldown_until_ms,
                        i(expected, "cooldownUntilMs") as u64,
                        "{id} cooldown"
                    );
                }
            }
            continue;
        }
        if rule == "movement.underground_snap" && inputs.get("conditions").is_some() {
            snap_seen += 1;
            let c = inputs.get("conditions").expect("conditions");
            let actual = can_check_underground(
                b(c, "flying"),
                b(c, "stateWater"),
                b(c, "hasBoat"),
                i(c, "vehicleId") as i32,
                b(c, "hasGeodata"),
                b(c, "inWaterZone"),
            );
            assert_eq!(actual, b(expected, "canCheck"), "{id} canCheck");
            continue;
        }
        if rule == "movement.underground_snap" {
            snap_seen += 1;
            let outcome = underground_snap(
                b(inputs, "canCheck"),
                i(inputs, "previousZ") as i32,
                i(inputs, "targetZ") as i32,
                i(inputs, "floorZ") as i32,
                b(inputs, "movementAdmitted"),
            );
            let (name, corrected) = match outcome {
                UndergroundSnapOutcome::NotApplicable => ("not_applicable", None),
                UndergroundSnapOutcome::NoSnap => ("no_snap", None),
                UndergroundSnapOutcome::Blocked { corrected_z } => ("blocked", Some(corrected_z)),
                UndergroundSnapOutcome::Snapped { corrected_z } => ("snapped", Some(corrected_z)),
            };
            assert_eq!(name, s(expected, "outcome"), "{id} outcome");
            assert_eq!(
                corrected,
                expected
                    .get("correctedZ")
                    .and_then(Value::as_i64)
                    .map(|v| v as i32),
                "{id} correctedZ"
            );
            let fall = expected.get("fall").filter(|v| !v.is_null());
            if let Some(fall_expected) = fall {
                let corrected_z =
                    corrected.unwrap_or_else(|| panic!("{id}: fall expected without a snap"));
                let fall_out = evaluate_fall(&FallInput {
                    previous_z: i(inputs, "previousZ") as i32,
                    next_z: corrected_z,
                    max_hp: f(inputs, "maxHp"),
                    current_hp: f(inputs, "currentHp"),
                    fall_add: 0.0,
                    fall_mul: 1.0,
                    has_geodata: true,
                    dead: false,
                    flying: false,
                    falling_until_ms: 0,
                    now_ms: i(inputs, "nowMs") as u64,
                });
                match fall_out {
                    FallOutcome::Fall {
                        damage,
                        hp_after,
                        system_message_296,
                        cooldown_until_ms,
                    } => {
                        assert_eq!(s(fall_expected, "outcome"), "fall", "{id} fall outcome");
                        assert_eq!(damage, i(fall_expected, "damage"), "{id} fall damage");
                        assert_close(
                            hp_after,
                            f(fall_expected, "hpAfter"),
                            &format!("{id} fall hpAfter"),
                        );
                        assert_eq!(
                            system_message_296,
                            b(fall_expected, "systemMessage296"),
                            "{id} fall msg"
                        );
                        assert_eq!(
                            cooldown_until_ms,
                            i(fall_expected, "cooldownUntilMs") as u64
                        );
                    }
                    other => {
                        assert_eq!(
                            s(fall_expected, "outcome"),
                            "inactive",
                            "{id} fall outcome ({other:?})"
                        );
                        assert_eq!(i(fall_expected, "damage"), 0);
                        assert!(!b(fall_expected, "systemMessage296"));
                        assert!(fall_expected
                            .get("cooldownUntilMs")
                            .is_some_and(Value::is_null));
                    }
                }
            }
            continue;
        }
        panic!("unhandled movement vector {id} ({rule})");
    }
    assert_eq!(fall_seen, 20, "fall vectors");
    assert_eq!(snap_seen, 17, "snap/canCheck vectors");
}

#[test]
fn movement_constants_match_pinned_reference() {
    assert_eq!(FALL_HEIGHT, 333);
    assert_eq!(FALL_THROUGH_TOLERANCE, 100);
    assert_eq!(FALLING_VALIDATION_DELAY_MS, 10_000);
    assert_eq!(IMMOBILE_XY_TOLERANCE, 16.0);
    assert_eq!(IMMOBILE_Z_TOLERANCE, 64.0);
}
